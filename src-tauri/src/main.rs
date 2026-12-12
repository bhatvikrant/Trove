// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod db;
mod fts;
mod indexer;
mod library;
mod metadata;
mod organize;
mod places;
mod query;
mod embed;
mod sidecar;
mod thumbs;
mod travel;
mod trips;
mod vision;

use chrono::{Duration, Local, NaiveDate, TimeZone};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{Emitter, Manager, State};

struct AppState {
    db: Mutex<Connection>,
    db_path: PathBuf,
    cache_dir: PathBuf,
    root: Mutex<Option<PathBuf>>,
    generation: Arc<AtomicU64>,
    vision_helper: Option<PathBuf>,
    /// The query-side half of semantic search: a helper process and tokenizer
    /// held open across queries. Built on first use rather than at launch,
    /// because the model can be installed while the app is running, and left
    /// None when it isn't installed at all.
    clip: Mutex<Option<Arc<embed::TextEncoder>>>,
    /// The indexing run in flight, if any. Independent of `root`: a run keeps
    /// going after the user returns to the welcome screen, and starts before any
    /// folder is open when a launch resumes the last one.
    active: indexer::Active,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Asset {
    id: i64,
    path: String,
    name: String,
    ext: Option<String>,
    kind: String,
    size: i64,
    mtime: i64,
    capture_ts: i64,
    year: i32,
    month: u32,
    day: u32,
    favorite: bool,
}

#[derive(Serialize)]
struct KindCount {
    kind: String,
    count: i64,
}

#[derive(Serialize)]
struct DayNode {
    day: u32,
    count: i64,
    kinds: Vec<KindCount>,
}

#[derive(Serialize)]
struct MonthNode {
    month: u32,
    count: i64,
    days: Vec<DayNode>,
}

#[derive(Serialize)]
struct YearNode {
    year: i32,
    count: i64,
    months: Vec<MonthNode>,
}

#[derive(Serialize)]
struct DateTree {
    total: i64,
    years: Vec<YearNode>,
}

/// A combinable set of constraints applied across every browse query.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Filter {
    start: Option<String>, // inclusive date "YYYY-MM-DD"
    end: Option<String>,
    kinds: Option<Vec<String>>,
    favorite: Option<bool>,
    cameras: Option<Vec<String>>,
    formats: Option<Vec<String>>, // lowercase extensions
    orientation: Option<String>,  // portrait | landscape | square
    scenes: Option<Vec<String>>,  // Vision scene/content labels
    /// A smart collection: screenshots | recent | pets | pets:cats | …
    collection: Option<String>,
}

fn day_start_unix(s: &str) -> Option<i64> {
    let d = NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()?;
    Local
        .from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap())
        .single()
        .map(|dt| dt.timestamp())
}

fn day_end_unix(s: &str) -> Option<i64> {
    let d = NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()? + Duration::days(1);
    Local
        .from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap())
        .single()
        .map(|dt| dt.timestamp())
}

type Bind = Box<dyn rusqlite::types::ToSql>;

/// Build SQL conditions + bound params for a filter (all combined with AND).
fn filter_conditions(f: &Option<Filter>) -> (Vec<String>, Vec<Bind>) {
    let mut conds: Vec<String> = Vec::new();
    let mut binds: Vec<Bind> = Vec::new();
    let Some(f) = f else {
        return (conds, binds);
    };
    if let Some(lo) = f.start.as_deref().and_then(day_start_unix) {
        conds.push("capture_ts >= ?".into());
        binds.push(Box::new(lo));
    }
    if let Some(hi) = f.end.as_deref().and_then(day_end_unix) {
        conds.push("capture_ts < ?".into());
        binds.push(Box::new(hi));
    }
    let in_clause = |col: &str, vals: &[String], conds: &mut Vec<String>, binds: &mut Vec<Bind>| {
        if !vals.is_empty() {
            let ph = vals.iter().map(|_| "?").collect::<Vec<_>>().join(",");
            conds.push(format!("{col} IN ({ph})"));
            for v in vals {
                binds.push(Box::new(v.clone()));
            }
        }
    };
    if let Some(kinds) = &f.kinds {
        in_clause("kind", kinds, &mut conds, &mut binds);
    }
    if let Some(cameras) = &f.cameras {
        in_clause("camera", cameras, &mut conds, &mut binds);
    }
    if let Some(formats) = &f.formats {
        in_clause("ext", formats, &mut conds, &mut binds);
    }
    if f.favorite == Some(true) {
        conds.push("favorite = 1".into());
    }
    match f.orientation.as_deref() {
        Some("portrait") => conds.push("(width > 0 AND height > 0 AND height > width)".into()),
        Some("landscape") => conds.push("(width > 0 AND height > 0 AND width > height)".into()),
        Some("square") => conds.push("(width > 0 AND height > 0 AND width = height)".into()),
        _ => {}
    }
    if let Some(scenes) = &f.scenes {
        if !scenes.is_empty() {
            let ph = scenes.iter().map(|_| "?").collect::<Vec<_>>().join(",");
            conds.push(format!(
                "id IN (SELECT asset_id FROM asset_labels WHERE label IN ({ph}))"
            ));
            for s in scenes {
                binds.push(Box::new(s.clone()));
            }
        }
    }
    if let Some(c) = f.collection.as_deref() {
        library::collection_condition(c, &mut conds, &mut binds);
    }
    (conds, binds)
}

fn where_clause(conds: &[String]) -> String {
    if conds.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", conds.join(" AND "))
    }
}

fn start_indexing(state: &AppState, app: &tauri::AppHandle, root: PathBuf) {
    let my_gen = state.generation.fetch_add(1, Ordering::SeqCst) + 1;
    indexer::spawn(
        app.clone(),
        state.db_path.clone(),
        state.cache_dir.clone(),
        root,
        state.generation.clone(),
        my_gen,
        state.vision_helper.clone(),
        state.active.clone(),
    );
}

/// Abandon the run in flight (if any) and return what it was. Callers that
/// immediately start a replacement use this; callers that don't should use
/// `stop_indexing`, which also tells the UI the run is over.
fn supersede_indexing(state: &AppState) -> Option<indexer::IndexStatus> {
    state.generation.fetch_add(1, Ordering::SeqCst);
    state.active.lock().unwrap().take()
}

/// Stop the run in flight and tell the UI, so its progress disappears instead of
/// hanging at whatever it last reported. The worker notices at its next
/// checkpoint; the event doesn't wait for it.
fn stop_indexing(state: &AppState, app: &tauri::AppHandle) {
    if let Some(run) = supersede_indexing(state) {
        let _ = app.emit(
            "index-cancelled",
            indexer::Cancelled {
                run_id: run.run_id,
                root: run.root,
            },
        );
    }
}

/// The folder being indexed right now, or None when nothing is.
#[tauri::command]
fn get_index_status(state: State<AppState>) -> Result<Option<indexer::IndexStatus>, String> {
    Ok(state
        .active
        .lock()
        .unwrap()
        .as_ref()
        .map(indexer::IndexStatus::refreshed))
}

/// Stop indexing the folder currently being indexed. Whatever was written so far
/// is kept; opening the folder again re-indexes it from scratch.
#[tauri::command]
fn cancel_indexing(state: State<AppState>, app: tauri::AppHandle) -> Result<(), String> {
    stop_indexing(&state, &app);
    Ok(())
}

/// Write the open folder's portable sidecar off the UI thread. `full` also
/// refreshes the (large) analysis cache; otherwise just favorites + names.
/// No-op when no folder is open, the sidecar is disabled, or it can't be
/// written (e.g. a read-only volume) — the central DB still holds everything.
fn sync_sidecar(state: &AppState, full: bool) {
    let Some(root) = state.root.lock().unwrap().clone() else {
        return;
    };
    let db_path = state.db_path.clone();
    std::thread::spawn(move || {
        if let Ok(conn) = db::open(&db_path) {
            if !sidecar::enabled(&conn) {
                return;
            }
            let _ = sidecar::export_curation(&conn, &root);
            if full {
                sidecar::export_analysis(&conn, &root);
            }
        }
    });
}

#[tauri::command]
fn set_root(
    path: String,
    state: State<AppState>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    // Accept a dropped file too — open its containing folder.
    let mut root = PathBuf::from(&path);
    if !root.is_dir() {
        if root.is_file() {
            root = root
                .parent()
                .map(|p| p.to_path_buf())
                .ok_or("File has no parent folder")?;
        } else {
            return Err(format!("Not a folder: {path}"));
        }
    }
    let root_str = root.to_string_lossy().to_string();
    let name = root
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&root_str)
        .to_string();
    let now = now_unix();

    // Re-opening the folder that's already being indexed in the background just
    // re-attaches to that run. Wiping and restarting here would throw away the
    // work the user watched happen on the welcome screen.
    let resuming = state
        .active
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|run| run.root == root_str);
    if resuming {
        let conn = state.db.lock().unwrap();
        conn.execute(
            "INSERT INTO recents(path,name,last_opened,count) VALUES(?1,?2,?3,NULL)
             ON CONFLICT(path) DO UPDATE SET name=excluded.name, last_opened=excluded.last_opened",
            rusqlite::params![root_str, name, now],
        )
        .map_err(db_err)?;
        drop(conn);
        *state.root.lock().unwrap() = Some(root);
        return Ok(root_str);
    }

    // Supersede any in-flight indexing *before* writing: that run owns the
    // SQLite write lock in bursts, and it also keeps inserting rows for the old
    // folder, which would race the clear-out below.
    supersede_indexing(&state);
    {
        let mut conn = state.db.lock().unwrap();
        // One transaction, so a contended write can't leave the index half
        // cleared (each statement of a batch commits on its own).
        let tx = db::write_tx(&mut conn).map_err(db_err)?;
        // The index holds one folder at a time; `meta.root` names it. Reopening
        // that same folder keeps its rows, so the grid shows them at once and
        // the run below only catches up on what changed (the same incremental
        // pass as Rescan: unchanged files are just marked seen, vanished ones
        // swept, analysed ones skipped by the Vision pass).
        let cached: Option<String> = tx
            .query_row("SELECT v FROM meta WHERE k='root'", [], |r| r.get(0))
            .ok();
        if cached.as_deref() != Some(root_str.as_str()) {
            // A different folder is rebuilt from scratch. Favorites and face
            // names live in the durable `favorites` / `named_faces` tables
            // (keyed by path), so they survive this and get reattached on
            // re-index.
            tx.execute_batch(
                "DELETE FROM assets;
                 DELETE FROM faces;
                 DELETE FROM asset_labels;
                 DELETE FROM people;",
            )
            .map_err(db_err)?;
        }
        tx.execute(
            "INSERT INTO meta(k,v) VALUES('root',?1)
             ON CONFLICT(k) DO UPDATE SET v=excluded.v",
            [&root_str],
        )
        .map_err(db_err)?;
        tx.execute(
            "INSERT INTO recents(path,name,last_opened,count) VALUES(?1,?2,?3,NULL)
             ON CONFLICT(path) DO UPDATE SET name=excluded.name, last_opened=excluded.last_opened",
            rusqlite::params![root_str, name, now],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
    }
    *state.root.lock().unwrap() = Some(root.clone());
    start_indexing(&state, &app, root);
    Ok(root_str)
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecentFolder {
    path: String,
    name: String,
    last_opened: i64,
    count: Option<i64>,
    exists: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct QuickLocation {
    label: String,
    path: String,
    kind: String,
}

#[derive(Serialize)]
struct QuickLocations {
    standard: Vec<QuickLocation>,
    drives: Vec<QuickLocation>,
}

#[tauri::command]
fn get_recent_folders(state: State<AppState>) -> Result<Vec<RecentFolder>, String> {
    let conn = state.db.lock().unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT path, name, last_opened, count FROM recents \
             ORDER BY last_opened DESC LIMIT 12",
        )
        .map_err(e2s)?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, Option<i64>>(3)?,
            ))
        })
        .map_err(e2s)?;
    let mut out = Vec::new();
    for row in rows {
        let (path, name, last_opened, count) = row.map_err(e2s)?;
        let exists = std::path::Path::new(&path).is_dir();
        out.push(RecentFolder {
            path,
            name,
            last_opened,
            count,
            exists,
        });
    }
    Ok(out)
}

#[tauri::command]
fn remove_recent(path: String, state: State<AppState>) -> Result<(), String> {
    state
        .db
        .lock()
        .unwrap()
        .execute("DELETE FROM recents WHERE path=?1", [&path])
        .map_err(e2s)?;
    Ok(())
}

#[tauri::command]
fn get_quick_locations() -> Result<QuickLocations, String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut standard = Vec::new();
    for (label, sub, kind) in [
        ("Pictures", "Pictures", "pictures"),
        ("Desktop", "Desktop", "desktop"),
        ("Downloads", "Downloads", "downloads"),
        ("Movies", "Movies", "movies"),
    ] {
        let p = format!("{home}/{sub}");
        if std::path::Path::new(&p).is_dir() {
            standard.push(QuickLocation {
                label: label.into(),
                path: p,
                kind: kind.into(),
            });
        }
    }

    let mut drives = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/Volumes") {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                drives.push(QuickLocation {
                    label: e.file_name().to_string_lossy().to_string(),
                    path: p.to_string_lossy().to_string(),
                    kind: "drive".into(),
                });
            }
        }
    }
    drives.sort_by(|a, b| a.label.to_lowercase().cmp(&b.label.to_lowercase()));
    Ok(QuickLocations { standard, drives })
}

#[tauri::command]
fn rescan(state: State<AppState>, app: tauri::AppHandle) -> Result<(), String> {
    let root = state.root.lock().unwrap().clone();
    match root {
        Some(r) => {
            start_indexing(&state, &app, r);
            Ok(())
        }
        None => Err("No folder is open".into()),
    }
}

/// How long the last completed analysis of a folder took. Persisted per folder,
/// so it survives quitting the app or switching folders and back.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AnalysisRun {
    duration_ms: i64,
    finished_at: i64,
}

#[tauri::command]
fn get_last_analysis(state: State<AppState>) -> Result<Option<AnalysisRun>, String> {
    let Some(root) = state.root.lock().unwrap().clone() else {
        return Ok(None);
    };
    let conn = state.db.lock().unwrap();
    let row = conn
        .query_row(
            "SELECT analysis_ms, analyzed_at FROM recents WHERE path=?1",
            [root.to_string_lossy().to_string()],
            |r| {
                Ok((
                    r.get::<_, Option<i64>>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                ))
            },
        )
        .ok();
    Ok(match row {
        Some((Some(duration_ms), Some(finished_at))) => Some(AnalysisRun {
            duration_ms,
            finished_at,
        }),
        _ => None,
    })
}

#[tauri::command]
async fn get_date_tree(filter: Option<Filter>, state: State<'_, AppState>) -> Result<DateTree, String> {
    let (conds, binds) = filter_conditions(&filter);
    let conn = state.db.lock().unwrap();
    let params: Vec<&dyn rusqlite::types::ToSql> = binds.iter().map(|b| b.as_ref()).collect();
    aggregate_tree(&conn, &where_clause(&conds), &params).map_err(e2s)
}

/// Test helper: aggregate with just an optional date range.
#[cfg(test)]
fn query_date_tree(
    conn: &Connection,
    lo: Option<i64>,
    hi: Option<i64>,
) -> rusqlite::Result<DateTree> {
    let mut conds: Vec<String> = Vec::new();
    let mut binds: Vec<Bind> = Vec::new();
    if let Some(lo) = lo {
        conds.push("capture_ts >= ?".into());
        binds.push(Box::new(lo));
    }
    if let Some(hi) = hi {
        conds.push("capture_ts < ?".into());
        binds.push(Box::new(hi));
    }
    let params: Vec<&dyn rusqlite::types::ToSql> = binds.iter().map(|b| b.as_ref()).collect();
    aggregate_tree(conn, &where_clause(&conds), &params)
}

fn aggregate_tree(
    conn: &Connection,
    where_sql: &str,
    params: &[&dyn rusqlite::types::ToSql],
) -> rusqlite::Result<DateTree> {
    let sql = format!(
        "SELECT year, month, day, kind, COUNT(*) FROM assets{} \
         GROUP BY year, month, day, kind \
         ORDER BY year DESC, month DESC, day DESC, kind ASC",
        where_sql
    );

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params, |r| {
        Ok((
            r.get::<_, i32>(0)?,
            r.get::<_, u32>(1)?,
            r.get::<_, u32>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })?;

    let mut tree = DateTree {
        total: 0,
        years: Vec::new(),
    };
    for row in rows {
        let (y, m, d, kind, cnt) = row?;
        tree.total += cnt;
        if tree.years.last().map(|n| n.year) != Some(y) {
            tree.years.push(YearNode {
                year: y,
                count: 0,
                months: Vec::new(),
            });
        }
        let yr = tree.years.last_mut().unwrap();
        yr.count += cnt;
        if yr.months.last().map(|n| n.month) != Some(m) {
            yr.months.push(MonthNode {
                month: m,
                count: 0,
                days: Vec::new(),
            });
        }
        let mo = yr.months.last_mut().unwrap();
        mo.count += cnt;
        if mo.days.last().map(|n| n.day) != Some(d) {
            mo.days.push(DayNode {
                day: d,
                count: 0,
                kinds: Vec::new(),
            });
        }
        let da = mo.days.last_mut().unwrap();
        da.count += cnt;
        da.kinds.push(KindCount { kind, count: cnt });
    }
    Ok(tree)
}

fn map_asset(r: &rusqlite::Row) -> rusqlite::Result<Asset> {
    Ok(Asset {
        id: r.get(0)?,
        path: r.get(1)?,
        name: r.get(2)?,
        ext: r.get(3)?,
        kind: r.get(4)?,
        size: r.get(5)?,
        mtime: r.get(6)?,
        capture_ts: r.get(7)?,
        year: r.get(8)?,
        month: r.get(9)?,
        day: r.get(10)?,
        favorite: r.get::<_, i64>(11)? != 0,
    })
}

const ASSET_COLS: &str =
    "id, path, name, ext, kind, size, mtime, capture_ts, year, month, day, favorite";

/// Run a bound query and map every row with `map`.
fn run_query<T>(
    conn: &Connection,
    sql: &str,
    binds: &[Bind],
    map: impl Fn(&rusqlite::Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>, String> {
    let params: Vec<&dyn rusqlite::types::ToSql> = binds.iter().map(|b| b.as_ref()).collect();
    let mut stmt = conn.prepare(sql).map_err(e2s)?;
    let rows = stmt.query_map(params.as_slice(), map).map_err(e2s)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(e2s)?);
    }
    Ok(out)
}

fn run_asset_query(conn: &Connection, sql: &str, binds: &[Bind]) -> Result<Vec<Asset>, String> {
    run_query(conn, sql, binds, map_asset)
}

#[tauri::command]
async fn list_assets(
    year: i32,
    month: u32,
    day: u32,
    kind: Option<String>,
    filter: Option<Filter>,
    state: State<'_, AppState>,
) -> Result<Vec<Asset>, String> {
    let (mut conds, mut binds) = filter_conditions(&filter);
    conds.insert(0, "year = ?".into());
    conds.insert(1, "month = ?".into());
    conds.insert(2, "day = ?".into());
    binds.insert(0, Box::new(year as i64));
    binds.insert(1, Box::new(month as i64));
    binds.insert(2, Box::new(day as i64));
    if let Some(k) = kind {
        conds.push("kind = ?".into());
        binds.push(Box::new(k));
    }
    let sql = format!(
        "SELECT {ASSET_COLS} FROM assets{} ORDER BY capture_ts ASC, name COLLATE NOCASE ASC",
        where_clause(&conds)
    );
    let conn = state.db.lock().unwrap();
    run_asset_query(&conn, &sql, &binds)
}

/// One search result: the asset, plus the matched text when the hit came from
/// OCR. `snippet` carries `fts::MARK_OPEN`/`MARK_CLOSE` around the matched
/// words for the UI to highlight.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchHit {
    #[serde(flatten)]
    asset: Asset,
    snippet: Option<String>,
}

/// Maps `ASSET_COLS` plus a trailing snippet column.
fn map_search_hit(r: &rusqlite::Row) -> rusqlite::Result<SearchHit> {
    let snippet: Option<String> = r.get(12)?;
    Ok(SearchHit {
        asset: map_asset(r)?,
        // `snippet()` returns the head of the OCR text even when the match was
        // in some other column, so only a snippet containing a mark is a real
        // OCR hit and worth showing.
        snippet: snippet.filter(|s| s.contains(fts::MARK_OPEN)),
    })
}

/// The query-side encoder, built on first use.
///
/// None whenever semantic search isn't available: no helper, or the model isn't
/// installed. Checked on every call rather than cached, because the model can
/// arrive while the app is running — it's three `stat`s.
fn text_encoder(state: &AppState) -> Option<Arc<embed::TextEncoder>> {
    let helper = state.vision_helper.as_ref()?;
    let app_data = state.db_path.parent()?;
    if !embed::installed(app_data) {
        return None;
    }
    let mut guard = state.clip.lock().ok()?;
    if guard.is_none() {
        *guard = embed::TextEncoder::new(helper, &embed::model_dir(app_data)).map(Arc::new);
    }
    guard.clone()
}

/// Reciprocal-rank fusion constant, from the paper the method comes from.
/// Large enough that the gap between ranks 1 and 2 isn't overwhelming, small
/// enough that the top of each list still matters.
const RRF_K: f32 = 60.0;

/// How much each ranking counts. Text leads deliberately: a filename or an OCR
/// hit is evidence about this photo, while a cosine is a judgement about a
/// query that may not describe anything visual at all — "IMG_4821" still has a
/// nearest neighbour. At these weights a semantic-only result lands around
/// text position 60, so it fills in and promotes rather than displacing a text
/// match, and when nothing matches textually the semantic list is the answer.
const W_TEXT: f32 = 1.0;
const W_SEM: f32 = 0.5;

/// Contribution of one list's position (0-based) to the fused score.
fn rrf(position: usize, weight: f32) -> f32 {
    weight / (RRF_K + position as f32 + 1.0)
}

/// Everything the search must be true of: the filter the UI already had, plus
/// whatever the planner read out of the query itself. ANDed, and rebuilt per
/// query because a bound value is a boxed `ToSql`, not something to clone.
fn constraints(filter: &Option<Filter>, plan: Option<&query::Plan>) -> (Vec<String>, Vec<Bind>) {
    let (mut conds, mut binds) = filter_conditions(filter);
    if let Some(p) = plan {
        p.conditions(&mut conds, &mut binds);
    }
    (conds, binds)
}

/// The assets the constraints leave standing, for ranking to happen inside.
/// None when there are no constraints, which is the common case and saves
/// materialising every id in the library.
fn candidate_ids(
    conn: &Connection,
    filter: &Option<Filter>,
    plan: Option<&query::Plan>,
) -> Option<std::collections::HashSet<i64>> {
    let (conds, binds) = constraints(filter, plan);
    if conds.is_empty() {
        return None;
    }
    let sql = format!("SELECT id FROM assets{}", where_clause(&conds));
    let refs: Vec<&dyn rusqlite::types::ToSql> = binds.iter().map(|b| b.as_ref()).collect();
    let mut stmt = conn.prepare(&sql).ok()?;
    let rows = stmt.query_map(refs.as_slice(), |r| r.get::<_, i64>(0)).ok()?;
    Some(rows.flatten().collect())
}

/// Just the constraints, newest first — for a query that was nothing but them
/// ("videos in Goa last summer"). There is nothing to rank: every one of these
/// is equally an answer, so they're ordered the way the grid orders everything
/// else.
fn listing(
    conn: &Connection,
    filter: &Option<Filter>,
    plan: Option<&query::Plan>,
    limit: i64,
) -> Result<Vec<SearchHit>, String> {
    let (conds, mut binds) = constraints(filter, plan);
    let sql = format!(
        "SELECT {ASSET_COLS}, NULL FROM assets{} ORDER BY capture_ts DESC, name COLLATE NOCASE DESC LIMIT ?",
        where_clause(&conds)
    );
    binds.push(Box::new(limit));
    run_query(conn, &sql, &binds, map_search_hit)
}

/// Full-text hits, best first. Empty when nothing matches a whole token.
///
/// Tried twice: first requiring every word, then accepting any one of them.
/// Requiring every word is right for a couple of keywords and hopeless for a
/// phrase — no photo has "front", "Atlassian" and "logo" all in its indexed
/// text — so when the strict form finds nothing, rank by how many words matched
/// instead of giving up.
fn fts_hits(
    conn: &Connection,
    query: &str,
    filter: &Option<Filter>,
    plan: Option<&query::Plan>,
    limit: i64,
) -> Result<Vec<SearchHit>, String> {
    let run = |expr: String| -> Result<Vec<SearchHit>, String> {
        let (conds, mut binds) = constraints(filter, plan);
        let sql = format!(
            "{} SELECT {ASSET_COLS}, m.snip
             FROM assets JOIN m ON m.fts_id = assets.id{}
             ORDER BY m.rank, capture_ts DESC
             LIMIT ?",
            fts::ranked_cte(),
            where_clause(&conds)
        );
        binds.insert(0, Box::new(expr));
        binds.push(Box::new(limit));
        run_query(conn, &sql, &binds, map_search_hit)
    };
    if let Some(expr) = fts::match_query(query) {
        let strict = run(expr)?;
        if !strict.is_empty() {
            return Ok(strict);
        }
    }
    match fts::match_any(query) {
        Some(expr) => run(expr),
        None => Ok(Vec::new()),
    }
}

/// Substring hits — the search this used to do.
///
/// FTS5 indexes tokens, so it can't find "48" inside "IMG_4821" or "voice"
/// inside "INVOICE", and someone typing a fragment expects both to work.
fn like_hits(
    conn: &Connection,
    query: &str,
    filter: &Option<Filter>,
    plan: Option<&query::Plan>,
    limit: i64,
) -> Result<Vec<SearchHit>, String> {
    let (mut conds, mut binds) = constraints(filter, plan);
    let like = format!("%{}%", query.replace('%', "\\%").replace('_', "\\_"));
    conds.insert(
        0,
        "(name LIKE ? ESCAPE '\\' OR ocr LIKE ? ESCAPE '\\')".into(),
    );
    binds.insert(0, Box::new(like.clone()));
    binds.insert(1, Box::new(like));
    let sql = format!(
        "SELECT {ASSET_COLS}, NULL FROM assets{} ORDER BY capture_ts DESC LIMIT ?",
        where_clause(&conds)
    );
    binds.push(Box::new(limit));
    run_query(conn, &sql, &binds, map_search_hit)
}

/// Fetch the assets behind a list of semantic hits, keeping that order and
/// dropping anything the active filter excludes.
fn assets_in_order(
    conn: &Connection,
    ids: &[i64],
    filter: &Option<Filter>,
    plan: Option<&query::Plan>,
) -> Result<Vec<SearchHit>, String> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let (mut conds, mut binds) = constraints(filter, plan);
    let places = std::iter::repeat_n("?", ids.len()).collect::<Vec<_>>().join(",");
    conds.insert(0, format!("id IN ({places})"));
    for (i, id) in ids.iter().enumerate() {
        binds.insert(i, Box::new(*id));
    }
    let sql = format!(
        "SELECT {ASSET_COLS}, NULL FROM assets{}",
        where_clause(&conds)
    );
    let found = run_query(conn, &sql, &binds, map_search_hit)?;
    // SQL has no reason to honour the ranking, so reimpose it here.
    let mut by_id: std::collections::HashMap<i64, SearchHit> =
        found.into_iter().map(|h| (h.asset.id, h)).collect();
    Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
}

/// A search, and what the query was taken to mean.
///
/// The interpretation is part of the answer, not a detail: a query that was
/// read as "Bangalore, photos" has quietly excluded most of the library, and
/// the only honest way to show a filtered grid is to say what filtered it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchResult {
    hits: Vec<SearchHit>,
    /// Constraints read out of the query, in reading order.
    understood: Vec<query::Chip>,
    /// The part of the query that was matched against the photos themselves.
    phrase: Option<String>,
    /// Whether the look-of-the-photo half ran. False when the model isn't
    /// installed, so the UI can say the search was text-only.
    semantic: bool,
}

/// Search the index in natural language: the sentence is split into constraints
/// the index can answer exactly (place, person, date, camera, kind) and a
/// phrase describing the photo, which goes to full-text search and — when the
/// model is installed — to SigLIP, with the two rankings fused.
#[tauri::command]
async fn search_assets(
    query: String,
    filter: Option<Filter>,
    limit: i64,
    state: State<'_, AppState>,
) -> Result<SearchResult, String> {
    let raw = query.trim().to_string();
    if raw.is_empty() {
        return Ok(SearchResult {
            hits: Vec::new(),
            understood: Vec::new(),
            phrase: None,
            semantic: false,
        });
    }

    // Plan, and answer a constraints-only query, under one lock; then let it go
    // before the encoder, which runs a Core ML graph in another process and
    // must not be waited on with the database held.
    let (plan, listed) = {
        let conn = state.db.lock().unwrap();
        let vocab = query::Vocab::load(&conn);
        let plan = query::plan(&raw, &vocab, Local::now());
        let listed = if plan.phrase.is_empty() && plan.is_filtered() {
            Some(listing(&conn, &filter, Some(&plan), limit)?)
        } else {
            None
        };
        (plan, listed)
    };

    if let Some(hits) = listed {
        if !hits.is_empty() {
            return Ok(SearchResult {
                hits,
                understood: plan.chips,
                phrase: None,
                semantic: false,
            });
        }
    }

    // Either the sentence left a phrase to match, or the plan came to nothing
    // and the words themselves are all there is to go on. In the second case
    // the plan's constraints are dropped too: they just selected an empty set,
    // so searching inside them would also find nothing.
    let planned = !plan.phrase.is_empty();
    let phrase = if planned { plan.phrase.clone() } else { raw.clone() };
    let plan_sql = planned.then_some(&plan);

    // A character or two is a prefix someone is still typing, not a description.
    let vector = if phrase.chars().count() >= 3 {
        text_encoder(&state).and_then(|e| e.encode(&phrase))
    } else {
        None
    };

    let conn = state.db.lock().unwrap();

    // Text first, so the behaviour without a model is exactly what it was.
    let mut text = fts_hits(&conn, &phrase, &filter, plan_sql, limit)?;
    if text.is_empty() {
        text = like_hits(&conn, &phrase, &filter, plan_sql, limit)?;
    }

    let result = |hits: Vec<SearchHit>, semantic: bool| SearchResult {
        hits,
        understood: plan.chips.clone(),
        phrase: Some(phrase.clone()),
        semantic,
    };

    let Some(v) = vector else { return Ok(result(text, false)) };

    // Ask for more than we'll show: the fusion can promote something from deep
    // in this list, and a hit the filter excludes shouldn't cost us a slot.
    let sem = embed::search(
        &conn,
        &v,
        embed::MATCH_FLOOR,
        (limit as usize).saturating_mul(2).max(32),
        candidate_ids(&conn, &filter, plan_sql).as_ref(),
    );
    if sem.is_empty() {
        return Ok(result(text, true));
    }

    // Fuse by rank, never by score: BM25 is an unbounded negative number and a
    // cosine is bounded in [-1, 1], so adding them would mean whichever
    // happened to have the larger magnitude decided the order.
    let mut score: std::collections::HashMap<i64, f32> = std::collections::HashMap::new();
    for (i, h) in text.iter().enumerate() {
        *score.entry(h.asset.id).or_insert(0.0) += rrf(i, W_TEXT);
    }
    let mut extra = Vec::new();
    for (i, (id, _cos)) in sem.iter().enumerate() {
        let e = score.entry(*id).or_insert(0.0);
        *e += rrf(i, W_SEM);
        if !text.iter().any(|h| h.asset.id == *id) {
            extra.push(*id);
        }
    }

    // Text hits keep their relative order on a tie, because this starts from
    // their list and the sort below is stable.
    let mut all = text;
    all.extend(assets_in_order(&conn, &extra, &filter, plan_sql)?);
    all.sort_by(|a, b| {
        let (x, y) = (
            score.get(&a.asset.id).copied().unwrap_or(0.0),
            score.get(&b.asset.id).copied().unwrap_or(0.0),
        );
        y.total_cmp(&x)
    });
    all.truncate(limit.max(0) as usize);
    Ok(result(all, true))
}

/// What the UI needs to explain the state of semantic search: whether the model
/// is here at all, and how much of the library it has reached. Coverage lags
/// behind installing the model by however long the backfill pass takes.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SemanticStatus {
    installed: bool,
    embedded: i64,
    images: i64,
}

#[tauri::command]
async fn semantic_status(state: State<'_, AppState>) -> Result<SemanticStatus, String> {
    let installed = state
        .db_path
        .parent()
        .map(embed::installed)
        .unwrap_or(false);
    let conn = state.db.lock().unwrap();
    let (embedded, images) = embed::coverage(&conn);
    Ok(SemanticStatus {
        installed,
        embedded,
        images,
    })
}

#[derive(Serialize)]
struct FacetValue {
    value: String,
    count: i64,
}

#[derive(Serialize)]
struct Facets {
    cameras: Vec<FacetValue>,
    formats: Vec<FacetValue>,
    scenes: Vec<FacetValue>,
}

fn query_facet(conn: &Connection, sql: &str) -> rusqlite::Result<Vec<FacetValue>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| {
        Ok(FacetValue {
            value: r.get(0)?,
            count: r.get(1)?,
        })
    })?;
    rows.collect()
}

#[tauri::command]
async fn get_facets(state: State<'_, AppState>) -> Result<Facets, String> {
    let conn = state.db.lock().unwrap();
    let cameras = query_facet(
        &conn,
        "SELECT camera, COUNT(*) FROM assets \
         WHERE camera IS NOT NULL AND camera <> '' \
         GROUP BY camera ORDER BY COUNT(*) DESC, camera ASC",
    )
    .map_err(e2s)?;
    let formats = query_facet(
        &conn,
        "SELECT ext, COUNT(*) FROM assets \
         WHERE ext IS NOT NULL AND ext <> '' \
         GROUP BY ext ORDER BY COUNT(*) DESC, ext ASC",
    )
    .map_err(e2s)?;
    let scenes = query_facet(
        &conn,
        "SELECT label, COUNT(*) FROM asset_labels \
         GROUP BY label ORDER BY COUNT(*) DESC, label ASC LIMIT 60",
    )
    .map_err(e2s)?;
    Ok(Facets {
        cameras,
        formats,
        scenes,
    })
}

#[tauri::command]
fn set_favorite(id: i64, favorite: bool, state: State<AppState>) -> Result<(), String> {
    let mut conn = state.db.lock().unwrap();
    // The live flag and the durable mirror must move together, so: one transaction.
    let tx = db::write_tx(&mut conn).map_err(db_err)?;
    tx.execute(
        "UPDATE assets SET favorite = ?1 WHERE id = ?2",
        rusqlite::params![favorite as i64, id],
    )
    .map_err(db_err)?;
    // Mirror into the durable, path-keyed favorites table so the choice
    // survives re-indexing / switching folders.
    if favorite {
        tx.execute(
            "INSERT OR IGNORE INTO favorites(path) SELECT path FROM assets WHERE id=?1",
            [id],
        )
        .map_err(db_err)?;
    } else {
        tx.execute(
            "DELETE FROM favorites WHERE path = (SELECT path FROM assets WHERE id=?1)",
            [id],
        )
        .map_err(db_err)?;
    }
    tx.commit().map_err(db_err)?;
    drop(conn);
    sync_sidecar(state.inner(), false);
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    vision_quality: String, // "accurate" | "fast"
    store_in_folder: bool,  // write the portable .trove sidecar into the folder
}

#[tauri::command]
fn get_settings(state: State<AppState>) -> Result<Settings, String> {
    let conn = state.db.lock().unwrap();
    let vision_quality = conn
        .query_row("SELECT v FROM meta WHERE k='vision_quality'", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap_or_else(|_| "accurate".into());
    Ok(Settings {
        vision_quality,
        store_in_folder: sidecar::enabled(&conn),
    })
}

/// One place Trove keeps data on disk, for the Settings panel to name and open.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DataLocation {
    path: String,
    /// The same path with the user's home collapsed to `~`, the way Finder
    /// writes it. Computed here because only the backend knows `$HOME` — a
    /// frontend guess would shorten *another* user's home just as happily.
    display: String,
    /// False for a sidecar that hasn't been written yet — the path is still
    /// worth showing (it says where it *would* go), just not openable.
    exists: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DataLocations {
    /// The portable `.trove` sidecar inside the open folder; None if no folder
    /// is open.
    folder: Option<DataLocation>,
    /// Trove's own store on this Mac: the index database and thumbnail cache.
    app: DataLocation,
}

/// Collapse `home` at the front of `full` to `~`. Matches only on a path
/// boundary: a plain prefix test would render `/Users/vikram` as `~ram` for a
/// home of `/Users/vik`.
fn collapse_home(full: &str, home: &str) -> String {
    let home = home.trim_end_matches('/');
    if home.is_empty() {
        return full.to_string();
    }
    if full == home {
        return "~".to_string();
    }
    match full.strip_prefix(&format!("{home}/")) {
        Some(rest) => format!("~/{rest}"),
        None => full.to_string(),
    }
}

fn location(path: PathBuf) -> DataLocation {
    let full = path.to_string_lossy().to_string();
    let display = match std::env::var("HOME") {
        Ok(home) => collapse_home(&full, &home),
        Err(_) => full.clone(),
    };
    DataLocation {
        exists: path.exists(),
        path: full,
        display,
    }
}

/// Where the open folder's Trove data is kept — both inside the folder and on
/// this Mac — so the user can see and open either.
#[tauri::command]
fn get_data_locations(state: State<AppState>) -> Result<DataLocations, String> {
    let folder = state
        .root
        .lock()
        .unwrap()
        .clone()
        .map(|root| location(sidecar::dir(&root)));
    let app_dir = state
        .db_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| state.db_path.clone());
    Ok(DataLocations {
        folder,
        app: location(app_dir),
    })
}

/// Total bytes of every file under `root`, without following symlinks (a link
/// out of `.trove` must not count the folder it points at). Missing or
/// unreadable entries count as zero rather than failing the whole total.
fn dir_size(root: &std::path::Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                total += meta.len();
            }
        }
    }
    total
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DataSizes {
    /// Bytes in the open folder's `.trove`; None if no folder is open or the
    /// sidecar hasn't been written.
    folder: Option<u64>,
    /// Bytes in Trove's store on this Mac.
    app: Option<u64>,
}

/// How much disk each data location takes. Separate from `get_data_locations`
/// because walking a large thumbnail cache takes a moment: the paths show at
/// once and the sizes fill in after.
#[tauri::command]
async fn get_data_sizes(state: State<'_, AppState>) -> Result<DataSizes, String> {
    let folder = state.root.lock().unwrap().clone().map(|r| sidecar::dir(&r));
    let app = state.db_path.parent().map(|p| p.to_path_buf());
    tauri::async_runtime::spawn_blocking(move || {
        let size = |p: Option<PathBuf>| p.filter(|p| p.is_dir()).map(|p| dir_size(&p));
        DataSizes {
            folder: size(folder),
            app: size(app),
        }
    })
    .await
    .map_err(e2s)
}

/// Show a path in Finder: a folder opens to reveal its contents, a file is
/// selected in its parent. Opening the folder itself matters for `.trove`, which
/// is hidden — selecting it in the parent shows nothing unless the user has
/// hidden files turned on.
#[tauri::command]
fn open_in_finder(path: String) -> Result<(), String> {
    let p = std::path::Path::new(&path);
    if !p.exists() {
        return Err(format!("“{path}” doesn’t exist yet"));
    }
    let mut cmd = Command::new("open");
    if p.is_dir() {
        cmd.arg(&path);
    } else {
        cmd.args(["-R", &path]);
    }
    cmd.spawn().map_err(e2s)?;
    Ok(())
}

/// Toggle whether Trove writes its portable `.trove` sidecar into the open
/// folder. Turning it on immediately writes the current state out.
#[tauri::command]
fn set_store_in_folder(enabled: bool, state: State<AppState>) -> Result<(), String> {
    {
        let conn = state.db.lock().unwrap();
        conn.execute(
            "INSERT INTO meta(k,v) VALUES('sidecar_enabled',?1)
             ON CONFLICT(k) DO UPDATE SET v=excluded.v",
            [if enabled { "1" } else { "0" }],
        )
        .map_err(e2s)?;
    }
    if enabled {
        sync_sidecar(state.inner(), true);
    }
    Ok(())
}

/// Escape a string for use as the literal prefix of a SQL `LIKE ... ESCAPE '\'`
/// pattern, so folder paths containing `%` or `_` match only themselves.
fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

/// Reset all Trove-specific data for the currently open folder: delete its
/// portable `.trove` sidecar, drop this folder's durable favorites and face
/// names, and re-index from scratch (so analysis is re-derived). The media
/// files themselves are never touched.
#[tauri::command]
fn reset_folder(state: State<AppState>, app: tauri::AppHandle) -> Result<(), String> {
    let root = state
        .root
        .lock()
        .unwrap()
        .clone()
        .ok_or("No folder is open")?;

    // Remove the hidden portable sidecar (curation.json + analysis.db) that
    // Trove keeps inside the folder.
    let sidecar_dir = sidecar::dir(&root);
    if sidecar_dir.exists() {
        std::fs::remove_dir_all(&sidecar_dir).map_err(e2s)?;
    }

    // Stop the in-flight indexing run before clearing, so it can't reattach the
    // curation we're dropping (and isn't holding the write lock).
    supersede_indexing(&state);
    {
        let mut conn = state.db.lock().unwrap();
        let tx = db::write_tx(&mut conn).map_err(db_err)?;
        // Drop durable, path-keyed curation for files under this folder only,
        // leaving any other folder's favorites/names alone.
        let prefix = format!("{}/%", escape_like(&root.to_string_lossy()));
        tx.execute(
            "DELETE FROM favorites WHERE path LIKE ?1 ESCAPE '\\'",
            [&prefix],
        )
        .map_err(db_err)?;
        tx.execute(
            "DELETE FROM named_faces WHERE path LIKE ?1 ESCAPE '\\'",
            [&prefix],
        )
        .map_err(db_err)?;
        // Clear the live per-folder state so the UI updates immediately, before
        // the re-index / re-analysis finishes. (assets/faces hold only the open
        // folder; both are rebuilt by the re-index that follows.)
        tx.execute("UPDATE assets SET favorite = 0", [])
            .map_err(db_err)?;
        tx.execute("DELETE FROM people", []).map_err(db_err)?;
        tx.commit().map_err(db_err)?;
    }

    // Rebuild from scratch. With the sidecar gone and this folder's durable
    // curation cleared, nothing is reattached — a clean slate — and analysis is
    // re-derived in the background.
    start_indexing(&state, &app, root);
    Ok(())
}

/// Reset a single Trove feature's data, leaving everything else intact. Used by
/// the granular controls in the Danger zone. Media files are never touched.
///
/// - `faces`      — clear every name assigned to people (detected faces remain)
/// - `favorites`  — unstar everything
/// - `occasions`  — delete all saved occasions
/// - `slideshows` — delete all saved slideshow presets
/// - `recents`    — clear the recently-opened-folders list
#[tauri::command]
fn reset_feature(feature: String, state: State<AppState>) -> Result<(), String> {
    {
        let mut conn = state.db.lock().unwrap();
        let tx = db::write_tx(&mut conn).map_err(db_err)?;
        match feature.as_str() {
            "faces" => {
                // Drop the durable, path-keyed names and clear the live labels so
                // the People view updates immediately. Clusters/faces are kept.
                tx.execute("DELETE FROM named_faces", []).map_err(db_err)?;
                tx.execute("UPDATE people SET name = NULL", [])
                    .map_err(db_err)?;
            }
            "favorites" => {
                tx.execute("DELETE FROM favorites", []).map_err(db_err)?;
                tx.execute("UPDATE assets SET favorite = 0", [])
                    .map_err(db_err)?;
            }
            "occasions" => {
                tx.execute("DELETE FROM special_dates", []).map_err(db_err)?;
            }
            "slideshows" => {
                tx.execute("DELETE FROM slideshow_presets", [])
                    .map_err(db_err)?;
            }
            "recents" => {
                tx.execute("DELETE FROM recents", []).map_err(db_err)?;
            }
            other => return Err(format!("Unknown feature: {other}")),
        }
        tx.commit().map_err(db_err)?;
    }
    // Favorites and names live in the open folder's portable sidecar too; rewrite
    // it so the reset carries to the folder (no-op when disabled / no folder).
    if matches!(feature.as_str(), "faces" | "favorites") {
        sync_sidecar(state.inner(), false);
    }
    Ok(())
}

/// Reset app-wide settings and data to their defaults: clears preferences
/// (analysis quality, portable-data toggle), the recents list, saved
/// slideshows, and saved occasions, then closes the current folder. Media files
/// and any in-folder `.trove` data are left untouched; per-folder curation is
/// reset by `reset_folder`, not here.
#[tauri::command]
fn reset_app(state: State<AppState>, app: tauri::AppHandle) -> Result<(), String> {
    // Stop any in-flight indexing first, so it stops writing rows for the folder
    // we're about to clear (and releases the write lock). Nothing replaces it —
    // there's no folder left to index — so the UI is told the run is over.
    *state.root.lock().unwrap() = None;
    stop_indexing(&state, &app);
    {
        let mut conn = state.db.lock().unwrap();
        let tx = db::write_tx(&mut conn).map_err(db_err)?;
        tx.execute_batch(
            "DELETE FROM meta WHERE k IN ('vision_quality','sidecar_enabled','root','index_ver');
             DELETE FROM recents;
             DELETE FROM slideshow_presets;
             DELETE FROM special_dates;
             DELETE FROM assets;
             DELETE FROM faces;
             DELETE FROM asset_labels;
             DELETE FROM people;",
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
    }
    Ok(())
}

/// Change the analysis (OCR) quality and re-analyze photos with the new setting.
#[tauri::command]
fn set_vision_quality(
    quality: String,
    state: State<AppState>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let q = if quality == "fast" { "fast" } else { "accurate" };
    {
        let conn = state.db.lock().unwrap();
        conn.execute(
            "INSERT INTO meta(k,v) VALUES('vision_quality',?1)
             ON CONFLICT(k) DO UPDATE SET v=excluded.v",
            [q],
        )
        .map_err(e2s)?;
        // Re-run analysis for all images under the new quality.
        conn.execute("UPDATE assets SET vision_done=0 WHERE kind='image'", [])
            .map_err(e2s)?;
    }
    let root = state.root.lock().unwrap().clone();
    if let Some(r) = root {
        start_indexing(&state, &app, r);
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlaceCity {
    city: String,
    count: i64,
    lat: f64,
    lon: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlaceCountry {
    country: String,
    code: Option<String>, // ISO alpha-2, for the flag emoji
    count: i64,
    cities: Vec<PlaceCity>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Places {
    total: i64,
    no_location: i64,
    countries: Vec<PlaceCountry>,
}

/// Aggregated country → city counts (with representative coordinates for map
/// pins), plus the count of assets with no location — within the filter.
#[tauri::command]
async fn get_places(filter: Option<Filter>, state: State<'_, AppState>) -> Result<Places, String> {
    let (conds, binds) = filter_conditions(&filter);
    let params: Vec<&dyn rusqlite::types::ToSql> = binds.iter().map(|b| b.as_ref()).collect();
    let conn = state.db.lock().unwrap();

    let mut located = conds.clone();
    located.push("place_country IS NOT NULL".into());
    let sql = format!(
        "SELECT place_country, place_city, COUNT(*), AVG(lat), AVG(lon) FROM assets{} \
         GROUP BY place_country, place_city \
         ORDER BY place_country ASC, COUNT(*) DESC",
        where_clause(&located)
    );
    let mut stmt = conn.prepare(&sql).map_err(e2s)?;
    let rows = stmt
        .query_map(params.as_slice(), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, Option<f64>>(3)?,
                r.get::<_, Option<f64>>(4)?,
            ))
        })
        .map_err(e2s)?;

    let mut countries: Vec<PlaceCountry> = Vec::new();
    let mut located_total = 0i64;
    for row in rows {
        let (country, city, cnt, lat, lon) = row.map_err(e2s)?;
        located_total += cnt;
        if countries.last().map(|c| c.country.as_str()) != Some(country.as_str()) {
            countries.push(PlaceCountry {
                code: places::alpha2_for_name(&country),
                country: country.clone(),
                count: 0,
                cities: Vec::new(),
            });
        }
        let c = countries.last_mut().unwrap();
        c.count += cnt;
        c.cities.push(PlaceCity {
            city: city.unwrap_or_else(|| "Unknown".into()),
            count: cnt,
            lat: lat.unwrap_or(0.0),
            lon: lon.unwrap_or(0.0),
        });
    }

    let mut nl = conds.clone();
    nl.push("place_country IS NULL".into());
    let nl_sql = format!("SELECT COUNT(*) FROM assets{}", where_clause(&nl));
    let no_location: i64 = conn
        .query_row(&nl_sql, params.as_slice(), |r| r.get(0))
        .map_err(e2s)?;

    Ok(Places {
        total: located_total + no_location,
        no_location,
        countries,
    })
}

/// Assets at a place. `country = None` means the "no location" bucket; with a
/// country and no city, all assets in that country.
#[tauri::command]
async fn list_place_assets(
    country: Option<String>,
    city: Option<String>,
    filter: Option<Filter>,
    state: State<'_, AppState>,
) -> Result<Vec<Asset>, String> {
    let (mut conds, mut binds) = filter_conditions(&filter);
    match country {
        None => conds.push("place_country IS NULL".into()),
        Some(c) => {
            conds.push("place_country = ?".into());
            binds.push(Box::new(c));
            if let Some(ci) = city {
                conds.push("place_city = ?".into());
                binds.push(Box::new(ci));
            }
        }
    }
    let sql = format!(
        "SELECT {ASSET_COLS} FROM assets{} ORDER BY capture_ts ASC, name COLLATE NOCASE ASC",
        where_clause(&conds)
    );
    let conn = state.db.lock().unwrap();
    run_asset_query(&conn, &sql, &binds)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Person {
    cluster_id: i64,
    name: Option<String>,
    count: i64,
    path: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// Clustered people (≥2 faces) within the filter, each with a representative
/// face (largest) for a thumbnail. Best-effort recognition.
#[tauri::command]
async fn get_people(filter: Option<Filter>, state: State<'_, AppState>) -> Result<Vec<Person>, String> {
    let (conds, binds) = filter_conditions(&filter);
    let params: Vec<&dyn rusqlite::types::ToSql> = binds.iter().map(|b| b.as_ref()).collect();
    let conn = state.db.lock().unwrap();
    let sql = format!(
        "WITH filtered AS (SELECT id FROM assets{}), \
         ranked AS ( \
           SELECT f.cluster_id AS cid, a.path AS path, f.x AS x, f.y AS y, f.w AS w, f.h AS h, \
             ROW_NUMBER() OVER (PARTITION BY f.cluster_id ORDER BY f.w*f.h DESC) AS rn, \
             COUNT(*) OVER (PARTITION BY f.cluster_id) AS cnt \
           FROM faces f JOIN assets a ON a.id = f.asset_id \
           WHERE f.cluster_id IS NOT NULL AND f.asset_id IN (SELECT id FROM filtered) \
         ) \
         SELECT r.cid, r.cnt, r.path, r.x, r.y, r.w, r.h, p.name \
         FROM ranked r LEFT JOIN people p ON p.cluster_id = r.cid \
         WHERE r.rn = 1 AND r.cnt >= 2 \
         ORDER BY r.cnt DESC, r.cid ASC",
        where_clause(&conds)
    );
    let mut stmt = conn.prepare(&sql).map_err(e2s)?;
    let rows = stmt
        .query_map(params.as_slice(), |r| {
            Ok(Person {
                cluster_id: r.get(0)?,
                count: r.get(1)?,
                path: r.get(2)?,
                x: r.get(3)?,
                y: r.get(4)?,
                w: r.get(5)?,
                h: r.get(6)?,
                name: r.get(7)?,
            })
        })
        .map_err(e2s)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(e2s)?);
    }
    Ok(out)
}

#[tauri::command]
async fn list_person_assets(
    cluster_id: i64,
    filter: Option<Filter>,
    state: State<'_, AppState>,
) -> Result<Vec<Asset>, String> {
    let (mut conds, mut binds) = filter_conditions(&filter);
    conds.push("id IN (SELECT asset_id FROM faces WHERE cluster_id = ?)".into());
    binds.push(Box::new(cluster_id));
    let sql = format!(
        "SELECT {ASSET_COLS} FROM assets{} ORDER BY capture_ts ASC, name COLLATE NOCASE ASC",
        where_clause(&conds)
    );
    let conn = state.db.lock().unwrap();
    run_asset_query(&conn, &sql, &binds)
}

// ---------- Slideshow ----------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SlideshowQuery {
    #[serde(default)]
    kinds: Vec<String>, // empty = all
    #[serde(default)]
    favorite_only: bool,
    #[serde(default)]
    month_days: Vec<(u32, u32)>, // recurring (month,day); empty = all dates
    #[serde(default)]
    person_cluster_ids: Vec<i64>, // any-of; empty = anyone
    #[serde(default)]
    order: String, // "shuffle" | "chronological"
    #[serde(default)]
    limit: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SlideshowItem {
    #[serde(flatten)]
    asset: Asset,
    people: Vec<String>,
    place: Option<String>,
}

fn place_label(city: Option<String>, country: Option<String>) -> Option<String> {
    match (city, country) {
        (Some(c), Some(co)) => Some(format!("{c}, {co}")),
        (Some(c), None) => Some(c),
        (None, Some(co)) => Some(co),
        (None, None) => None,
    }
}

/// Build the WHERE conditions + binds shared by the slideshow list/count.
fn slideshow_conditions(q: &SlideshowQuery) -> (Vec<String>, Vec<Bind>) {
    let mut conds: Vec<String> = Vec::new();
    let mut binds: Vec<Bind> = Vec::new();
    if !q.kinds.is_empty() {
        let ph = q.kinds.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        conds.push(format!("kind IN ({ph})"));
        for k in &q.kinds {
            binds.push(Box::new(k.clone()));
        }
    }
    if q.favorite_only {
        conds.push("favorite = 1".into());
    }
    if !q.month_days.is_empty() {
        let group = q
            .month_days
            .iter()
            .map(|_| "(month = ? AND day = ?)")
            .collect::<Vec<_>>()
            .join(" OR ");
        conds.push(format!("({group})"));
        for (m, d) in &q.month_days {
            binds.push(Box::new(*m as i64));
            binds.push(Box::new(*d as i64));
        }
    }
    if !q.person_cluster_ids.is_empty() {
        let ph = q
            .person_cluster_ids
            .iter()
            .map(|_| "?")
            .collect::<Vec<_>>()
            .join(",");
        conds.push(format!(
            "id IN (SELECT asset_id FROM faces WHERE cluster_id IN ({ph}))"
        ));
        for c in &q.person_cluster_ids {
            binds.push(Box::new(*c));
        }
    }
    (conds, binds)
}

/// Fill in the named people in each item, in one query (avoids N+1 queries).
fn attach_people(conn: &Connection, items: &mut [SlideshowItem]) -> Result<(), String> {
    if !items.is_empty() {
        use std::collections::HashMap;
        let ids: Vec<String> = items.iter().map(|it| it.asset.id.to_string()).collect();
        let names_sql = format!(
            "SELECT f.asset_id, p.name FROM faces f JOIN people p ON p.cluster_id = f.cluster_id \
             WHERE p.name IS NOT NULL AND f.asset_id IN ({})",
            ids.join(",")
        );
        let mut by_asset: HashMap<i64, Vec<String>> = HashMap::new();
        let mut nstmt = conn.prepare(&names_sql).map_err(e2s)?;
        let nrows = nstmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(e2s)?;
        for row in nrows {
            let (aid, name) = row.map_err(e2s)?;
            let entry = by_asset.entry(aid).or_default();
            if !entry.contains(&name) {
                entry.push(name);
            }
        }
        for it in items.iter_mut() {
            if let Some(names) = by_asset.remove(&it.asset.id) {
                it.people = names;
            }
        }
    }
    Ok(())
}

/// Assets matching a slideshow query, each carrying caption extras (the named
/// people it contains and a place label). The three filter groups stack (AND).
#[tauri::command]
async fn list_slideshow_assets(
    query: SlideshowQuery,
    state: State<'_, AppState>,
) -> Result<Vec<SlideshowItem>, String> {
    let (conds, mut binds) = slideshow_conditions(&query);
    let order = if query.order == "shuffle" {
        "RANDOM()"
    } else {
        "capture_ts ASC, name COLLATE NOCASE ASC"
    };
    let limit = query.limit.unwrap_or(5000).clamp(1, 20000);
    let sql = format!(
        "SELECT {ASSET_COLS}, place_city, place_country FROM assets{} ORDER BY {order} LIMIT ?",
        where_clause(&conds)
    );
    binds.push(Box::new(limit));

    let conn = state.db.lock().unwrap();
    let params: Vec<&dyn rusqlite::types::ToSql> = binds.iter().map(|b| b.as_ref()).collect();
    let mut stmt = conn.prepare(&sql).map_err(e2s)?;
    let rows = stmt
        .query_map(params.as_slice(), |r| {
            let asset = map_asset(r)?;
            let city: Option<String> = r.get(12)?;
            let country: Option<String> = r.get(13)?;
            Ok(SlideshowItem {
                asset,
                people: Vec::new(),
                place: place_label(city, country),
            })
        })
        .map_err(e2s)?;
    let mut items: Vec<SlideshowItem> = Vec::new();
    for row in rows {
        items.push(row.map_err(e2s)?);
    }

    attach_people(&conn, &mut items)?;
    Ok(items)
}

/// Count assets matching a slideshow query (for the live match indicator).
#[tauri::command]
async fn count_slideshow_assets(query: SlideshowQuery, state: State<'_, AppState>) -> Result<i64, String> {
    let (conds, binds) = slideshow_conditions(&query);
    let sql = format!("SELECT COUNT(*) FROM assets{}", where_clause(&conds));
    let conn = state.db.lock().unwrap();
    let params: Vec<&dyn rusqlite::types::ToSql> = binds.iter().map(|b| b.as_ref()).collect();
    conn.query_row(&sql, params.as_slice(), |r| r.get(0))
        .map_err(e2s)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SlideshowPreset {
    id: i64,
    name: String,
    config: String,
    created_at: i64,
}

#[tauri::command]
fn list_slideshow_presets(state: State<AppState>) -> Result<Vec<SlideshowPreset>, String> {
    let conn = state.db.lock().unwrap();
    let mut stmt = conn
        .prepare("SELECT id, name, config, created_at FROM slideshow_presets ORDER BY created_at DESC")
        .map_err(e2s)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(SlideshowPreset {
                id: r.get(0)?,
                name: r.get(1)?,
                config: r.get(2)?,
                created_at: r.get(3)?,
            })
        })
        .map_err(e2s)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(e2s)?);
    }
    Ok(out)
}

#[tauri::command]
fn save_slideshow_preset(
    name: String,
    config: String,
    state: State<AppState>,
) -> Result<SlideshowPreset, String> {
    let now = now_unix();
    let conn = state.db.lock().unwrap();
    conn.execute(
        "INSERT INTO slideshow_presets(name, config, created_at) VALUES(?1, ?2, ?3)",
        rusqlite::params![name, config, now],
    )
    .map_err(e2s)?;
    let id = conn.last_insert_rowid();
    Ok(SlideshowPreset {
        id,
        name,
        config,
        created_at: now,
    })
}

#[tauri::command]
fn delete_slideshow_preset(id: i64, state: State<AppState>) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    conn.execute("DELETE FROM slideshow_presets WHERE id = ?1", [id])
        .map_err(e2s)?;
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SpecialDateRow {
    id: i64,
    month: u32,
    day: u32,
    label: Option<String>,
    count: i64, // assets matching this month/day in the current folder
}

/// Saved occasions (recurring month/day), each with its asset count, sorted by
/// calendar position.
#[tauri::command]
fn list_special_dates(state: State<AppState>) -> Result<Vec<SpecialDateRow>, String> {
    let conn = state.db.lock().unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT s.id, s.month, s.day, s.label, \
               (SELECT COUNT(*) FROM assets a WHERE a.month = s.month AND a.day = s.day) \
             FROM special_dates s ORDER BY s.month, s.day",
        )
        .map_err(e2s)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(SpecialDateRow {
                id: r.get(0)?,
                month: r.get(1)?,
                day: r.get(2)?,
                label: r.get(3)?,
                count: r.get(4)?,
            })
        })
        .map_err(e2s)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(e2s)?);
    }
    Ok(out)
}

#[tauri::command]
fn add_special_date(
    month: u32,
    day: u32,
    label: Option<String>,
    state: State<AppState>,
) -> Result<SpecialDateRow, String> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return Err("Invalid date".into());
    }
    let now = now_unix();
    let conn = state.db.lock().unwrap();
    conn.execute(
        "INSERT INTO special_dates(month, day, label, created_at) VALUES(?1, ?2, ?3, ?4)",
        rusqlite::params![month, day, label, now],
    )
    .map_err(e2s)?;
    let id = conn.last_insert_rowid();
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM assets WHERE month = ?1 AND day = ?2",
            rusqlite::params![month, day],
            |r| r.get(0),
        )
        .map_err(e2s)?;
    Ok(SpecialDateRow {
        id,
        month,
        day,
        label,
        count,
    })
}

#[tauri::command]
fn delete_special_date(id: i64, state: State<AppState>) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    conn.execute("DELETE FROM special_dates WHERE id = ?1", [id])
        .map_err(e2s)?;
    Ok(())
}

/// Persist a cluster's current name into the durable, path-keyed `named_faces`
/// table so it can be reattached after the folder is re-indexed (which assigns
/// fresh cluster ids). Keyed by file path + face centre. A cleared name removes
/// the durable entries for that cluster's faces.
fn record_cluster_label(conn: &rusqlite::Connection, cluster_id: i64) -> rusqlite::Result<()> {
    let name: Option<String> = conn
        .query_row(
            "SELECT name FROM people WHERE cluster_id=?1",
            [cluster_id],
            |r| r.get(0),
        )
        .unwrap_or(None);
    // Drop any prior labels for this cluster's faces first.
    conn.execute(
        "DELETE FROM named_faces WHERE (path, cx, cy) IN (
            SELECT a.path, ROUND(f.x + f.w/2.0, 3), ROUND(f.y + f.h/2.0, 3)
            FROM faces f JOIN assets a ON a.id = f.asset_id
            WHERE f.cluster_id = ?1
         )",
        [cluster_id],
    )?;
    if let Some(n) = name {
        conn.execute(
            "INSERT OR REPLACE INTO named_faces(path, cx, cy, name)
             SELECT a.path, ROUND(f.x + f.w/2.0, 3), ROUND(f.y + f.h/2.0, 3), ?2
             FROM faces f JOIN assets a ON a.id = f.asset_id
             WHERE f.cluster_id = ?1",
            rusqlite::params![cluster_id, n],
        )?;
    }
    Ok(())
}

/// Merge one person cluster into another (user confirms they're the same
/// person). Faces move to `target`; `source` is removed. Keeps `target`'s name,
/// falling back to `source`'s if target has none.
#[tauri::command]
fn merge_people(source: i64, target: i64, state: State<AppState>) -> Result<(), String> {
    if source == target {
        return Ok(());
    }
    let mut conn = state.db.lock().unwrap();
    let tx = db::write_tx(&mut conn).map_err(db_err)?;
    let target_name: Option<String> = tx
        .query_row("SELECT name FROM people WHERE cluster_id=?1", [target], |r| {
            r.get(0)
        })
        .unwrap_or(None);
    if target_name.is_none() {
        let source_name: Option<String> = tx
            .query_row("SELECT name FROM people WHERE cluster_id=?1", [source], |r| {
                r.get(0)
            })
            .unwrap_or(None);
        if let Some(n) = source_name {
            tx.execute(
                "INSERT INTO people(cluster_id, name) VALUES(?1, ?2)
                 ON CONFLICT(cluster_id) DO UPDATE SET name=excluded.name",
                rusqlite::params![target, n],
            )
            .map_err(db_err)?;
        }
    }
    tx.execute(
        "UPDATE faces SET cluster_id=?1 WHERE cluster_id=?2",
        rusqlite::params![target, source],
    )
    .map_err(db_err)?;
    tx.execute("DELETE FROM people WHERE cluster_id=?1", [source])
        .map_err(db_err)?;
    // The source's durable labels (path-keyed) now belong to the target.
    record_cluster_label(&tx, target).map_err(db_err)?;
    tx.commit().map_err(db_err)?;
    // The target now owns both clusters' faces, so one refresh covers all of
    // the photos whose searchable people changed.
    let _ = fts::update_cluster(&mut conn, target);
    drop(conn);
    // Names changed and cluster assignments changed -> refresh both sidecars.
    sync_sidecar(state.inner(), true);
    Ok(())
}

#[tauri::command]
fn rename_person(cluster_id: i64, name: String, state: State<AppState>) -> Result<(), String> {
    let name = name.trim();
    let value: Option<&str> = if name.is_empty() { None } else { Some(name) };
    let mut conn = state.db.lock().unwrap();
    let tx = db::write_tx(&mut conn).map_err(db_err)?;
    tx.execute(
        "INSERT INTO people(cluster_id, name) VALUES(?1, ?2)
         ON CONFLICT(cluster_id) DO UPDATE SET name = excluded.name",
        rusqlite::params![cluster_id, value],
    )
    .map_err(db_err)?;
    // Persist by face position so the name survives re-indexing.
    record_cluster_label(&tx, cluster_id).map_err(db_err)?;
    tx.commit().map_err(db_err)?;
    // A person's name is searchable text, so refresh their photos' index rows.
    let _ = fts::update_cluster(&mut conn, cluster_id);
    drop(conn);
    sync_sidecar(state.inner(), false);
    Ok(())
}

/// File mtime in whole seconds, or 0 if it can't be read. Part of every
/// thumbnail's cache key, so an edited file re-renders.
fn mtime_secs(path: &std::path::Path) -> i64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Run thumbnail work on a blocking thread and hand back its result.
///
/// Thumbnailing shells out to `sips` / `ffmpeg` / `qlmanage`, which costs
/// hundreds of milliseconds per file. Tauri runs a plain (non-`async`) command
/// on the main thread, so doing this inline froze the whole window whenever a
/// folder of not-yet-cached items scrolled into view — the tree couldn't even
/// paint its own loading rows. Off-thread, the window stays live no matter how
/// much thumbnailing is queued behind it.
async fn off_thread<F>(f: F) -> Result<Option<String>, String>
where
    F: FnOnce() -> Option<PathBuf> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || f().map(|p| p.to_string_lossy().to_string()))
        .await
        .map_err(e2s)
}

#[tauri::command]
async fn get_face_thumb(
    path: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    size: u32,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let cache_dir = state.cache_dir.clone();
    off_thread(move || {
        let mtime = mtime_secs(std::path::Path::new(&path));
        thumbs::face_thumb(&cache_dir, &path, mtime, (x, y, w, h), size.clamp(48, 512))
    })
    .await
}

#[tauri::command]
async fn get_thumb(
    path: String,
    size: u32,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let cache_dir = state.cache_dir.clone();
    off_thread(move || {
        let p = std::path::Path::new(&path);
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        let kind = metadata::classify(&ext);
        thumbs::ensure(&cache_dir, &path, kind, mtime_secs(p), size.clamp(48, 1024))
    })
    .await
}

/// A cached, screen-sized preview for an image (so we don't decode the full
/// multi-megapixel/HEIC original on every step). Returns None for non-images —
/// the frontend renders those (video/pdf/audio) natively from the original.
#[tauri::command]
async fn get_preview(
    path: String,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let cache_dir = state.cache_dir.clone();
    off_thread(move || {
        let p = std::path::Path::new(&path);
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        if metadata::classify(&ext) != "image" {
            return None;
        }
        thumbs::ensure(&cache_dir, &path, "image", mtime_secs(p), 2560)
    })
    .await
}

/// Rename an asset on disk (within its folder) and update the index. Returns the
/// updated row so the UI can refresh the selection.
#[tauri::command]
fn rename_asset(path: String, name: String, state: State<AppState>) -> Result<Asset, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Name can’t be empty".into());
    }
    if name.contains('/') || name.contains('\\') || name == "." || name == ".." {
        return Err("Name can’t contain slashes".into());
    }
    let old = std::path::Path::new(&path);
    let parent = old.parent().ok_or("File has no parent folder")?;
    let new_path = parent.join(name);
    let new_path_str = new_path.to_string_lossy().to_string();

    if new_path_str != path && new_path.exists() {
        // Allow case-only renames on case-insensitive filesystems.
        let same = matches!(
            (new_path.canonicalize(), old.canonicalize()),
            (Ok(a), Ok(b)) if a == b
        );
        if !same {
            return Err(format!("“{name}” already exists in this folder"));
        }
    }

    std::fs::rename(old, &new_path).map_err(e2s)?;
    let ext = new_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase());

    let mut conn = state.db.lock().unwrap();
    let tx = db::write_tx(&mut conn).map_err(db_err)?;
    tx.execute(
        "UPDATE assets SET path=?1, name=?2, ext=?3 WHERE path=?4",
        rusqlite::params![new_path_str, name, ext, path],
    )
    .map_err(db_err)?;
    let asset = tx
        .query_row(
            &format!("SELECT {ASSET_COLS} FROM assets WHERE path=?1"),
            [&new_path_str],
            map_asset,
        )
        .map_err(e2s)?;
    // Keep the searchable name in step with the file name, in the same
    // transaction so search can't see one without the other.
    fts::update_asset(&tx, asset.id).map_err(db_err)?;
    tx.commit().map_err(db_err)?;
    Ok(asset)
}

/// Move an asset to the system Trash (reversible) and drop it from the index.
#[tauri::command]
fn reveal_in_finder(path: String) -> Result<(), String> {
    Command::new("open")
        .args(["-R", &path])
        .spawn()
        .map_err(e2s)?;
    Ok(())
}

// ---- Trips ---------------------------------------------------------------

/// Every located photo and video, in real time order, for `trips`.
fn trip_points(conn: &Connection) -> Result<Vec<trips::Point>, String> {
    let sql = "SELECT id, COALESCE(utc_ts, capture_ts), tz_min, lat, lon, alt,
                      place_city, place_region, place_country, favorite, kind, path
               FROM assets
               WHERE lat IS NOT NULL AND lon IS NOT NULL AND kind IN ('image','video')
               ORDER BY 2, id";
    run_query(conn, sql, &[], |r| {
        let lon: f64 = r.get(4)?;
        Ok(trips::Point {
            id: r.get(0)?,
            ts: r.get(1)?,
            tz_min: r
                .get::<_, Option<i32>>(2)?
                .unwrap_or_else(|| metadata::offset_from_lon(lon)),
            lat: r.get(3)?,
            lon,
            alt: r.get(5)?,
            city: r.get(6)?,
            region: r.get(7)?,
            country: r.get(8)?,
            favorite: r.get::<_, i64>(9)? != 0,
            image: r.get::<_, String>(10)? == "image",
            path: r.get(11)?,
        })
    })
}

/// The home the user chose (kept in `meta`, so it holds across folders), else
/// one guessed from this folder's photos.
fn trip_home(conn: &Connection, points: &[trips::Point]) -> Option<trips::Home> {
    let chosen = conn
        .query_row("SELECT v FROM meta WHERE k='home'", [], |r| r.get::<_, String>(0))
        .ok()
        .and_then(|v| {
            let (a, b) = v.split_once(',')?;
            Some((a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?))
        });
    match chosen {
        Some((lat, lon)) => {
            let p = places::locate(lat, lon);
            Some(trips::Home { lat, lon, name: p.city, country: p.country, chosen: true })
        }
        None => trips::guess_home(points),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TripsOverview {
    home: Option<trips::Home>,
    totals: trips::Totals,
    /// Located photos in the folder; 0 means trips can't be found at all.
    located: usize,
    trips: Vec<trips::Trip>,
}

fn compute_trips(conn: &Connection) -> Result<(Vec<trips::Point>, Option<trips::Home>, Vec<trips::Trip>), String> {
    let points = trip_points(conn)?;
    let home = trip_home(conn, &points);
    let found = match &home {
        Some(h) => trips::find_trips(&points, h),
        None => Vec::new(),
    };
    Ok((points, home, found))
}

/// Trips in the open folder, newest first, with totals.
#[tauri::command]
async fn get_trips(state: State<'_, AppState>) -> Result<TripsOverview, String> {
    let conn = state.db.lock().unwrap();
    let (points, home, mut found) = compute_trips(&conn)?;
    let totals = trips::totals(&points, &found);
    found.reverse();
    Ok(TripsOverview { home, totals, located: points.len(), trips: found })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TripDetail {
    #[serde(flatten)]
    trip: trips::Trip,
    days: Vec<trips::TripDay>,
    route: Vec<trips::RoutePoint>,
}

/// One trip with its day-by-day log and route.
#[tauri::command]
async fn get_trip(id: String, state: State<'_, AppState>) -> Result<Option<TripDetail>, String> {
    let conn = state.db.lock().unwrap();
    let (_, _, found) = compute_trips(&conn)?;
    Ok(found.into_iter().find(|t| t.id == id).map(|mut t| TripDetail {
        days: std::mem::take(&mut t.days),
        route: std::mem::take(&mut t.route),
        trip: t,
    }))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BusiestDay {
    /// Local date, `YYYY-MM-DD`.
    date: String,
    count: usize,
    place: Option<String>,
    cover_id: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TravelOverview {
    home: Option<trips::Home>,
    #[serde(flatten)]
    stats: travel::Stats,
    busiest_day: Option<BusiestDay>,
    /// The photos the records point at, so each one can open.
    assets: Vec<Asset>,
}

/// The day with the most photos and videos, located or not.
fn busiest_day(conn: &Connection, year: Option<i32>) -> Result<Option<BusiestDay>, String> {
    let yf = if year.is_some() { "AND year = ?1" } else { "" };
    let binds: Vec<Bind> = year.map(|y| Box::new(y) as Bind).into_iter().collect();
    let top = run_query(
        conn,
        &format!(
            "SELECT year, month, day, COUNT(*) FROM assets WHERE kind IN ('image','video') {yf}
             GROUP BY year, month, day ORDER BY 4 DESC, 1 DESC, 2 DESC, 3 DESC LIMIT 1"
        ),
        &binds,
        |r| Ok((r.get::<_, i32>(0)?, r.get::<_, i32>(1)?, r.get::<_, i32>(2)?, r.get::<_, i64>(3)?)),
    )?;
    let Some((y, m, d, n)) = top.into_iter().next() else { return Ok(None) };
    if n < 2 {
        return Ok(None);
    }
    let day: Vec<Bind> = vec![Box::new(y), Box::new(m), Box::new(d)];
    let place = run_query(
        conn,
        "SELECT place_city FROM assets WHERE year=?1 AND month=?2 AND day=?3 AND place_city IS NOT NULL
         GROUP BY place_city ORDER BY COUNT(*) DESC LIMIT 1",
        &day,
        |r| r.get::<_, String>(0),
    )?
    .into_iter()
    .next();
    let cover_id = run_query(
        conn,
        &format!(
            "SELECT id FROM assets WHERE year=?1 AND month=?2 AND day=?3 AND kind='image'
             ORDER BY favorite DESC, capture_ts LIMIT 1 OFFSET {}",
            0
        ),
        &day,
        |r| r.get::<_, i64>(0),
    )?
    .into_iter()
    .next();
    Ok(Some(BusiestDay { date: format!("{y:04}-{m:02}-{d:02}"), count: n as usize, place, cover_id }))
}

/// Travel stats and the globe's data, for one year or all time.
#[tauri::command]
async fn get_travel(year: Option<i32>, state: State<'_, AppState>) -> Result<TravelOverview, String> {
    let conn = state.db.lock().unwrap();
    let (points, home, found) = compute_trips(&conn)?;
    let stats = travel::stats(&points, &found, home.as_ref(), year);
    let busiest_day = busiest_day(&conn, year)?;

    let mut ids: Vec<i64> = [
        stats.highest.as_ref().map(|s| s.id),
        stats.farthest.as_ref().map(|s| s.id),
        stats.longest_day.as_ref().and_then(|d| d.cover_id),
        stats.top_place.as_ref().map(|p| p.cover_id),
        stats.golden.as_ref().and_then(|g| g.cover_id),
        busiest_day.as_ref().and_then(|d| d.cover_id),
    ]
    .into_iter()
    .flatten()
    .collect();
    ids.sort_unstable();
    ids.dedup();
    let assets = if ids.is_empty() {
        Vec::new()
    } else {
        let list = ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
        run_asset_query(&conn, &format!("SELECT {ASSET_COLS} FROM assets WHERE id IN ({list})"), &[])?
    };
    Ok(TravelOverview { home, stats, busiest_day, assets })
}

/// Photos per trip in Play My Year, besides its title card.
const REEL_PER_TRIP: usize = 8;

/// One trip in Play My Year: what the title card says and the photos after it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReelTrip {
    id: String,
    name: String,
    start_date: String,
    end_date: String,
    nights: i64,
    km: f64,
    count: usize,
    countries: Vec<String>,
    /// The trip's cover photo, behind its title card.
    cover: Option<Asset>,
    photos: Vec<SlideshowItem>,
}

/// The trips of a year (or all time), oldest first, each with a few photos
/// for Play My Year: favourites first, the rest spread through the trip.
#[tauri::command]
async fn get_year_reel(year: Option<i32>, state: State<'_, AppState>) -> Result<Vec<ReelTrip>, String> {
    use std::collections::HashMap;
    let conn = state.db.lock().unwrap();
    let (_, _, found) = compute_trips(&conn)?;
    let mut trips: Vec<trips::Trip> = found
        .into_iter()
        .filter(|t| year.map_or(true, |y| t.start_date.get(..4) == Some(y.to_string().as_str())))
        .collect();
    trips.sort_by_key(|t| t.start_ts);
    if trips.is_empty() {
        return Ok(Vec::new());
    }

    // Every photo of every trip in one query, images only.
    conn.execute_batch("CREATE TEMP TABLE IF NOT EXISTS reel_ids(id INTEGER PRIMARY KEY); DELETE FROM reel_ids;")
        .map_err(e2s)?;
    {
        let mut ins = conn.prepare("INSERT OR IGNORE INTO reel_ids(id) VALUES (?1)").map_err(e2s)?;
        for t in &trips {
            for id in t.ids.iter().chain(std::iter::once(&t.cover_id)) {
                ins.execute([id]).map_err(e2s)?;
            }
        }
    }
    let sql = format!(
        "SELECT {ASSET_COLS}, place_city, place_country FROM assets
         WHERE id IN (SELECT id FROM reel_ids) AND kind = 'image'"
    );
    let by_id: HashMap<i64, SlideshowItem> = run_query(&conn, &sql, &[], |r| {
        Ok(SlideshowItem {
            asset: map_asset(r)?,
            people: Vec::new(),
            place: place_label(r.get(12)?, r.get(13)?),
        })
    })?
    .into_iter()
    .map(|it| (it.asset.id, it))
    .collect();

    let mut out: Vec<ReelTrip> = Vec::with_capacity(trips.len());
    for t in trips {
        // `ids` is already in time order.
        let pool: Vec<&SlideshowItem> = t.ids.iter().filter_map(|id| by_id.get(id)).collect();
        let favs: Vec<bool> = pool.iter().map(|it| it.asset.favorite).collect();
        let photos = travel::pick_spread(&favs, REEL_PER_TRIP)
            .into_iter()
            .map(|i| SlideshowItem { asset: pool[i].asset.clone(), people: Vec::new(), place: pool[i].place.clone() })
            .collect();
        out.push(ReelTrip {
            cover: by_id.get(&t.cover_id).map(|c| c.asset.clone()),
            id: t.id,
            name: t.name,
            start_date: t.start_date,
            end_date: t.end_date,
            nights: t.nights,
            km: t.km_ground + t.km_air,
            count: t.count,
            countries: t.countries,
            photos,
        });
    }
    for t in &mut out {
        attach_people(&conn, &mut t.photos)?;
    }
    Ok(out)
}

/// Write a PNG the page drew (the share card) to where the user chose.
#[tauri::command]
async fn save_png(path: String, data: String) -> Result<(), String> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(e2s)?;
    if !bytes.starts_with(b"\x89PNG") {
        return Err("Not a PNG image".into());
    }
    std::fs::write(&path, bytes).map_err(e2s)
}

/// A trip's photos and videos: the located ones that make it up, plus
/// camera shots without a location taken while it was on.
#[tauri::command]
async fn list_trip_assets(id: String, state: State<'_, AppState>) -> Result<Vec<Asset>, String> {
    let conn = state.db.lock().unwrap();
    let (_, _, found) = compute_trips(&conn)?;
    let Some(t) = found.into_iter().find(|t| t.id == id) else {
        return Ok(Vec::new());
    };
    conn.execute_batch("CREATE TEMP TABLE IF NOT EXISTS trip_ids(id INTEGER PRIMARY KEY); DELETE FROM trip_ids;")
        .map_err(e2s)?;
    {
        let mut ins = conn.prepare("INSERT OR IGNORE INTO trip_ids(id) VALUES (?1)").map_err(e2s)?;
        for id in &t.ids {
            ins.execute([id]).map_err(e2s)?;
        }
    }
    let sql = format!(
        "SELECT {ASSET_COLS} FROM assets
         WHERE id IN (SELECT id FROM trip_ids)
            OR (lat IS NULL AND camera IS NOT NULL AND kind IN ('image','video')
                AND COALESCE(utc_ts, capture_ts) BETWEEN ? AND ?)
         ORDER BY COALESCE(utc_ts, capture_ts) ASC, name COLLATE NOCASE ASC"
    );
    let binds: Vec<Bind> = vec![Box::new(t.start_ts - 3600), Box::new(t.end_ts + 3600)];
    run_asset_query(&conn, &sql, &binds)
}

/// Set where home is (both given), or go back to guessing it (neither).
#[tauri::command]
async fn set_home(lat: Option<f64>, lon: Option<f64>, state: State<'_, AppState>) -> Result<(), String> {
    let conn = state.db.lock().unwrap();
    match (lat, lon) {
        (Some(la), Some(lo)) if la.abs() <= 90.0 && lo.abs() <= 180.0 => {
            conn.execute(
                "INSERT INTO meta(k,v) VALUES('home',?1) ON CONFLICT(k) DO UPDATE SET v=excluded.v",
                [format!("{la:.5},{lo:.5}")],
            )
            .map_err(db_err)?;
        }
        (None, None) => {
            conn.execute("DELETE FROM meta WHERE k='home'", []).map_err(db_err)?;
        }
        _ => return Err("Home needs both a latitude and a longitude.".into()),
    }
    Ok(())
}

fn e2s<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Like `e2s`, but replaces SQLite's opaque lock errors with something a user can
/// act on. Only reachable if a writer held the lock past `db::BUSY_TIMEOUT`, i.e.
/// something is genuinely stuck rather than merely busy.
fn db_err(e: rusqlite::Error) -> String {
    match e.sqlite_error_code() {
        Some(rusqlite::ErrorCode::DatabaseBusy) | Some(rusqlite::ErrorCode::DatabaseLocked) => {
            "Trove is still writing its index. Please try again in a moment.".to_string()
        }
        _ => e.to_string(),
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            let dir = app
                .path()
                .app_data_dir()
                .expect("no app data dir");
            std::fs::create_dir_all(&dir)?;
            let db_path = dir.join("index.sqlite");
            let cache_dir = dir.join("thumbnails");
            std::fs::create_dir_all(&cache_dir)?;

            // Trim the thumbnail cache on launch, off the startup path. This is
            // what reclaims space for anyone upgrading with a cache that grew
            // unbounded before there was a budget, and it's the only sweep that
            // runs when the saved folder is gone (so no index run follows).
            let sweep_dir = cache_dir.clone();
            std::thread::spawn(move || {
                let swept = thumbs::evict(&sweep_dir, thumbs::CACHE_BUDGET_BYTES);
                if swept.files > 0 {
                    eprintln!(
                        "thumbnail cache: evicted {} files ({:.0} MB) at launch, {:.0} MB left",
                        swept.files,
                        swept.bytes as f64 / 1e6,
                        swept.kept_bytes as f64 / 1e6
                    );
                }
            });

            // Application menu with a File ▸ Open Folder… (⌘O) item, plus the
            // standard Edit menu so clipboard shortcuts work in text inputs.
            let open_item = MenuItem::with_id(
                app,
                "open-folder",
                "Open Folder…",
                true,
                Some("CmdOrCtrl+O"),
            )?;
            let settings_item = MenuItem::with_id(
                app,
                "settings",
                "Settings…",
                true,
                Some("CmdOrCtrl+,"),
            )?;
            let hide_item = MenuItem::with_id(
                app,
                "hide-photos",
                "Hide Photos",
                true,
                Some("CmdOrCtrl+Shift+H"),
            )?;
            let view_menu = Submenu::with_items(app, "View", true, &[&hide_item])?;
            let app_menu = Submenu::with_items(
                app,
                "App",
                true,
                &[
                    &PredefinedMenuItem::about(app, None, None)?,
                    &PredefinedMenuItem::separator(app)?,
                    &settings_item,
                    &PredefinedMenuItem::separator(app)?,
                    &PredefinedMenuItem::hide(app, None)?,
                    &PredefinedMenuItem::quit(app, None)?,
                ],
            )?;
            let file_menu = Submenu::with_items(
                app,
                "File",
                true,
                &[
                    &open_item,
                    &PredefinedMenuItem::separator(app)?,
                    &PredefinedMenuItem::close_window(app, None)?,
                ],
            )?;
            let edit_menu = Submenu::with_items(
                app,
                "Edit",
                true,
                &[
                    &PredefinedMenuItem::undo(app, None)?,
                    &PredefinedMenuItem::redo(app, None)?,
                    &PredefinedMenuItem::separator(app)?,
                    &PredefinedMenuItem::cut(app, None)?,
                    &PredefinedMenuItem::copy(app, None)?,
                    &PredefinedMenuItem::paste(app, None)?,
                    &PredefinedMenuItem::select_all(app, None)?,
                ],
            )?;
            let menu = Menu::with_items(app, &[&app_menu, &file_menu, &edit_menu, &view_menu])?;
            app.set_menu(menu)?;

            let conn = db::open(&db_path).expect("failed to open index db");
            let saved_root: Option<PathBuf> = conn
                .query_row("SELECT v FROM meta WHERE k='root'", [], |r| {
                    r.get::<_, String>(0)
                })
                .ok()
                .map(PathBuf::from)
                .filter(|p| p.is_dir());

            // Locate the Vision helper: bundled resource (release) or the dev
            // build output. Absent → scene/OCR enrichment is simply skipped.
            let vision_helper = app
                .path()
                .resource_dir()
                .ok()
                .map(|d| d.join("bin/vision-helper"))
                .filter(|p| p.exists())
                .or_else(|| {
                    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("bin/vision-helper");
                    dev.exists().then_some(dev)
                });

            // Index runs mark the rows they see with their generation, then sweep
            // every row with a different mark. Kept rows still carry the mark of
            // a run from an earlier launch, so start above it: otherwise the
            // first run after a restart reuses that number and never sweeps the
            // files deleted since.
            let last_gen: i64 = conn
                .query_row("SELECT COALESCE(MAX(seen), 0) FROM assets", [], |r| r.get(0))
                .unwrap_or(0);

            app.manage(organize::OrganizeState::default());
            app.manage(AppState {
                db: Mutex::new(conn),
                db_path,
                cache_dir,
                root: Mutex::new(saved_root.clone()),
                generation: Arc::new(AtomicU64::new(last_gen.max(0) as u64)),
                vision_helper,
                clip: Mutex::new(None),
                active: Arc::new(Mutex::new(None)),
            });

            // Re-scan the previously opened folder on launch, if any.
            if let Some(root) = saved_root {
                let state = app.state::<AppState>();
                start_indexing(&state, app.handle(), root);
            }
            Ok(())
        })
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open-folder" => {
                let _ = app.emit("menu-open-folder", ());
            }
            "settings" => {
                let _ = app.emit("menu-settings", ());
            }
            "hide-photos" => {
                let _ = app.emit("menu-hide-photos", ());
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            set_root,
            rescan,
            get_index_status,
            cancel_indexing,
            get_last_analysis,
            get_date_tree,
            list_assets,
            search_assets,
            semantic_status,
            get_thumb,
            get_preview,
            rename_asset,
            library::delete_asset,
            library::list_library,
            library::get_library_summary,
            library::get_pets,
            library::find_duplicates,
            library::list_deleted,
            library::recover_deleted,
            library::purge_deleted,
            reveal_in_finder,
            get_recent_folders,
            remove_recent,
            get_quick_locations,
            get_facets,
            set_favorite,
            get_places,
            list_place_assets,
            get_settings,
            get_data_locations,
            get_data_sizes,
            open_in_finder,
            set_vision_quality,
            set_store_in_folder,
            reset_folder,
            reset_feature,
            reset_app,
            get_people,
            list_person_assets,
            rename_person,
            merge_people,
            get_face_thumb,
            list_slideshow_assets,
            count_slideshow_assets,
            list_slideshow_presets,
            save_slideshow_preset,
            delete_slideshow_preset,
            list_special_dates,
            add_special_date,
            delete_special_date,
            get_trips,
            get_trip,
            list_trip_assets,
            set_home,
            get_travel,
            get_year_reel,
            save_png,
            organize::organize_detect,
            organize::organize_scan,
            organize::organize_plan,
            organize::organize_run,
            organize::organize_cancel,
            organize::organize_undo,
            organize::organize_check_originals,
            organize::organize_trash,
            organize::organize_put_back,
            organize::organize_folders,
            organize::organize_files,
            organize::organize_disk,
            organize::organize_trashed,
            organize::organize_set_dest,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    /// A small library with places, a face and some recognised text, to check
    /// that a planned query reaches SQL as the constraints it was read as.
    fn seeded_library(tag: &str) -> Connection {
        let dir = std::env::temp_dir().join(format!("trove_search_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut conn = db::open(&dir.join("index.sqlite")).unwrap();
        conn.execute_batch(
            "INSERT INTO assets(id,path,name,ext,kind,size,mtime,capture_ts,year,month,day,
                                ocr,place_city,place_country,camera)
             VALUES
               (1,'/m/a.jpg','a.jpg','jpg','image',1,1,1700000000,2023,11,14,
                'ATLASSIAN','Bangalore','India','Apple iPhone 15 Pro'),
               (2,'/m/b.jpg','b.jpg','jpg','image',1,1,1700000100,2023,11,14,
                NULL,'Bangalore','India',NULL),
               (3,'/m/c.jpg','c.jpg','jpg','image',1,1,1700000200,2023,11,14,
                'ATLASSIAN','Mumbai','India',NULL),
               (4,'/m/d.mov','d.mov','mov','video',1,1,1700000300,2023,11,14,
                NULL,'Bangalore','India',NULL);
             INSERT INTO people(cluster_id,name) VALUES (1,'Asha Rao');
             INSERT INTO faces(id,asset_id,x,y,w,h,cluster_id) VALUES (1,2,0.1,0.1,0.2,0.2,1);",
        )
        .unwrap();
        fts::rebuild(&mut conn).unwrap();
        conn
    }

    fn names(hits: &[SearchHit]) -> Vec<&str> {
        hits.iter().map(|h| h.asset.name.as_str()).collect()
    }

    /// The query this feature exists for, as far as it goes without the model:
    /// "in Bangalore" must filter, and "the Atlassian logo" must rank.
    #[test]
    fn dir_size_sums_nested_files() {
        let dir = std::env::temp_dir().join(format!("trove-size-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("one"), vec![0u8; 10]).unwrap();
        std::fs::write(dir.join("a/b/two"), vec![0u8; 32]).unwrap();
        assert_eq!(dir_size(&dir), 42);
        assert_eq!(dir_size(&dir.join("missing")), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_place_in_the_sentence_filters_the_search() {
        let conn = seeded_library("place");
        let vocab = query::Vocab::load(&conn);
        let plan = query::plan(
            "show me all the photos that I have in front of the Atlassian logo in Bangalore",
            &vocab,
            Local::now(),
        );
        assert_eq!(plan.phrase, "in front of the Atlassian logo");

        let hits = fts_hits(&conn, &plan.phrase, &None, Some(&plan), 50).unwrap();
        // c.jpg says Atlassian too, but it is in Mumbai; d.mov is in Bangalore
        // but it is a video, and the sentence asked for photos.
        assert_eq!(names(&hits), ["a.jpg"]);
    }

    /// A query that is nothing but constraints is a browse, and every photo in
    /// scope is an answer.
    #[test]
    fn a_constraints_only_query_lists_everything_in_scope() {
        let conn = seeded_library("listing");
        let vocab = query::Vocab::load(&conn);
        let plan = query::plan("videos in Bangalore", &vocab, Local::now());
        assert!(plan.phrase.is_empty());
        assert_eq!(names(&listing(&conn, &None, Some(&plan), 50).unwrap()), ["d.mov"]);

        let plan = query::plan("photos with Asha in Bangalore", &vocab, Local::now());
        assert_eq!(names(&listing(&conn, &None, Some(&plan), 50).unwrap()), ["b.jpg"]);
    }

    /// Semantic ranking has to happen inside the constraints, so the set it
    /// ranks over is the set the constraints left.
    #[test]
    fn the_candidate_set_is_the_constrained_set() {
        let conn = seeded_library("candidates");
        let vocab = query::Vocab::load(&conn);
        let plan = query::plan("a logo in Bangalore", &vocab, Local::now());
        let mut ids: Vec<i64> = candidate_ids(&conn, &None, Some(&plan))
            .expect("constraints present")
            .into_iter()
            .collect();
        ids.sort();
        assert_eq!(ids, [1, 2, 4]);

        // No constraints at all: no set to build, so the whole library ranks.
        let plain = query::plan("a logo", &vocab, Local::now());
        assert!(candidate_ids(&conn, &None, Some(&plain)).is_none());
    }

    /// The filter the UI already had still applies on top of the sentence.
    #[test]
    fn the_active_filter_still_narrows_a_planned_query() {
        let conn = seeded_library("filter");
        let vocab = query::Vocab::load(&conn);
        let plan = query::plan("photos in Bangalore", &vocab, Local::now());
        let filter = Some(Filter {
            start: None,
            end: None,
            kinds: None,
            favorite: Some(true),
            cameras: None,
            formats: None,
            orientation: None,
            scenes: None,
            collection: None,
        });
        assert!(listing(&conn, &filter, Some(&plan), 50).unwrap().is_empty());
    }

    #[test]
    fn slideshow_conditions_stack() {
        let q = SlideshowQuery {
            kinds: vec!["image".into(), "video".into()],
            favorite_only: true,
            month_days: vec![(5, 24), (12, 25)],
            person_cluster_ids: vec![3, 7],
            order: "shuffle".into(),
            limit: None,
        };
        let (conds, binds) = slideshow_conditions(&q);
        // kinds + favorite + month_days group + people subquery.
        assert_eq!(conds.len(), 4);
        assert!(conds.iter().any(|c| c.contains("kind IN")));
        assert!(conds.iter().any(|c| c.contains("favorite = 1")));
        assert!(conds.iter().any(|c| c.contains("month = ? AND day = ?")));
        assert!(conds.iter().any(|c| c.contains("cluster_id IN")));
        // 2 kinds + (2 month_days * 2) + 2 people = 8 binds (favorite has none).
        assert_eq!(binds.len(), 8);
    }

    #[test]
    fn slideshow_conditions_empty() {
        let q = SlideshowQuery {
            kinds: vec![],
            favorite_only: false,
            month_days: vec![],
            person_cluster_ids: vec![],
            order: String::new(),
            limit: None,
        };
        let (conds, binds) = slideshow_conditions(&q);
        assert!(conds.is_empty());
        assert!(binds.is_empty());
    }

    #[test]
    fn collapses_home_only_on_a_path_boundary() {
        let home = "/Users/vik";
        assert_eq!(
            collapse_home("/Users/vik/Library/Application Support/x", home),
            "~/Library/Application Support/x"
        );
        assert_eq!(collapse_home(home, home), "~");
        // A different user whose name merely starts with ours keeps its path.
        assert_eq!(collapse_home("/Users/vikram/Photos", home), "/Users/vikram/Photos");
        assert_eq!(collapse_home("/Volumes/SSD/.trove", home), "/Volumes/SSD/.trove");
        // A trailing slash on $HOME must not produce "~//Photos".
        assert_eq!(collapse_home("/Users/vik/Photos", "/Users/vik/"), "~/Photos");
        // No $HOME to speak of: leave it alone.
        assert_eq!(collapse_home("/Users/vik/Photos", ""), "/Users/vik/Photos");
    }

    #[test]
    fn place_label_variants() {
        assert_eq!(
            place_label(Some("Paris".into()), Some("France".into())).as_deref(),
            Some("Paris, France")
        );
        assert_eq!(place_label(None, Some("France".into())).as_deref(), Some("France"));
        assert_eq!(place_label(Some("Paris".into()), None).as_deref(), Some("Paris"));
        assert_eq!(place_label(None, None), None);
    }

    fn mtime_of(p: &std::path::Path) -> i64 {
        std::fs::metadata(p)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    /// End-to-end backend check: walk a real folder (TROVE_TEST_DIR), index it the
    /// same way the app does, and assert dates, aggregation and thumbnails.
    #[test]
    fn indexes_test_folder() {
        let dir = match std::env::var("TROVE_TEST_DIR") {
            Ok(d) if std::path::Path::new(&d).is_dir() => d,
            _ => {
                eprintln!("TROVE_TEST_DIR not set — skipping integration test");
                return;
            }
        };
        let root = PathBuf::from(&dir);

        let db_file = std::env::temp_dir().join("av-test-index.sqlite");
        let _ = std::fs::remove_file(&db_file);
        let conn = db::open(&db_file).expect("open db");

        // --- Walk + index (mirrors indexer::run's core) ---
        let mut count = 0;
        for entry in jwalk::WalkDir::new(&root).skip_hidden(true) {
            let entry = entry.unwrap();
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_lowercase());
            let kind = metadata::classify(ext.as_deref().unwrap_or(""));
            if !metadata::is_media(kind) {
                continue;
            }
            let mtime = mtime_of(&path);
            let ts = match kind {
                "image" => metadata::extract_exif(&path).datetime.unwrap_or(mtime),
                "video" => metadata::mp4_creation(&path).unwrap_or(mtime),
                _ => mtime,
            };
            let (year, month, day) = metadata::ymd(ts, mtime);
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            conn.execute(
                "INSERT INTO assets
                    (path,name,ext,kind,size,mtime,capture_ts,year,month,day,seen)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,1)",
                rusqlite::params![
                    path.to_string_lossy(),
                    name,
                    ext,
                    kind,
                    entry.metadata().unwrap().len() as i64,
                    mtime,
                    ts,
                    year,
                    month,
                    day,
                ],
            )
            .unwrap();
            count += 1;
        }
        assert_eq!(count, 9, "expected 9 media files");

        // --- Aggregation via the real query used by the command ---
        let tree = query_date_tree(&conn, None, None).unwrap();
        assert_eq!(tree.total, 9, "tree total");

        let years: Vec<i32> = tree.years.iter().map(|y| y.year).collect();
        assert!(years.contains(&2024), "2024 present, got {years:?}");
        assert!(years.contains(&2023), "2023 present, got {years:?}");

        // Helper to fetch a kind count on a specific local date.
        let kind_count = |y: i32, m: u32, d: u32, k: &str| -> i64 {
            tree.years
                .iter()
                .find(|yn| yn.year == y)
                .and_then(|yn| yn.months.iter().find(|mn| mn.month == m))
                .and_then(|mn| mn.days.iter().find(|dn| dn.day == d))
                .and_then(|dn| dn.kinds.iter().find(|kc| kc.kind == k))
                .map(|kc| kc.count)
                .unwrap_or(0)
        };

        // These dates come from file mtimes (exact local time) so are stable.
        assert_eq!(kind_count(2024, 6, 15, "image"), 2, "two photos on 2024-06-15");
        assert_eq!(kind_count(2024, 6, 14, "image"), 1, "one photo on 2024-06-14");
        assert_eq!(kind_count(2023, 12, 25, "image"), 2, "two photos on 2023-12-25");
        assert_eq!(kind_count(2024, 6, 16, "audio"), 1, "audio on 2024-06-16");
        assert_eq!(kind_count(2024, 5, 20, "pdf"), 1, "pdf on 2024-05-20");

        // The two videos carry embedded creation_time in 2024 and 2023.
        let video_years: Vec<i32> = tree
            .years
            .iter()
            .filter(|yn| {
                yn.months.iter().any(|mn| {
                    mn.days
                        .iter()
                        .any(|dn| dn.kinds.iter().any(|kc| kc.kind == "video"))
                })
            })
            .map(|yn| yn.year)
            .collect();
        assert!(video_years.contains(&2024), "video in 2024 (mvhd parsed)");
        assert!(video_years.contains(&2023), "video in 2023 (mvhd parsed)");

        // --- Thumbnails for the visual kinds ---
        let cache = std::env::temp_dir().join("av-test-thumbs");
        let _ = std::fs::remove_dir_all(&cache);
        let mut thumbed = 0;
        for entry in jwalk::WalkDir::new(&root).skip_hidden(true) {
            let entry = entry.unwrap();
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_lowercase())
                .unwrap_or_default();
            let kind = metadata::classify(&ext);
            if !matches!(kind, "image" | "video" | "pdf") {
                continue;
            }
            let mtime = mtime_of(&path);
            let thumb = thumbs::ensure(&cache, &path.to_string_lossy(), kind, mtime, 256);
            let thumb = thumb.unwrap_or_else(|| panic!("no thumbnail for {kind} {path:?}"));
            let len = std::fs::metadata(&thumb).unwrap().len();
            assert!(len > 0, "empty thumbnail for {path:?}");
            thumbed += 1;
        }
        assert_eq!(thumbed, 8, "8 image/video/pdf thumbnails");
        eprintln!("integration test OK: indexed {count}, thumbnailed {thumbed}");
    }
}
