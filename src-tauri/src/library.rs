//! The Photos-style library: smart collections (Screenshots, Pets, Recently
//! Saved), the flat grid listing, duplicate detection, and Recently Deleted.
//!
//! Collections are expressed as one more SQL condition on the shared `Filter`,
//! so the grid, search, places and people all scope to them the same way.

use crate::{
    db, db_err, e2s, embed, filter_conditions, run_asset_query, sync_sidecar,
    where_clause, AppState, Asset, Bind, Filter, ASSET_COLS,
};
use serde::Serialize;
use std::collections::HashMap;
use std::hash::Hasher;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use tauri::State;

/// How long "Recently Saved" looks back.
const RECENT_DAYS: i64 = 30;
/// How long a deleted file waits in the folder's bin before going to the Trash.
pub const DELETED_KEEP_DAYS: i64 = 30;
/// The hidden bin inside the open folder. Hidden, so the indexer skips it.
const BIN_DIR: &str = ".trove-deleted";

/// Vision labels that mean a pet, grouped the way the sidebar shows them.
/// Deliberately not the generic "animal" — that also fires on statues, zoo
/// shots and dinosaur skeletons.
const CAT_LABELS: &[&str] = &["cat", "kitten", "feline", "tabby", "siamese_cat", "persian_cat"];
const DOG_LABELS: &[&str] = &[
    "dog", "puppy", "canine", "retriever", "poodle", "bulldog", "terrier", "beagle",
    "labrador", "husky", "corgi", "dachshund", "pug", "chihuahua", "shepherd_dog", "spaniel",
];
const OTHER_PET_LABELS: &[&str] = &[
    "rabbit", "hamster", "guinea_pig", "parrot", "budgerigar", "cockatoo", "goldfish",
    "turtle", "tortoise", "ferret", "gerbil", "horse", "pony",
];

fn quoted(labels: &[&str]) -> String {
    labels.iter().map(|l| format!("'{l}'")).collect::<Vec<_>>().join(",")
}

fn labels_cond(labels: &[&str]) -> String {
    format!(
        "id IN (SELECT asset_id FROM asset_labels WHERE label IN ({}))",
        quoted(labels)
    )
}

/// What makes a screenshot: the names macOS, iOS, the Simulator and CleanShot
/// give them; iPhone screenshots exported as `IMG_1234.PNG` (PNG with no
/// camera); and anything Vision itself classified as one.
const SCREENSHOT_COND: &str = "(kind = 'image' AND (\
     name LIKE 'Screenshot%' OR name LIKE 'Screen Shot%' \
     OR name LIKE 'Simulator Screen Shot%' OR name LIKE 'CleanShot%' \
     OR (ext = 'png' AND camera IS NULL AND name LIKE 'IMG\\_%' ESCAPE '\\') \
     OR id IN (SELECT asset_id FROM asset_labels WHERE label = 'screenshot')))";

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Add the condition for a named collection. Unknown names add nothing.
pub fn collection_condition(c: &str, conds: &mut Vec<String>, binds: &mut Vec<Bind>) {
    match c {
        "screenshots" => conds.push(SCREENSHOT_COND.into()),
        "recent" => {
            conds.push("COALESCE(saved_ts, mtime) >= ?".into());
            binds.push(Box::new(now() - RECENT_DAYS * 86_400));
        }
        "pets" => {
            let all: Vec<&str> = CAT_LABELS
                .iter()
                .chain(DOG_LABELS)
                .chain(OTHER_PET_LABELS)
                .copied()
                .collect();
            conds.push(labels_cond(&all));
        }
        "pets:cats" => conds.push(labels_cond(CAT_LABELS)),
        "pets:dogs" => conds.push(labels_cond(DOG_LABELS)),
        "pets:other" => conds.push(labels_cond(OTHER_PET_LABELS)),
        _ => {}
    }
}

/// Every asset in scope, for the grid. Recently Saved sorts by when files
/// arrived; everything else by capture date.
#[tauri::command]
pub async fn list_library(
    filter: Option<Filter>,
    newest_first: Option<bool>,
    state: State<'_, AppState>,
) -> Result<Vec<Asset>, String> {
    let by_saved = filter
        .as_ref()
        .and_then(|f| f.collection.as_deref())
        == Some("recent");
    let (conds, binds) = filter_conditions(&filter);
    let dir = if newest_first.unwrap_or(true) { "DESC" } else { "ASC" };
    let key = if by_saved { "COALESCE(saved_ts, mtime)" } else { "capture_ts" };
    let sql = format!(
        "SELECT {ASSET_COLS} FROM assets{} ORDER BY {key} {dir}, name COLLATE NOCASE {dir}",
        where_clause(&conds)
    );
    let conn = state.db.lock().unwrap();
    run_asset_query(&conn, &sql, &binds)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySummary {
    total: i64,
    photos: i64,
    videos: i64,
    audio: i64,
    pdfs: i64,
    favorites: i64,
    recent: i64,
    screenshots: i64,
    pets: i64,
    located: i64,
    deleted: i64,
}

fn count(conn: &rusqlite::Connection, cond: &str, binds: &[Bind]) -> i64 {
    let sql = format!("SELECT COUNT(*) FROM assets WHERE {cond}");
    let params: Vec<&dyn rusqlite::types::ToSql> = binds.iter().map(|b| b.as_ref()).collect();
    conn.query_row(&sql, params.as_slice(), |r| r.get(0)).unwrap_or(0)
}

fn collection_count(conn: &rusqlite::Connection, name: &str) -> i64 {
    let mut conds = Vec::new();
    let mut binds = Vec::new();
    collection_condition(name, &mut conds, &mut binds);
    count(conn, &conds.join(" AND "), &binds)
}

/// Counts for the sidebar: which items to show, and the numbers under titles.
#[tauri::command]
pub async fn get_library_summary(state: State<'_, AppState>) -> Result<LibrarySummary, String> {
    let root = state.root.lock().unwrap().clone();
    let conn = state.db.lock().unwrap();
    let kind = |k: &str| count(&conn, "kind = ?", &[Box::new(k.to_string()) as Bind]);
    let deleted: i64 = match &root {
        Some(r) => conn
            .query_row(
                "SELECT COUNT(*) FROM deleted_assets WHERE root = ?1",
                [r.to_string_lossy()],
                |r| r.get(0),
            )
            .unwrap_or(0),
        None => 0,
    };
    Ok(LibrarySummary {
        total: count(&conn, "1", &[]),
        photos: kind("image"),
        videos: kind("video"),
        audio: kind("audio"),
        pdfs: kind("pdf"),
        favorites: count(&conn, "favorite = 1", &[]),
        recent: collection_count(&conn, "recent"),
        screenshots: collection_count(&conn, "screenshots"),
        pets: collection_count(&conn, "pets"),
        located: count(&conn, "place_country IS NOT NULL", &[]),
        deleted,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PetGroup {
    /// The collection to browse it: `pets:cats`, `pets:dogs`, `pets:other`.
    key: String,
    label: String,
    count: i64,
    /// A representative photo for the card.
    path: String,
}

/// Pets, by kind, within the filter. Vision has no notion of *which* cat, so
/// unlike people these group by species, not by individual.
#[tauri::command]
pub async fn get_pets(
    filter: Option<Filter>,
    state: State<'_, AppState>,
) -> Result<Vec<PetGroup>, String> {
    let conn = state.db.lock().unwrap();
    let mut out = Vec::new();
    for (key, label) in [("pets:cats", "Cats"), ("pets:dogs", "Dogs"), ("pets:other", "Other Pets")] {
        let mut f = filter_clone(&filter);
        f.collection = Some(key.to_string());
        let (conds, binds) = filter_conditions(&Some(f));
        let params: Vec<&dyn rusqlite::types::ToSql> =
            binds.iter().map(|b| b.as_ref()).collect();
        let sql = format!(
            "SELECT COUNT(*), (SELECT path FROM assets{w} ORDER BY favorite DESC, capture_ts DESC LIMIT 1) FROM assets{w}",
            w = where_clause(&conds)
        );
        // The subquery and the outer query bind the same parameters twice.
        let doubled: Vec<&dyn rusqlite::types::ToSql> =
            params.iter().chain(params.iter()).copied().collect();
        let (n, path): (i64, Option<String>) = conn
            .query_row(&sql, doubled.as_slice(), |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(e2s)?;
        if n > 0 {
            if let Some(path) = path {
                out.push(PetGroup { key: key.into(), label: label.into(), count: n, path });
            }
        }
    }
    Ok(out)
}

fn filter_clone(f: &Option<Filter>) -> Filter {
    // Filter only derives Deserialize; round-trip the fields we need by hand.
    match f {
        Some(f) => Filter {
            start: f.start.clone(),
            end: f.end.clone(),
            kinds: f.kinds.clone(),
            favorite: f.favorite,
            cameras: f.cameras.clone(),
            formats: f.formats.clone(),
            orientation: f.orientation.clone(),
            scenes: f.scenes.clone(),
            collection: f.collection.clone(),
        },
        None => Filter::default(),
    }
}

// ---------- Duplicates ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    /// `exact` — byte-identical files; `similar` — near-identical photos taken
    /// the same day (burst shots, edits, re-saves), judged by image embeddings.
    kind: String,
    /// Best first: favorites, then the largest file, then the oldest name. The
    /// first one is the one "Keep Best" keeps.
    assets: Vec<Asset>,
}

/// A cheap fingerprint: size plus three 64 KB samples. Only ever compared among
/// files of the same size, and every match is confirmed byte-for-byte before
/// anything is reported, so a collision costs a read, never a wrong answer.
fn fingerprint(path: &Path, size: u64) -> Option<String> {
    const CHUNK: u64 = 64 * 1024;
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write_u64(size);
    let mut buf = vec![0u8; CHUNK as usize];
    for off in [0, size.saturating_sub(CHUNK) / 2, size.saturating_sub(CHUNK)] {
        f.seek(SeekFrom::Start(off)).ok()?;
        let n = f.read(&mut buf).ok()?;
        h.write(&buf[..n]);
    }
    Some(format!("{:016x}", h.finish()))
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else {
        return false;
    };
    let mut ba = vec![0u8; 1 << 20];
    let mut bb = vec![0u8; 1 << 20];
    loop {
        let na = match fa.read(&mut ba) {
            Ok(n) => n,
            Err(_) => return false,
        };
        let mut filled = 0;
        while filled < na {
            match fb.read(&mut bb[filled..na]) {
                Ok(0) | Err(_) => return false,
                Ok(n) => filled += n,
            }
        }
        if na == 0 {
            // Both at EOF only if b is too.
            return matches!(fb.read(&mut bb[..1]), Ok(0));
        }
        if ba[..na] != bb[..na] {
            return false;
        }
    }
}

fn rank(a: &Asset, b: &Asset) -> std::cmp::Ordering {
    b.favorite
        .cmp(&a.favorite)
        .then(b.size.cmp(&a.size))
        .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
}

/// Cosine at or above which two same-day photos count as near-identical.
const SIMILAR_COSINE: f32 = 0.95;

#[tauri::command]
pub async fn find_duplicates(state: State<'_, AppState>) -> Result<Vec<DuplicateGroup>, String> {
    // 1. Same-size candidates, and the hashes already known.
    let candidates: Vec<(i64, String, i64, Option<String>)> = {
        let conn = state.db.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT id, path, size, content_hash FROM assets
                 WHERE size > 0 AND size IN
                   (SELECT size FROM assets WHERE size > 0 GROUP BY size HAVING COUNT(*) > 1)",
            )
            .map_err(e2s)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map_err(e2s)?;
        rows.filter_map(Result::ok).collect()
    };

    // 2. Fingerprint the ones without a hash — off the db lock.
    let work = candidates.clone();
    let hashed: Vec<(i64, String, i64, Option<String>, bool)> =
        tauri::async_runtime::spawn_blocking(move || {
            work.into_iter()
                .map(|(id, path, size, h)| match h {
                    Some(h) => (id, path, size, Some(h), false),
                    None => {
                        let fp = fingerprint(Path::new(&path), size as u64);
                        (id, path, size, fp, true)
                    }
                })
                .collect()
        })
        .await
        .map_err(e2s)?;
    {
        let mut conn = state.db.lock().unwrap();
        let tx = db::write_tx(&mut conn).map_err(db_err)?;
        for (id, _, _, h, fresh) in &hashed {
            if *fresh {
                if let Some(h) = h {
                    let _ = tx.execute(
                        "UPDATE assets SET content_hash = ?1 WHERE id = ?2",
                        rusqlite::params![h, id],
                    );
                }
            }
        }
        tx.commit().map_err(db_err)?;
    }

    // 3. Group by (size, fingerprint), then confirm byte-for-byte.
    let mut buckets: HashMap<(i64, String), Vec<(i64, String)>> = HashMap::new();
    for (id, path, size, h, _) in hashed {
        if let Some(h) = h {
            buckets.entry((size, h)).or_default().push((id, path));
        }
    }
    let exact_ids: Vec<Vec<i64>> = tauri::async_runtime::spawn_blocking(move || {
        let mut groups = Vec::new();
        for (_, members) in buckets {
            if members.len() < 2 {
                continue;
            }
            // Split the bucket into classes of truly identical files.
            let mut classes: Vec<Vec<(i64, String)>> = Vec::new();
            for m in members {
                match classes
                    .iter_mut()
                    .find(|c| same_bytes(Path::new(&c[0].1), Path::new(&m.1)))
                {
                    Some(c) => c.push(m),
                    None => classes.push(vec![m]),
                }
            }
            for c in classes.into_iter().filter(|c| c.len() > 1) {
                groups.push(c.into_iter().map(|(id, _)| id).collect());
            }
        }
        groups
    })
    .await
    .map_err(e2s)?;

    // 4. Near-identical photos: same day, embeddings close enough.
    let conn = state.db.lock().unwrap();
    let mut in_exact = std::collections::HashSet::new();
    for g in &exact_ids {
        for id in g.iter().skip(1) {
            in_exact.insert(*id);
        }
    }
    let similar_ids = similar_groups(&conn, &in_exact).unwrap_or_default();

    let fetch = |ids: &[i64]| -> Result<Vec<Asset>, String> {
        let ph = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let binds: Vec<Bind> = ids.iter().map(|i| Box::new(*i) as Bind).collect();
        let mut v = run_asset_query(
            &conn,
            &format!("SELECT {ASSET_COLS} FROM assets WHERE id IN ({ph})"),
            &binds,
        )?;
        v.sort_by(rank);
        Ok(v)
    };
    let mut out = Vec::new();
    for ids in exact_ids {
        let assets = fetch(&ids)?;
        if assets.len() > 1 {
            out.push(DuplicateGroup { kind: "exact".into(), assets });
        }
    }
    for ids in similar_ids {
        let assets = fetch(&ids)?;
        if assets.len() > 1 {
            out.push(DuplicateGroup { kind: "similar".into(), assets });
        }
    }
    out.sort_by(|a, b| {
        let ta = a.assets.iter().map(|x| x.capture_ts).max().unwrap_or(0);
        let tb = b.assets.iter().map(|x| x.capture_ts).max().unwrap_or(0);
        tb.cmp(&ta)
    });
    Ok(out)
}

/// Union same-day photos whose embeddings are within `SIMILAR_COSINE`.
/// Comparing only within a day keeps this linear-ish: bursts and re-saves of
/// one moment land on one day, and a library's days are small.
fn similar_groups(
    conn: &rusqlite::Connection,
    skip: &std::collections::HashSet<i64>,
) -> rusqlite::Result<Vec<Vec<i64>>> {
    let mut stmt = conn.prepare(
        "SELECT a.id, a.year, a.month, a.day, e.vec FROM assets a
         JOIN asset_embeddings e ON e.asset_id = a.id
         WHERE a.kind = 'image' ORDER BY a.year, a.month, a.day",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            (r.get::<_, i32>(1)?, r.get::<_, u32>(2)?, r.get::<_, u32>(3)?),
            r.get::<_, Vec<u8>>(4)?,
        ))
    })?;
    let mut by_day: HashMap<(i32, u32, u32), Vec<(i64, Vec<f32>)>> = HashMap::new();
    for row in rows.flatten() {
        let (id, day, blob) = row;
        if skip.contains(&id) {
            continue;
        }
        if let Some(v) = embed::from_bytes(&blob) {
            by_day.entry(day).or_default().push((id, v));
        }
    }
    let mut out = Vec::new();
    for (_, items) in by_day {
        let n = items.len();
        // A day with hundreds of photos is a trip, not a burst; cap the
        // quadratic pass so one huge day can't stall the window.
        if n < 2 || n > 600 {
            continue;
        }
        let mut parent: Vec<usize> = (0..n).collect();
        fn find(p: &mut [usize], i: usize) -> usize {
            let mut r = i;
            while p[r] != r {
                r = p[r];
            }
            let mut c = i;
            while p[c] != r {
                let next = p[c];
                p[c] = r;
                c = next;
            }
            r
        }
        for i in 0..n {
            for j in (i + 1)..n {
                let dot: f32 = items[i].1.iter().zip(&items[j].1).map(|(a, b)| a * b).sum();
                if dot >= SIMILAR_COSINE {
                    let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                    if ri != rj {
                        parent[ri] = rj;
                    }
                }
            }
        }
        let mut groups: HashMap<usize, Vec<i64>> = HashMap::new();
        for i in 0..n {
            let r = find(&mut parent, i);
            groups.entry(r).or_default().push(items[i].0);
        }
        out.extend(groups.into_values().filter(|g| g.len() > 1));
    }
    Ok(out)
}

// ---------- Recently Deleted ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletedItem {
    id: i64,
    orig_path: String,
    bin_path: String,
    name: String,
    kind: String,
    size: i64,
    capture_ts: i64,
    deleted_at: i64,
    days_left: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteOutcome {
    /// The Recently Deleted entry, or None when the file went straight to the
    /// macOS Trash (the bin couldn't take it, e.g. a read-only volume).
    deleted_id: Option<i64>,
}

fn bin_dir(root: &Path) -> PathBuf {
    root.join(BIN_DIR)
}

/// Drop an asset's index row (and its search entry) after its file moved.
fn forget_asset(conn: &rusqlite::Connection, path: &str) {
    let doomed: Option<i64> = conn
        .query_row("SELECT id FROM assets WHERE path=?1", [path], |r| r.get(0))
        .ok();
    let _ = conn.execute("DELETE FROM assets WHERE path=?1", [path]);
    if let Some(id) = doomed {
        let _ = crate::fts::remove_asset(conn, id);
    }
}

/// Drop the durable, path-keyed state of a file that is gone for good.
fn forget_durable(conn: &rusqlite::Connection, path: &str) {
    let _ = conn.execute("DELETE FROM favorites WHERE path=?1", [path]);
    let _ = conn.execute("DELETE FROM named_faces WHERE path=?1", [path]);
}

/// Move an asset into Recently Deleted. Favorites and face names are kept, so
/// recovering the file brings them back.
#[tauri::command]
pub fn delete_asset(path: String, state: State<AppState>) -> Result<DeleteOutcome, String> {
    let root = state.root.lock().unwrap().clone();
    let src = PathBuf::from(&path);
    let row: Option<(String, String, i64, i64)> = {
        let conn = state.db.lock().unwrap();
        conn.query_row(
            "SELECT name, kind, size, capture_ts FROM assets WHERE path=?1",
            [&path],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .ok()
    };

    let into_bin = match (&root, &row) {
        (Some(root), Some((name, kind, size, ts))) if src.starts_with(root) => {
            let dir = bin_dir(root);
            std::fs::create_dir_all(&dir).ok().and_then(|_| {
                let conn = state.db.lock().unwrap();
                conn.execute(
                    "INSERT INTO deleted_assets
                       (orig_path, bin_path, name, kind, size, capture_ts, deleted_at, root)
                     VALUES (?1, '', ?2, ?3, ?4, ?5, ?6, ?7)",
                    rusqlite::params![path, name, kind, size, ts, now(), root.to_string_lossy()],
                )
                .ok()?;
                let id = conn.last_insert_rowid();
                let dest = dir.join(format!("{id}-{name}"));
                // Same folder tree, so normally the same volume: an instant
                // rename. Anything else (a mount inside the folder) falls back.
                match std::fs::rename(&src, &dest) {
                    Ok(()) => {
                        let _ = conn.execute(
                            "UPDATE deleted_assets SET bin_path=?1 WHERE id=?2",
                            rusqlite::params![dest.to_string_lossy(), id],
                        );
                        Some(id)
                    }
                    Err(_) => {
                        let _ = conn.execute("DELETE FROM deleted_assets WHERE id=?1", [id]);
                        None
                    }
                }
            })
        }
        _ => None,
    };

    if into_bin.is_none() {
        trash::delete(&path).map_err(|e| e.to_string())?;
    }
    {
        let conn = state.db.lock().unwrap();
        forget_asset(&conn, &path);
        if into_bin.is_none() {
            forget_durable(&conn, &path);
        }
    }
    sync_sidecar(state.inner(), true);
    Ok(DeleteOutcome { deleted_id: into_bin })
}

fn days_left(deleted_at: i64) -> i64 {
    let left = DELETED_KEEP_DAYS * 86_400 - (now() - deleted_at);
    (left + 86_399).div_euclid(86_400).max(0)
}

/// Send bin entries past their 30 days to the macOS Trash.
fn expire(conn: &rusqlite::Connection, root: &str) {
    let cutoff = now() - DELETED_KEEP_DAYS * 86_400;
    let Ok(mut stmt) = conn.prepare(
        "SELECT id, bin_path, orig_path FROM deleted_assets WHERE root=?1 AND deleted_at < ?2",
    ) else {
        return;
    };
    let rows: Vec<(i64, String, String)> = stmt
        .query_map(rusqlite::params![root, cutoff], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map(|it| it.flatten().collect())
        .unwrap_or_default();
    for (id, bin, orig) in rows {
        if !Path::new(&bin).exists() || trash::delete(&bin).is_ok() {
            let _ = conn.execute("DELETE FROM deleted_assets WHERE id=?1", [id]);
            forget_durable(conn, &orig);
        }
    }
}

#[tauri::command]
pub async fn list_deleted(state: State<'_, AppState>) -> Result<Vec<DeletedItem>, String> {
    let Some(root) = state.root.lock().unwrap().clone() else {
        return Ok(vec![]);
    };
    let root = root.to_string_lossy().to_string();
    let conn = state.db.lock().unwrap();
    expire(&conn, &root);
    let mut stmt = conn
        .prepare(
            "SELECT id, orig_path, bin_path, name, kind, size, capture_ts, deleted_at
             FROM deleted_assets WHERE root=?1 ORDER BY deleted_at DESC",
        )
        .map_err(e2s)?;
    let rows = stmt
        .query_map([&root], |r| {
            let deleted_at: i64 = r.get(7)?;
            Ok(DeletedItem {
                id: r.get(0)?,
                orig_path: r.get(1)?,
                bin_path: r.get(2)?,
                name: r.get(3)?,
                kind: r.get(4)?,
                size: r.get(5)?,
                capture_ts: r.get(6)?,
                deleted_at,
                days_left: days_left(deleted_at),
            })
        })
        .map_err(e2s)?;
    let mut out = Vec::new();
    for r in rows.flatten() {
        // Someone emptied the bin by hand: nothing left to show or recover.
        if Path::new(&r.bin_path).exists() {
            out.push(r);
        } else {
            let _ = conn.execute("DELETE FROM deleted_assets WHERE id=?1", [r.id]);
        }
    }
    Ok(out)
}

/// A free path next to `want`: `name (2).ext`, `name (3).ext`, …
fn free_path(want: &Path) -> PathBuf {
    if !want.exists() {
        return want.to_path_buf();
    }
    let stem = want.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = want.extension().and_then(|s| s.to_str());
    let parent = want.parent().unwrap_or(Path::new("/"));
    for n in 2.. {
        let name = match ext {
            Some(e) => format!("{stem} ({n}).{e}"),
            None => format!("{stem} ({n})"),
        };
        let p = parent.join(name);
        if !p.exists() {
            return p;
        }
    }
    unreachable!()
}

/// Put deleted files back where they were, then rescan so they're indexed
/// again (with their favorites and face names, which were kept).
#[tauri::command]
pub fn recover_deleted(
    ids: Vec<i64>,
    state: State<AppState>,
    app: tauri::AppHandle,
) -> Result<usize, String> {
    let mut recovered = 0;
    {
        let conn = state.db.lock().unwrap();
        for id in &ids {
            let Ok((orig, bin)) = conn.query_row(
                "SELECT orig_path, bin_path FROM deleted_assets WHERE id=?1",
                [id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            ) else {
                continue;
            };
            let dest = free_path(Path::new(&orig));
            if let Some(parent) = dest.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::rename(&bin, &dest).map_err(|e| format!("Couldn’t recover: {e}"))?;
            let _ = conn.execute("DELETE FROM deleted_assets WHERE id=?1", [id]);
            recovered += 1;
        }
    }
    if recovered > 0 {
        let root = state.root.lock().unwrap().clone();
        if let Some(r) = root {
            crate::start_indexing(&state, &app, r);
        }
    }
    Ok(recovered)
}

/// "Delete Now": move bin entries on to the macOS Trash (still recoverable in
/// Finder), and forget their favorites and face names.
#[tauri::command]
pub fn purge_deleted(ids: Vec<i64>, state: State<AppState>) -> Result<usize, String> {
    let conn = state.db.lock().unwrap();
    let mut n = 0;
    for id in ids {
        let Ok((orig, bin)) = conn.query_row(
            "SELECT orig_path, bin_path FROM deleted_assets WHERE id=?1",
            [id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        ) else {
            continue;
        };
        if Path::new(&bin).exists() {
            trash::delete(&bin).map_err(|e| e.to_string())?;
        }
        let _ = conn.execute("DELETE FROM deleted_assets WHERE id=?1", [id]);
        forget_durable(&conn, &orig);
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_matches_identical_and_differs_on_content() {
        let dir = std::env::temp_dir().join(format!("trove-fp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, c) = (dir.join("a"), dir.join("b"), dir.join("c"));
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&a, &data).unwrap();
        std::fs::write(&b, &data).unwrap();
        let mut other = data.clone();
        other[150_000] ^= 1; // one flipped bit, inside the middle sample
        std::fs::write(&c, &other).unwrap();
        let n = data.len() as u64;
        assert_eq!(fingerprint(&a, n), fingerprint(&b, n));
        assert!(same_bytes(&a, &b));
        assert!(!same_bytes(&a, &c));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn screenshot_condition_parses() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE assets(id INTEGER PRIMARY KEY, name TEXT, ext TEXT, kind TEXT, camera TEXT);
             CREATE TABLE asset_labels(asset_id INTEGER, label TEXT);
             INSERT INTO assets VALUES (1,'Screenshot 2024-01-01 at 10.00.00.png','png','image',NULL);
             INSERT INTO assets VALUES (2,'IMG_0001.PNG','png','image',NULL);
             INSERT INTO assets VALUES (3,'IMG_0002.JPG','jpg','image','Apple iPhone 15');
             INSERT INTO assets VALUES (4,'holiday.jpg','jpg','image',NULL);
             INSERT INTO asset_labels VALUES (4,'screenshot');",
        )
        .unwrap();
        let n: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM assets WHERE {SCREENSHOT_COND}"), [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(n, 3);
    }

    #[test]
    fn days_left_counts_down_from_thirty() {
        assert_eq!(days_left(now()), DELETED_KEEP_DAYS);
        assert_eq!(days_left(now() - 29 * 86_400 - 10), 1);
        assert_eq!(days_left(now() - 31 * 86_400), 0);
    }
}
