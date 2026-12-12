//! Portable, per-folder metadata stored *inside* the media folder, so a folder
//! carries its favorites, face names, and analysis cache to any Mac.
//!
//! Files under `<root>/.trove/`:
//!   - `curation.json` — favorites + face names (small, plain text, atomic
//!     write; the irreplaceable user intent, kept human-readable and separate
//!     so a damaged analysis cache never risks it).
//!   - `analysis.db` — a compact SQLite cache of derived analysis (scene labels,
//!     OCR text, and faces incl. box + cluster + embedding). Lets a folder skip
//!     re-analysis on any machine; only new/changed media is analyzed.
//!
//! Everything is keyed by the asset's path **relative to the folder root**, so
//! it stays valid when the folder moves or is opened on another computer. A
//! cached record is only reused when the file's `size` and `mtime` still match.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

// Distinguishes concurrent atomic writes so overlapping favorite toggles don't
// share (and clobber) one temp file before the rename.
static WRITE_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn dir(root: &Path) -> PathBuf {
    root.join(".trove")
}
fn curation_file(root: &Path) -> PathBuf {
    dir(root).join("curation.json")
}
fn analysis_file(root: &Path) -> PathBuf {
    dir(root).join("analysis.db")
}

/// Absolute path under `root` -> portable '/'-separated relative path. `None`
/// when `abs` is not actually under `root`.
fn rel(root: &Path, abs: &str) -> Option<String> {
    let stripped = Path::new(abs).strip_prefix(root).ok()?;
    let s = stripped.to_string_lossy().replace('\\', "/");
    (!s.is_empty()).then_some(s)
}
fn abs(root: &Path, rel: &str) -> String {
    root.join(rel).to_string_lossy().to_string()
}

/// A cached face box: (x, y, w, h, cluster, embedding).
type Face = (f64, f64, f64, f64, Option<i64>, Vec<u8>);

fn io_err<E: std::fmt::Display>(e: E) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Other, e.to_string())
}

/// Whether Trove is allowed to *write* its sidecar into the folder. Reading an
/// existing sidecar is always fine; this only gates creating/updating it.
pub fn enabled(conn: &Connection) -> bool {
    conn.query_row("SELECT v FROM meta WHERE k='sidecar_enabled'", [], |r| {
        r.get::<_, String>(0)
    })
    .map(|v| v != "0")
    .unwrap_or(true)
}

// ----------------------------- curation.json -----------------------------

#[derive(Serialize, Deserialize, Default)]
struct Curation {
    version: u32,
    #[serde(default)]
    favorites: Vec<String>,
    #[serde(default)]
    names: Vec<NamedFace>,
}

#[derive(Serialize, Deserialize)]
struct NamedFace {
    path: String,
    cx: f64,
    cy: f64,
    name: String,
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let seq = WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("{}.{}.tmp", std::process::id(), seq));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Merge an existing `curation.json` into the central durable tables (as
/// absolute paths). Missing/unreadable/malformed file is a silent no-op.
pub fn import_curation(conn: &Connection, root: &Path) {
    let Ok(text) = std::fs::read_to_string(curation_file(root)) else {
        return;
    };
    let Ok(cur) = serde_json::from_str::<Curation>(&text) else {
        return;
    };
    for relp in &cur.favorites {
        let _ = conn.execute(
            "INSERT OR IGNORE INTO favorites(path) VALUES(?1)",
            [abs(root, relp)],
        );
    }
    for nf in &cur.names {
        if nf.name.trim().is_empty() {
            continue;
        }
        let _ = conn.execute(
            "INSERT OR REPLACE INTO named_faces(path,cx,cy,name) VALUES(?1,?2,?3,?4)",
            rusqlite::params![abs(root, &nf.path), nf.cx, nf.cy, nf.name],
        );
    }
}

/// Rewrite `curation.json` from the central tables, keeping only entries that
/// live under `root`. Best-effort: a read-only folder just fails quietly.
pub fn export_curation(conn: &Connection, root: &Path) -> std::io::Result<()> {
    let mut cur = Curation {
        version: 1,
        favorites: Vec::new(),
        names: Vec::new(),
    };
    {
        let mut stmt = conn.prepare("SELECT path FROM favorites").map_err(io_err)?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(io_err)?;
        for p in rows.flatten() {
            if let Some(rp) = rel(root, &p) {
                cur.favorites.push(rp);
            }
        }
    }
    {
        let mut stmt = conn
            .prepare("SELECT path,cx,cy,name FROM named_faces")
            .map_err(io_err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, f64>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })
            .map_err(io_err)?;
        for (p, cx, cy, name) in rows.flatten() {
            if let Some(rp) = rel(root, &p) {
                cur.names.push(NamedFace {
                    path: rp,
                    cx,
                    cy,
                    name,
                });
            }
        }
    }
    cur.favorites.sort();
    cur.names.sort_by(|a, b| a.path.cmp(&b.path));
    let bytes = serde_json::to_vec_pretty(&cur).map_err(io_err)?;
    write_atomic(&curation_file(root), &bytes)
}

// ------------------------------ analysis.db ------------------------------

/// Open the analysis cache. `create=false` returns `None` if it doesn't exist.
/// Uses rollback-journal mode (no `-wal`/`-shm` sidecars) so the cache is a
/// single self-contained file that copies/syncs cleanly.
fn open_analysis(root: &Path, create: bool) -> Option<Connection> {
    let file = analysis_file(root);
    if !create && !file.exists() {
        return None;
    }
    if create {
        std::fs::create_dir_all(dir(root)).ok()?;
    }
    let conn = Connection::open(&file).ok()?;
    let _ = conn.pragma_update(None, "journal_mode", "DELETE");
    let _ = conn.busy_timeout(Duration::from_secs(10));
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS a (
            path TEXT PRIMARY KEY, size INTEGER, mtime INTEGER, ocr TEXT
         );
         CREATE TABLE IF NOT EXISTS a_labels (path TEXT, label TEXT);
         CREATE TABLE IF NOT EXISTS a_faces (
            path TEXT, x REAL, y REAL, w REAL, h REAL, cluster INTEGER, embedding BLOB
         );
         CREATE TABLE IF NOT EXISTS a_embed (
            path TEXT PRIMARY KEY, model TEXT, dim INTEGER, vec BLOB
         );
         CREATE INDEX IF NOT EXISTS idx_a_labels ON a_labels(path);
         CREATE INDEX IF NOT EXISTS idx_a_faces ON a_faces(path);",
    )
    .ok()?;
    Some(conn)
}

/// Restore cached analysis for assets whose file is unchanged (`size`+`mtime`
/// match), marking them `vision_done` so the Vision pass skips them. Returns the
/// number of assets restored. Only touches `vision_done=0` image rows.
pub fn restore_analysis(central: &mut Connection, root: &Path) -> usize {
    let Some(side) = open_analysis(root, false) else {
        return 0;
    };
    restore_from(central, &side, root, true)
}

/// Restore analysis that another folder's sidecar already holds: a subfolder
/// analysed on its own before this folder was opened, or a folder above this
/// one that was analysed as a whole. Each sidecar is keyed relative to its own
/// folder, so the same `size`+`mtime` check applies unchanged. Run after
/// [`restore_analysis`], so this folder's own cache wins, and only for photos
/// still waiting for analysis. Returns how many were restored.
///
/// Face groups are numbered per sidecar, so faces from another one come in
/// ungrouped and are grouped again by the caller.
pub fn restore_related(central: &mut Connection, root: &Path) -> usize {
    let mut restored = 0;
    for side_root in related_sidecars(central, root) {
        if let Some(side) = open_analysis(&side_root, false) {
            restored += restore_from(central, &side, &side_root, false);
        }
    }
    restored
}

/// Folders above `root`, then folders inside it that hold photos still waiting
/// for analysis, that have an analysis cache of their own. Shallowest first,
/// so one big cache covers as much as it can before smaller ones are opened.
fn related_sidecars(central: &Connection, root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = root
        .ancestors()
        .skip(1)
        .filter(|p| p.parent().is_some())
        .filter(|p| analysis_file(p).is_file())
        .map(Path::to_path_buf)
        .collect();
    found.reverse();

    let pending: Vec<String> = central
        .prepare("SELECT path FROM assets WHERE kind='image' AND vision_done=0")
        .and_then(|mut st| st.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().collect()))
        .unwrap_or_default();
    let mut dirs: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    for path in &pending {
        // Every folder between the file and `root`. Once a folder is known,
        // so are all the ones above it.
        for dir in Path::new(path).ancestors().skip(1) {
            if dir == root || !dir.starts_with(root) || !dirs.insert(dir.to_path_buf()) {
                break;
            }
        }
    }
    let mut nested: Vec<PathBuf> = dirs.into_iter().filter(|d| analysis_file(d).is_file()).collect();
    nested.sort_by_key(|d| (d.components().count(), d.clone()));
    found.extend(nested);
    found
}

/// Restore from one sidecar the analysis of photos under `side_root` that are
/// still waiting for it. `keep_groups` keeps the sidecar's face group numbers,
/// which only mean something in the folder that wrote them.
fn restore_from(central: &mut Connection, side: &Connection, side_root: &Path, keep_groups: bool) -> usize {
    let prefix = format!("{}/", side_root.to_string_lossy().trim_end_matches('/'));
    let candidates: Vec<(i64, String, i64, i64)> = {
        let Ok(mut stmt) = central.prepare(
            "SELECT id,path,size,mtime FROM assets
             WHERE kind='image' AND vision_done=0 AND substr(path,1,?1)=?2",
        ) else {
            return 0;
        };
        let Ok(rows) = stmt.query_map(rusqlite::params![prefix.chars().count() as i64, prefix], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
            ))
        }) else {
            return 0;
        };
        rows.flatten().collect()
    };
    if candidates.is_empty() {
        return 0;
    }

    // Collect every cache hit before touching the central db: these are reads
    // against a file that may live on a slow external volume, and holding the
    // central write lock across them blocks the UI connection long enough for its
    // commands to fail with "database is locked".
    /// id, OCR text, labels, faces, and the semantic vector if the sidecar
    /// holds one for the model we search with.
    type Hit = (i64, Option<String>, Vec<String>, Vec<Face>, Option<Vec<u8>>);
    let mut hits: Vec<Hit> = Vec::new();
    for (id, path, size, mtime) in candidates {
        let Some(relp) = rel(side_root, &path) else { continue };
        let hit: Option<(i64, i64, Option<String>)> = side
            .query_row("SELECT size,mtime,ocr FROM a WHERE path=?1", [&relp], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .ok();
        let Some((ssize, smtime, socr)) = hit else {
            continue;
        };
        if ssize != size || smtime != mtime {
            continue; // file changed since it was analyzed -> re-analyze it
        }
        let labels: Vec<String> = side
            .prepare("SELECT label FROM a_labels WHERE path=?1")
            .and_then(|mut st| {
                st.query_map([&relp], |r| r.get::<_, String>(0))
                    .map(|rows| rows.flatten().collect())
            })
            .unwrap_or_default();
        let faces: Vec<Face> = side
            .prepare("SELECT x,y,w,h,cluster,embedding FROM a_faces WHERE path=?1")
            .and_then(|mut st| {
                st.query_map([&relp], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                })
                .map(|rows| rows.flatten().collect())
            })
            .unwrap_or_default();

        // Only a vector from the model we're actually searching with: a
        // sidecar written by a build with a different encoder describes a
        // different space, and mixing the two silently ruins every score.
        let vec: Option<Vec<u8>> = side
            .query_row(
                "SELECT vec FROM a_embed WHERE path=?1 AND model=?2 AND dim=?3",
                rusqlite::params![&relp, crate::embed::MODEL_ID, crate::embed::DIM as i64],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .ok()
            // Decoding is the honest test of "can we read this": a blob of the
            // wrong width is a foreign or truncated vector, not a short one.
            .filter(|b| crate::embed::from_bytes(b).is_some());

        hits.push((id, socr, labels, faces, vec));
    }
    if hits.is_empty() {
        return 0;
    }

    let Ok(tx) = crate::db::write_tx(central) else {
        return 0;
    };
    let mut restored = 0usize;
    for (id, socr, labels, faces, vec) in &hits {
        let _ = tx.execute(
            "UPDATE assets SET ocr=?1, vision_done=1 WHERE id=?2",
            rusqlite::params![socr, id],
        );
        let _ = tx.execute("DELETE FROM asset_labels WHERE asset_id=?1", [id]);
        let _ = tx.execute("DELETE FROM faces WHERE asset_id=?1", [id]);
        for l in labels {
            let _ = tx.execute(
                "INSERT OR IGNORE INTO asset_labels(asset_id,label) VALUES(?1,?2)",
                rusqlite::params![id, l],
            );
        }
        for (x, y, w, h, cluster, emb) in faces {
            let cluster = if keep_groups { *cluster } else { None };
            let _ = tx.execute(
                "INSERT INTO faces(asset_id,x,y,w,h,embedding,cluster_id) VALUES(?1,?2,?3,?4,?5,?6,?7)",
                rusqlite::params![id, x, y, w, h, emb, cluster],
            );
        }
        // Embeddings cost ~36 ms of Core ML per photo to recompute, so
        // carrying them across a rescan is the difference between a folder
        // being instantly searchable and half an hour of re-analysis.
        let _ = tx.execute("DELETE FROM asset_embeddings WHERE asset_id=?1", [id]);
        if let Some(v) = vec {
            let _ = tx.execute(
                "INSERT INTO asset_embeddings(asset_id,model,dim,vec) VALUES(?1,?2,?3,?4)",
                rusqlite::params![id, crate::embed::MODEL_ID, crate::embed::DIM as i64, v],
            );
        }
        restored += 1;
    }
    let _ = tx.commit();
    restored
}

/// Write the current analysis for every analyzed asset into the sidecar (full
/// rebuild, so deleted media is pruned). Best-effort: silently does nothing if
/// the folder can't be written.
pub fn export_analysis(central: &Connection, root: &Path) {
    let Some(mut side) = open_analysis(root, true) else {
        return;
    };
    let assets: Vec<(i64, String, i64, i64, Option<String>)> = {
        let Ok(mut stmt) =
            central.prepare("SELECT id,path,size,mtime,ocr FROM assets WHERE vision_done=1")
        else {
            return;
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        }) else {
            return;
        };
        rows.flatten().collect()
    };

    // Read labels/faces per asset up front, then write in one transaction.
    let Ok(tx) = side.transaction() else { return };
    if tx
        .execute_batch("DELETE FROM a; DELETE FROM a_labels; DELETE FROM a_faces; DELETE FROM a_embed;")
        .is_err()
    {
        return;
    }
    for (id, path, size, mtime, ocr) in &assets {
        write_asset(&tx, central, root, *id, path, *size, *mtime, ocr.as_deref());
    }
    let _ = tx.commit();
}

/// Write the analysis of just these assets into the sidecar, replacing what it
/// held for them and leaving everything else. Called after each Vision batch,
/// so a run that is stopped, or a folder switch that clears the index, keeps
/// the analysis already done. Rows no longer in the index are skipped, so a
/// switch racing this call can't take anything out of the sidecar.
pub fn save_assets(central: &Connection, root: &Path, ids: &[i64]) {
    if ids.is_empty() {
        return;
    }
    let Some(mut side) = open_analysis(root, true) else {
        return;
    };
    let Ok(tx) = side.transaction() else { return };
    for id in ids {
        let row: Option<(String, i64, i64, Option<String>)> = central
            .query_row(
                "SELECT path,size,mtime,ocr FROM assets WHERE id=?1 AND vision_done=1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .ok();
        let Some((path, size, mtime, ocr)) = row else { continue };
        let Some(relp) = rel(root, &path) else { continue };
        for table in ["a_labels", "a_faces", "a_embed"] {
            let _ = tx.execute(&format!("DELETE FROM {table} WHERE path=?1"), [&relp]);
        }
        write_asset(&tx, central, root, *id, &path, size, mtime, ocr.as_deref());
    }
    let _ = tx.commit();
}

/// One asset's analysis into the sidecar. Labels and faces are appended, so
/// the caller clears them first.
#[allow(clippy::too_many_arguments)]
fn write_asset(
    tx: &rusqlite::Transaction,
    central: &Connection,
    root: &Path,
    id: i64,
    path: &str,
    size: i64,
    mtime: i64,
    ocr: Option<&str>,
) {
    let Some(relp) = rel(root, path) else { return };
    let _ = tx.execute(
        "INSERT OR REPLACE INTO a(path,size,mtime,ocr) VALUES(?1,?2,?3,?4)",
        rusqlite::params![relp, size, mtime, ocr],
    );
    let labels: Vec<String> = central
        .prepare("SELECT label FROM asset_labels WHERE asset_id=?1")
        .and_then(|mut st| {
            st.query_map([id], |r| r.get::<_, String>(0))
                .map(|rows| rows.flatten().collect())
        })
        .unwrap_or_default();
    for l in labels {
        let _ = tx.execute(
            "INSERT INTO a_labels(path,label) VALUES(?1,?2)",
            rusqlite::params![relp, l],
        );
    }
    let faces: Vec<Face> = central
        .prepare("SELECT x,y,w,h,cluster_id,embedding FROM faces WHERE asset_id=?1")
        .and_then(|mut st| {
            st.query_map([id], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .map(|rows| rows.flatten().collect())
        })
        .unwrap_or_default();
    for (x, y, w, h, cluster, emb) in faces {
        let _ = tx.execute(
            "INSERT INTO a_faces(path,x,y,w,h,cluster,embedding) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            rusqlite::params![relp, x, y, w, h, cluster, emb],
        );
    }
    // Stored with its model id, so a later build reading this sidecar can
    // tell whether the vector still means anything to it.
    let embedding: Option<(String, i64, Vec<u8>)> = central
        .query_row(
            "SELECT model,dim,vec FROM asset_embeddings WHERE asset_id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();
    if let Some((model, dim, vec)) = embedding {
        let _ = tx.execute(
            "INSERT OR REPLACE INTO a_embed(path,model,dim,vec) VALUES(?1,?2,?3,?4)",
            rusqlite::params![relp, model, dim, vec],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn insert_asset(conn: &Connection, path: &str, mtime: i64, vision_done: i64, ocr: &str) -> i64 {
        conn.execute(
            "INSERT INTO assets(path,name,kind,size,mtime,capture_ts,year,month,day,vision_done,ocr)
             VALUES(?1,'x','image',100,?2,0,2020,1,1,?3,?4)",
            rusqlite::params![path, mtime, vision_done, ocr],
        )
        .unwrap();
        conn.query_row("SELECT id FROM assets WHERE path=?1", [path], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn export_then_restore_on_fresh_machine() {
        let tmp = std::env::temp_dir().join(format!("trove_sidecar_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("media");
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("sub/a.jpg");
        let fpath = file.to_string_lossy().to_string();

        // ---- Machine A: index with analysis, a favorite, and a named face.
        let mut conn_a = db::open(&tmp.join("a.sqlite")).unwrap();
        let id = insert_asset(&conn_a, &fpath, 1000, 1, "hello world");
        conn_a
            .execute("INSERT INTO asset_labels(asset_id,label) VALUES(?1,'beach')", [id])
            .unwrap();
        conn_a
            .execute(
                "INSERT INTO faces(asset_id,x,y,w,h,embedding,cluster_id) VALUES(?1,0.1,0.2,0.3,0.4,?2,7)",
                rusqlite::params![id, vec![9u8, 8, 7, 6]],
            )
            .unwrap();
        let vector: Vec<f32> = (0..crate::embed::DIM)
            .map(|i| if i == 5 { 1.0 } else { 0.0 })
            .collect();
        {
            let tx = db::write_tx(&mut conn_a).unwrap();
            crate::embed::store(&tx, id, &vector).unwrap();
            tx.commit().unwrap();
        }
        conn_a
            .execute("INSERT INTO favorites(path) VALUES(?1)", [&fpath])
            .unwrap();
        conn_a
            .execute(
                "INSERT INTO named_faces(path,cx,cy,name) VALUES(?1,0.25,0.4,'Ana')",
                [&fpath],
            )
            .unwrap();

        export_curation(&conn_a, &root).unwrap();
        export_analysis(&conn_a, &root);
        assert!(curation_file(&root).exists());
        assert!(analysis_file(&root).exists());

        // ---- Machine B: fresh DB; folder copied so the file is at the same
        // relative path (fresh id, favorite=0, vision_done=0).
        let mut conn_b = db::open(&tmp.join("b.sqlite")).unwrap();
        import_curation(&conn_b, &root);
        insert_asset(&conn_b, &fpath, 1000, 0, "");
        conn_b
            .execute(
                "UPDATE assets SET favorite=1 WHERE path IN (SELECT path FROM favorites)",
                [],
            )
            .unwrap();
        assert_eq!(restore_analysis(&mut conn_b, &root), 1);

        let (fav, done, ocr): (i64, i64, String) = conn_b
            .query_row(
                "SELECT favorite,vision_done,ocr FROM assets WHERE path=?1",
                [&fpath],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(fav, 1, "favorite restored by relative path");
        assert_eq!(done, 1, "marked analyzed so Vision skips it");
        assert_eq!(ocr, "hello world");
        let cluster: i64 = conn_b
            .query_row("SELECT cluster_id FROM faces", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cluster, 7, "face + cluster restored");
        let labels: i64 = conn_b
            .query_row("SELECT COUNT(*) FROM asset_labels", [], |r| r.get(0))
            .unwrap();
        assert_eq!(labels, 1);
        let named: i64 = conn_b
            .query_row("SELECT COUNT(*) FROM named_faces WHERE name='Ana'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(named, 1, "name imported from curation.json");

        // The semantic vector survives, pointing the same way it did on A:
        // half an hour of Core ML per 50,000 photos is not worth redoing for a
        // folder whose files haven't changed.
        let blob: Vec<u8> = conn_b
            .query_row(
                "SELECT vec FROM asset_embeddings e JOIN assets a ON a.id=e.asset_id \
                 WHERE a.path=?1 AND e.model=?2",
                rusqlite::params![&fpath, crate::embed::MODEL_ID],
                |r| r.get(0),
            )
            .expect("embedding restored");
        let back = crate::embed::from_bytes(&blob).expect("stored at the expected width");
        assert!(back[5] > 0.99, "same direction, not just the same length");

        // A changed file (different mtime) must NOT be restored -> re-analyzed.
        conn_b
            .execute("UPDATE assets SET vision_done=0, mtime=2000", [])
            .unwrap();
        conn_b.execute("DELETE FROM faces", []).unwrap();
        assert_eq!(restore_analysis(&mut conn_b, &root), 0);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A folder analysed on its own lends its analysis to the drive above it,
    /// and the drive's lends to a folder inside it. Faces come in ungrouped.
    #[test]
    fn related_folders_share_analysis() {
        let tmp = std::env::temp_dir().join(format!("trove_sidecar_related_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let drive = tmp.join("drive");
        let trip = drive.join("2019/Goa");
        std::fs::create_dir_all(&trip).unwrap();
        let in_trip = trip.join("beach.jpg").to_string_lossy().to_string();
        let elsewhere = drive.join("2020/x.jpg").to_string_lossy().to_string();

        // The trip folder was opened and analysed on its own.
        let mut a = db::open(&tmp.join("a.sqlite")).unwrap();
        let id = insert_asset(&a, &in_trip, 1000, 1, "sunset");
        a.execute(
            "INSERT INTO faces(asset_id,x,y,w,h,embedding,cluster_id) VALUES(?1,0.1,0.2,0.3,0.4,?2,7)",
            rusqlite::params![id, vec![1u8, 2, 3, 4]],
        )
        .unwrap();
        export_analysis(&a, &trip);

        // Now the whole drive: its own cache has nothing, the trip's has one.
        let mut b = db::open(&tmp.join("b.sqlite")).unwrap();
        insert_asset(&b, &in_trip, 1000, 0, "");
        insert_asset(&b, &elsewhere, 1000, 0, "");
        assert_eq!(restore_analysis(&mut b, &drive), 0);
        assert_eq!(related_sidecars(&b, &drive), vec![trip.clone()]);
        assert_eq!(restore_related(&mut b, &drive), 1, "the trip's photo is reused");
        let (done, ocr): (i64, String) = b
            .query_row("SELECT vision_done,ocr FROM assets WHERE path=?1", [&in_trip], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((done, ocr.as_str()), (1, "sunset"));
        let cluster: Option<i64> = b.query_row("SELECT cluster_id FROM faces", [], |r| r.get(0)).unwrap();
        assert_eq!(cluster, None, "face groups are per folder, so it is regrouped");
        let left: i64 = b
            .query_row("SELECT COUNT(*) FROM assets WHERE vision_done=0", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 1, "the photo outside the trip still needs analysis");

        // The drive is analysed and saved batch by batch; then the trip
        // folder alone, on a fresh index, takes it from the drive's cache.
        b.execute("UPDATE assets SET vision_done=1, ocr='desk' WHERE path=?1", [&elsewhere]).unwrap();
        let ids: Vec<i64> = b
            .prepare("SELECT id FROM assets")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .flatten()
            .collect();
        save_assets(&b, &drive, &ids);
        std::fs::remove_dir_all(dir(&trip)).unwrap();
        let mut c = db::open(&tmp.join("c.sqlite")).unwrap();
        insert_asset(&c, &in_trip, 1000, 0, "");
        assert_eq!(related_sidecars(&c, &trip), vec![drive.clone()]);
        assert_eq!(restore_related(&mut c, &trip), 1, "reused from the drive above");

        // A file that changed since is analysed again, whichever cache has it.
        let mut d = db::open(&tmp.join("d.sqlite")).unwrap();
        insert_asset(&d, &in_trip, 2000, 0, "");
        assert_eq!(restore_related(&mut d, &trip), 0);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Saving a batch adds to the cache without dropping what was there.
    #[test]
    fn save_assets_adds_without_pruning() {
        let tmp = std::env::temp_dir().join(format!("trove_sidecar_save_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("media");
        std::fs::create_dir_all(&root).unwrap();
        let one = root.join("1.jpg").to_string_lossy().to_string();
        let two = root.join("2.jpg").to_string_lossy().to_string();
        let a = db::open(&tmp.join("a.sqlite")).unwrap();
        let id1 = insert_asset(&a, &one, 1000, 1, "first");
        save_assets(&a, &root, &[id1]);
        // A second batch, then the first saved again with new labels.
        let id2 = insert_asset(&a, &two, 1000, 1, "second");
        a.execute("INSERT INTO asset_labels(asset_id,label) VALUES(?1,'dog')", [id1]).unwrap();
        save_assets(&a, &root, &[id2]);
        save_assets(&a, &root, &[id1]);
        save_assets(&a, &root, &[id1]);
        // An id that is no longer in the index (a folder switch cleared it).
        save_assets(&a, &root, &[9999]);
        let side = open_analysis(&root, false).unwrap();
        let n: i64 = side.query_row("SELECT COUNT(*) FROM a", [], |r| r.get(0)).unwrap();
        let labels: i64 = side.query_row("SELECT COUNT(*) FROM a_labels", [], |r| r.get(0)).unwrap();
        assert_eq!((n, labels), (2, 1), "both kept, labels not duplicated");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
