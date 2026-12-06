//! Semantic image search: storing CLIP-style embeddings, encoding a query, and
//! ranking by cosine similarity.
//!
//! Vectors come from the Vision helper (see `vision/clip.swift`), which runs
//! SigLIP's image encoder on the `CGImage` it already decoded for OCR and face
//! detection, and its text encoder on token ids produced here. Both encoders
//! L2-normalise their output, so similarity is a plain dot product.
//!
//! Everything in this module degrades to "no results" rather than an error when
//! the model isn't installed. Semantic search is an opt-in extra; it must never
//! be able to break browsing or text search.

use half::f16;
use rusqlite::Connection;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Which encoder produced a stored vector. Written alongside every row so a
/// model change invalidates old vectors instead of silently comparing two
/// different embedding spaces.
pub const MODEL_ID: &str = "siglip-base-patch16-224/fp16";

/// SigLIP base's embedding width.
pub const DIM: usize = 768;

/// SigLIP is trained with text padded to exactly this length; clip.swift's
/// graph has it baked in as a fixed shape.
const TEXT_TOKENS: usize = 64;

/// Below this cosine nothing in the library is worth showing at all.
///
/// SigLIP's scores are not calibrated probabilities and its learned sigmoid
/// does not make them so: `logit_scale` 117.33 with `logit_bias` -12.93 puts
/// even correct matches near p=0.03, because that bias is tuned for a training
/// batch that is overwhelmingly negative pairs. So a raw cosine it is.
///
/// This catches only the queries that are nowhere near the library: measured
/// over a 321-photo library, "a baby sleeping" tops out at -0.018, "a sandy
/// beach with palm trees" at 0.002, "a dog running in a park" at 0.011.
///
/// It cannot do more than that, and an earlier measurement over 130 photos
/// suggesting it could (present concepts 0.068-0.080, absent 0.000-0.009) does
/// not survive a second library. There the absent "wedding cake" tops out at
/// 0.0502 and the absent "a photo of a snow covered mountain" at 0.0602, both
/// ABOVE the present "food" at 0.0477 — the distributions overlap, so no
/// absolute cutoff separates a concept the library has from one it lacks. Ask
/// for something that isn't there and the nearest thing comes back; that is
/// what `TAIL_RATIO` and the UI's "matching ..." line are for, not this.
pub const MATCH_FLOOR: f32 = 0.03;

/// How far below a query's own best match a hit can sit and still belong to it.
///
/// The absolute score of a true match moves with the wording: "food" tops out
/// at 0.048 over the same library where "racing car" reaches 0.080 and "a group
/// photo of people in team shirts" reaches 0.133. What travels better is the
/// shape of the list. A query the library answers decays slowly — "racing car"
/// is still at 0.81 of its best by the twelfth hit — while the tail of a query
/// it half-answers falls away, and those stragglers are the nearest remaining
/// thing rather than another answer.
///
/// At 0.7, "food" over that library keeps its six table-and-plates photos and
/// drops the logo sculpture and the empty restaurant that sat at 0.68 and 0.66
/// of the best score. Lower ratios keep them; much higher starts cutting into
/// slowly-decaying queries that are all genuine matches.
///
/// It is a trade, not a classifier. The same library's "in front of the
/// Atlassian logo" goes from 35 semantic hits to 11, and two of the lost ones
/// are real — photos whose logo the OCR mangled, sitting at 0.64 and 0.62 of a
/// best match that was unusually strong. A ratio loose enough to keep them is
/// loose enough to keep the empty restaurant.
///
/// Two alternatives measured over the same library and rejected: a higher
/// absolute floor (the distributions overlap — see MATCH_FLOOR), and a cut at
/// mean + k standard deviations over every score in the library, where the
/// absent "wedding cake" reaches 3.15 sd and the present "a formula one racing
/// car" only 2.20.
pub const TAIL_RATIO: f32 = 0.7;

/// Where the downloaded model lives, if it is installed.
///
/// The model is ~405 MB and fetched on demand rather than bundled, so its
/// absence is the normal state for most users.
pub fn model_dir(app_data: &Path) -> PathBuf {
    app_data.join("clip-model")
}

/// Is the model installed and complete? A partial download must not look ready.
///
/// Existence alone is not enough: an `.mlpackage` is a directory, so a download
/// interrupted halfway leaves one that exists and is useless. The converter
/// writes a `manifest.json` recording the byte size of each part, and this
/// compares against it — enough to catch truncation, which is the failure a
/// 405 MB download actually produces. The manifest also carries sha256 for each
/// part; verifying those belongs in the installer, once, not in a check that
/// runs on every search keystroke.
pub fn installed(app_data: &Path) -> bool {
    complete(&model_dir(app_data))
}

/// The parts a usable model directory has to contain.
const PARTS: [&str; 3] = [
    "SiglipImage.mlpackage",
    "SiglipText.mlpackage",
    "tokenizer.json",
];

fn complete(dir: &Path) -> bool {
    let expected: Option<serde_json::Value> = std::fs::read_to_string(dir.join("manifest.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    PARTS.iter().all(|part| {
        let p = dir.join(part);
        if !p.exists() {
            return false;
        }
        // No manifest (a hand-assembled or older model directory): fall back to
        // existence, which is what this used to do. Better than refusing to run.
        let Some(want) = expected
            .as_ref()
            .and_then(|m| m.get("sizes_bytes"))
            .and_then(|s| s.get(part))
            .and_then(serde_json::Value::as_u64)
        else {
            return true;
        };
        tree_size(&p) >= want
    })
}

/// Total bytes under a path, following one level of directory structure as deep
/// as it goes. An `.mlpackage` is a small tree, not a file.
fn tree_size(p: &Path) -> u64 {
    let Ok(meta) = std::fs::metadata(p) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    std::fs::read_dir(p)
        .map(|rd| {
            rd.flatten()
                .map(|e| tree_size(&e.path()))
                .sum()
        })
        .unwrap_or(0)
}

// ---------------------------------------------------------------- encoding

/// L2-normalise, then pack as little-endian f16.
///
/// Normalising here rather than trusting the encoder matters: the model's own
/// output lands within about 0.0005 of unit length, and f16 rounding moves it
/// again, so without this the "cosine" would be a dot product of
/// almost-unit vectors and scores would not be comparable between photos.
pub fn to_bytes(v: &[f32]) -> Vec<u8> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let inv = if norm > 0.0 { 1.0 / norm } else { 0.0 };
    let mut out = Vec::with_capacity(v.len() * 2);
    for x in v {
        out.extend_from_slice(&f16::from_f32(x * inv).to_le_bytes());
    }
    out
}

/// Unpack little-endian f16s. Returns None if the blob isn't a whole number of
/// f16s of the expected width — a truncated or foreign blob should be ignored,
/// not interpreted.
pub fn from_bytes(b: &[u8]) -> Option<Vec<f32>> {
    if b.len() != DIM * 2 {
        return None;
    }
    Some(
        b.chunks_exact(2)
            .map(|c| f16::from_le_bytes([c[0], c[1]]).to_f32())
            .collect(),
    )
}

// ---------------------------------------------------------------- storage

/// Upsert one asset's embedding inside the caller's transaction.
pub fn store(tx: &rusqlite::Transaction, asset_id: i64, v: &[f32]) -> rusqlite::Result<()> {
    if v.len() != DIM {
        return Ok(()); // a vector of the wrong width is not ours to store
    }
    tx.execute(
        "INSERT INTO asset_embeddings(asset_id, model, dim, vec) VALUES(?1,?2,?3,?4) \
         ON CONFLICT(asset_id) DO UPDATE SET model=excluded.model, dim=excluded.dim, \
         vec=excluded.vec",
        rusqlite::params![asset_id, MODEL_ID, DIM as i64, to_bytes(v)],
    )?;
    Ok(())
}

/// How many assets have a usable embedding, and how many images could have one.
pub fn coverage(conn: &Connection) -> (i64, i64) {
    let have = conn
        .query_row(
            "SELECT COUNT(*) FROM asset_embeddings e JOIN assets a ON a.id = e.asset_id \
             WHERE e.model = ?1 AND e.dim = ?2",
            rusqlite::params![MODEL_ID, DIM as i64],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let total = conn
        .query_row("SELECT COUNT(*) FROM assets WHERE kind='image'", [], |r| {
            r.get(0)
        })
        .unwrap_or(0);
    (have, total)
}

// ---------------------------------------------------------------- searching

/// Cosine similarity of every candidate vector against `q`, best first.
///
/// Brute force, streamed straight out of SQLite: no index, no cached matrix, no
/// vector database. 768 dims is small enough that the dot products are not the
/// cost — reading the blobs is — and SQLite's page cache handles that well
/// enough that a library-sized scan stays interactive. Rows whose model or
/// width doesn't match are skipped by the query, so a model change can't mix
/// two embedding spaces.
/// `allowed`, when given, is the set of assets the query's other constraints
/// left standing — a place, a date, a person. Ranking has to happen inside that
/// set, not before it: "photos in Bangalore" has only a few hundred candidates
/// in a library of fifty thousand, and the globally nearest hundred vectors
/// could easily contain none of them, leaving a search that should have worked
/// with nothing to show.
pub fn search(
    conn: &Connection,
    q: &[f32],
    floor: f32,
    limit: usize,
    allowed: Option<&std::collections::HashSet<i64>>,
) -> Vec<(i64, f32)> {
    if q.len() != DIM {
        return Vec::new();
    }
    if allowed.is_some_and(|a| a.is_empty()) {
        return Vec::new();
    }
    let mut stmt = match conn.prepare(
        "SELECT asset_id, vec FROM asset_embeddings WHERE model = ?1 AND dim = ?2",
    ) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let rows = match stmt.query_map(rusqlite::params![MODEL_ID, DIM as i64], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?))
    }) {
        Ok(r) => r,
        Err(_) => return Vec::new(),
    };

    let mut hits: Vec<(i64, f32)> = Vec::new();
    for (id, blob) in rows.flatten() {
        if blob.len() != DIM * 2 || allowed.is_some_and(|a| !a.contains(&id)) {
            continue;
        }
        // Dot product straight off the bytes: converting a whole Vec<f32> per
        // row would allocate once per asset for no benefit.
        let mut dot = 0.0f32;
        for (i, c) in blob.chunks_exact(2).enumerate() {
            dot += f16::from_le_bytes([c[0], c[1]]).to_f32() * q[i];
        }
        if dot >= floor {
            hits.push((id, dot));
        }
    }
    hits.sort_by(|a, b| b.1.total_cmp(&a.1));
    // Keep what belongs to this query, not everything that cleared the floor:
    // see TAIL_RATIO. Measured against the best score this query actually
    // found, so it costs nothing when every hit is a good one.
    if let Some(top) = hits.first().map(|(_, s)| *s).filter(|s| *s > 0.0) {
        let cut = top * TAIL_RATIO;
        hits.retain(|(_, s)| *s >= cut);
    }
    hits.truncate(limit);
    hits
}

// ---------------------------------------------------------------- queries

/// A long-lived text encoder: one helper process, one loaded tokenizer.
///
/// Search runs as the user types, and both halves of encoding a query are
/// expensive to set up and cheap to reuse: launching the helper means loading
/// and possibly compiling a Core ML graph, and `tokenizer.json` is a multi-
/// megabyte file to parse. The helper's `--embed-text` mode is a read-a-line,
/// write-a-line loop precisely so one process can serve every keystroke.
///
/// Every method returns None rather than an error when the model is missing or
/// the helper dies; a dead helper is respawned on the next query.
pub struct TextEncoder {
    helper: PathBuf,
    model: PathBuf,
    tokenizer: tokenizers::Tokenizer,
    session: std::sync::Mutex<Option<Session>>,
}

struct Session {
    /// Shared so the watchdog in `round_trip` can kill it while this thread is
    /// blocked reading the reply.
    child: std::sync::Arc<std::sync::Mutex<std::process::Child>>,
    stdin: std::process::ChildStdin,
    out: BufReader<std::process::ChildStdout>,
}

/// How long to wait for one query's answer.
///
/// Generous: the first query of a session pays for loading the Core ML graph
/// (measured 358 ms, against 3 ms for every query after it), and a cold disk
/// could make that much worse. The point is not to be tight, it's that a
/// wedged helper must not hang the search box forever — a pipe read has no
/// timeout of its own, so without this there is no way back.
const QUERY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

impl TextEncoder {
    /// None when the model isn't installed or its tokenizer won't parse. The
    /// helper process itself is not started until the first query.
    pub fn new(helper: &Path, model: &Path) -> Option<Self> {
        let tokenizer = tokenizers::Tokenizer::from_file(model.join("tokenizer.json")).ok()?;
        Some(Self {
            helper: helper.to_path_buf(),
            model: model.to_path_buf(),
            tokenizer,
            session: std::sync::Mutex::new(None),
        })
    }

    /// Encode one query. Retries once on a fresh process, because the most
    /// likely failure is a helper that exited since the last query.
    pub fn encode(&self, text: &str) -> Option<Vec<f32>> {
        let ids = self.token_ids(text)?;
        let line = serde_json::to_string(&ids).ok()?;
        let mut guard = self.session.lock().ok()?;
        for attempt in 0..2 {
            if guard.is_none() {
                *guard = self.spawn();
            }
            let s = guard.as_mut()?;
            match s.round_trip(&line) {
                Some(v) => return Some(v),
                None => {
                    // Don't leave a half-spoken-to process behind.
                    if let Some(dead) = guard.take() {
                        dead.terminate();
                    }
                    if attempt == 1 {
                        return None;
                    }
                }
            }
        }
        None
    }

    /// Fixed-length token ids, as clip.swift's graph expects.
    ///
    /// SigLIP tokenises with a SentencePiece Unigram model whose normalizer
    /// includes a precompiled charsmap, so this uses the tokenizer that shipped
    /// with the weights rather than reimplementing it.
    fn token_ids(&self, text: &str) -> Option<Vec<i64>> {
        let enc = self.tokenizer.encode(text, true).ok()?;
        let mut ids: Vec<i64> = enc.get_ids().iter().map(|&i| i as i64).collect();
        // Pad with 0 / truncate: the graph takes exactly TEXT_TOKENS, and
        // SigLIP was trained on sequences padded to that length, so a shorter
        // one is off-distribution rather than merely shorter.
        ids.resize(TEXT_TOKENS, 0);
        Some(ids)
    }

    fn spawn(&self) -> Option<Session> {
        let mut child = Command::new(&self.helper)
            .arg("--embed-text")
            .env("TROVE_CLIP_MODEL", &self.model)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdin = child.stdin.take()?;
        let out = BufReader::new(child.stdout.take()?);
        Some(Session {
            child: std::sync::Arc::new(std::sync::Mutex::new(child)),
            stdin,
            out,
        })
    }
}

impl Drop for TextEncoder {
    fn drop(&mut self) {
        if let Ok(mut g) = self.session.lock() {
            if let Some(s) = g.take() {
                s.terminate();
            }
        }
    }
}

impl Session {
    /// Kill and reap, so a helper never outlives the encoder that spawned it.
    fn terminate(self) {
        if let Ok(mut c) = self.child.lock() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    /// One line in, one line out. None means this process is no longer usable.
    fn round_trip(&mut self, line: &str) -> Option<Vec<f32>> {
        writeln!(self.stdin, "{line}").ok()?;
        self.stdin.flush().ok()?;

        // Kill the helper if it doesn't answer in time. Reading a pipe can't
        // time out, so the only way to break out of a hung read is to close the
        // far end — and this thread is the one that's stuck, hence the watchdog.
        let (done, waiting) = std::sync::mpsc::channel::<()>();
        let child = std::sync::Arc::clone(&self.child);
        std::thread::spawn(move || {
            if waiting.recv_timeout(QUERY_TIMEOUT).is_err() {
                if let Ok(mut c) = child.lock() {
                    let _ = c.kill();
                }
            }
        });

        let mut reply = String::new();
        // 0 bytes is EOF: the helper exited, or the watchdog just killed it.
        let read = self.out.read_line(&mut reply);
        let _ = done.send(());
        if read.ok()? == 0 {
            return None;
        }
        decode_reply(&reply)
    }
}

/// Pull the embedding out of one `--embed-text` reply line and normalise it.
fn decode_reply(line: &str) -> Option<Vec<f32>> {
    #[derive(serde::Deserialize)]
    struct Reply {
        embedding: Option<String>,
    }
    let reply: Reply = serde_json::from_str(line.trim()).ok()?;
    let raw = base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        reply.embedding?.as_bytes(),
    )
    .ok()?;
    if raw.len() != DIM * 4 {
        return None;
    }
    let mut v: Vec<f32> = raw
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    // Normalise for the same reason store() does: the scores have to be
    // comparable against the floor.
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in &mut v {
            *x /= norm;
        }
    }
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(seed: u64) -> Vec<f32> {
        // Cheap deterministic pseudo-random unit vector.
        let mut s = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let mut v: Vec<f32> = (0..DIM)
            .map(|_| {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                ((s >> 33) as f32 / (1u64 << 31) as f32) - 0.5
            })
            .collect();
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        for x in &mut v {
            *x /= n;
        }
        v
    }

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE assets(id INTEGER PRIMARY KEY, kind TEXT NOT NULL);
             CREATE TABLE asset_embeddings(asset_id INTEGER PRIMARY KEY, model TEXT NOT NULL,
                dim INTEGER NOT NULL, vec BLOB NOT NULL);",
        )
        .unwrap();
        c
    }

    /// f16 is the storage format, so the round trip has to preserve direction
    /// well enough that ranking is unaffected.
    #[test]
    fn f16_round_trip_keeps_the_direction() {
        let v = unit(1);
        let back = from_bytes(&to_bytes(&v)).expect("round trip");
        let dot: f32 = v.iter().zip(&back).map(|(a, b)| a * b).sum();
        assert!(dot > 0.9999, "f16 round trip lost direction: cosine {dot}");
        let norm: f32 = back.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-3, "not unit length: {norm}");
    }

    /// Whatever the encoder hands over, what gets stored is unit length —
    /// otherwise scores from different photos aren't comparable.
    #[test]
    fn storing_normalises() {
        let mut v = unit(2);
        for x in &mut v {
            *x *= 7.5; // encoder drift, exaggerated
        }
        let back = from_bytes(&to_bytes(&v)).unwrap();
        let norm: f32 = back.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-3, "expected unit length, got {norm}");
    }

    /// A blob that isn't our shape is ignored rather than misread.
    #[test]
    fn wrong_sized_blobs_are_refused() {
        assert!(from_bytes(&[0u8; 10]).is_none());
        assert!(from_bytes(&[]).is_none());
        assert!(from_bytes(&vec![0u8; DIM * 2 - 2]).is_none());
        assert!(from_bytes(&vec![0u8; DIM * 2]).is_some());
    }

    /// A vector `w` of the way from `target` towards `other`, something the
    /// library holds that is not quite what was asked for. Stored vectors are
    /// normalised, so w=0.3 scores ~0.92 against the target and w=0.6 ~0.54.
    fn blend(target: &[f32], other: &[f32], w: f32) -> Vec<f32> {
        target
            .iter()
            .zip(other)
            .map(|(a, b)| a * (1.0 - w) + b * w)
            .collect()
    }

    #[test]
    fn search_ranks_by_similarity_and_respects_the_floor() {
        let mut conn = db();
        let target = unit(10);
        let other = unit(11);
        conn.execute(
            "INSERT INTO assets(id,kind) VALUES(1,'image'),(2,'image'),(3,'image')",
            [],
        )
        .unwrap();
        {
            let tx = conn.transaction().unwrap();
            store(&tx, 1, &other).unwrap();
            store(&tx, 2, &target).unwrap();
            store(&tx, 3, &blend(&target, &other, 0.3)).unwrap();
            tx.commit().unwrap();
        }
        let hits = search(&conn, &target, -1.0, 10, None);
        assert_eq!(hits[0].0, 2, "exact match should rank first");
        assert_eq!(hits[1].0, 3, "the near-miss should come second");
        assert!(hits[0].1 > 0.999, "self-similarity should be ~1: {}", hits[0].1);

        // The floor is what keeps "a beach" from returning the whole library.
        let strict = search(&conn, &target, 0.95, 10, None);
        assert_eq!(strict.len(), 1, "only the exact match clears a 0.95 floor");
        assert_eq!(strict[0].0, 2);
    }

    /// What clears the floor is not automatically an answer: a hit far below
    /// this query's own best match is the nearest thing left over, not another
    /// photo of what was asked for.
    #[test]
    fn the_tail_far_below_the_best_match_is_dropped() {
        let mut conn = db();
        let target = unit(10);
        let other = unit(11);
        conn.execute(
            "INSERT INTO assets(id,kind) VALUES(1,'image'),(2,'image'),(3,'image')",
            [],
        )
        .unwrap();
        {
            let tx = conn.transaction().unwrap();
            store(&tx, 1, &blend(&target, &other, 0.05)).unwrap();
            store(&tx, 2, &target).unwrap();
            store(&tx, 3, &blend(&target, &other, 0.6)).unwrap();
            tx.commit().unwrap();
        }
        // Asked with no floor at all, and the straggler is still the third
        // nearest vector in the library. It goes anyway.
        let hits = search(&conn, &target, -1.0, 10, None);
        assert_eq!(hits.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [2, 1]);

        // The cut is relative, so a list that decays slowly keeps all of it.
        let mut conn = db();
        conn.execute(
            "INSERT INTO assets(id,kind) VALUES(1,'image'),(2,'image'),(3,'image')",
            [],
        )
        .unwrap();
        {
            let tx = conn.transaction().unwrap();
            store(&tx, 1, &blend(&target, &other, 0.05)).unwrap();
            store(&tx, 2, &blend(&target, &other, 0.1)).unwrap();
            store(&tx, 3, &blend(&target, &other, 0.2)).unwrap();
            tx.commit().unwrap();
        }
        assert_eq!(search(&conn, &target, -1.0, 10, None).len(), 3);
    }

    /// Ranking inside a constrained set: the nearest photo in the library is
    /// not the answer when the query also said where it was taken.
    #[test]
    fn search_can_be_restricted_to_candidates() {
        let mut conn = db();
        let target = unit(10);
        let other = unit(11);
        conn.execute("INSERT INTO assets(id,kind) VALUES(1,'image'),(2,'image')", []).unwrap();
        {
            let tx = conn.transaction().unwrap();
            store(&tx, 1, &other).unwrap();
            store(&tx, 2, &target).unwrap();
            tx.commit().unwrap();
        }
        let only_one: std::collections::HashSet<i64> = [1].into_iter().collect();
        let hits = search(&conn, &target, -1.0, 10, Some(&only_one));
        assert_eq!(hits.len(), 1, "the excluded best match must not come back");
        assert_eq!(hits[0].0, 1);

        // Constraints that matched nothing: there is nothing to rank.
        let none: std::collections::HashSet<i64> = std::collections::HashSet::new();
        assert!(search(&conn, &target, -1.0, 10, Some(&none)).is_empty());
    }

    /// A stored vector from another model must never be compared against this
    /// model's query: the two spaces are unrelated.
    #[test]
    fn vectors_from_another_model_are_not_searched() {
        let conn = db();
        conn.execute("INSERT INTO assets(id,kind) VALUES(1,'image')", []).unwrap();
        conn.execute(
            "INSERT INTO asset_embeddings(asset_id,model,dim,vec) VALUES(1,'some-other-model',?1,?2)",
            rusqlite::params![DIM as i64, to_bytes(&unit(5))],
        )
        .unwrap();
        assert!(search(&conn, &unit(5), -1.0, 10, None).is_empty());
        assert_eq!(coverage(&conn), (0, 1), "a foreign vector is not coverage");
    }

    #[test]
    fn a_missing_model_is_not_installed() {
        let dir = std::env::temp_dir().join(format!("trove_embed_none_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        assert!(!installed(&dir));
        // A half-finished download must not count as ready either.
        let m = model_dir(&dir);
        std::fs::create_dir_all(&m).unwrap();
        std::fs::write(m.join("tokenizer.json"), "{}").unwrap();
        assert!(!installed(&dir), "partial download must not look installed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_truncated_package_does_not_look_installed() {
        let dir = std::env::temp_dir().join(format!("trove_embed_part_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let m = model_dir(&dir);
        std::fs::create_dir_all(m.join("SiglipImage.mlpackage/Data")).unwrap();
        std::fs::create_dir_all(m.join("SiglipText.mlpackage")).unwrap();
        std::fs::write(m.join("tokenizer.json"), vec![0u8; 400]).unwrap();
        std::fs::write(m.join("SiglipText.mlpackage/w.bin"), vec![0u8; 500]).unwrap();
        // The weights file stops a long way short of its recorded size — what an
        // interrupted download leaves behind. Every path exists, so the old
        // existence check passed this.
        std::fs::write(m.join("SiglipImage.mlpackage/Data/w.bin"), vec![0u8; 10]).unwrap();
        std::fs::write(
            m.join("manifest.json"),
            r#"{"sizes_bytes":{"SiglipImage.mlpackage":1000,
                "SiglipText.mlpackage":500,"tokenizer.json":400}}"#,
        )
        .unwrap();
        assert!(PARTS.iter().all(|f| m.join(f).exists()), "all parts present");
        assert!(!installed(&dir), "a short package is not an installed model");

        // Finish the download and it counts, sizes being met rather than exact.
        std::fs::write(m.join("SiglipImage.mlpackage/Data/w.bin"), vec![0u8; 1200]).unwrap();
        assert!(installed(&dir));

        // No manifest at all: fall back to existence rather than refuse to run.
        std::fs::remove_file(m.join("manifest.json")).unwrap();
        assert!(installed(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// End-to-end check against a real library, on real photographs.
///
/// Ignored by default: it needs the ~405 MB model installed, a built
/// `bin/vision-helper`, and a folder of actual photos. Everything else in this
/// file tests the storage and ranking arithmetic on synthetic vectors, which
/// cannot catch the failures that matter here — a preprocessing change that
/// quietly rotates every embedding, or f16 storage losing a direction. Those
/// only show up as worse retrieval on real images.
///
/// Reads a JSON array of absolute image paths from `TROVE_EMBED_PATHS` and a
/// JSON array of queries from `TROVE_EMBED_QUERIES`, and writes the rankings
/// plus the query vectors to `TROVE_EMBED_OUT` for comparison against a
/// reference implementation.
///
///     cargo test --bin trove -- --ignored --nocapture embeds_a_real_library
#[cfg(test)]
mod real_library {
    use super::*;

    fn env_json<T: serde::de::DeserializeOwned>(key: &str) -> Option<T> {
        let path = std::env::var(key).ok()?;
        serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
    }

    #[test]
    #[ignore = "needs the CLIP model, the Vision helper and real photos"]
    fn embeds_a_real_library() {
        let Some(paths): Option<Vec<String>> = env_json("TROVE_EMBED_PATHS") else {
            panic!("set TROVE_EMBED_PATHS to a JSON array of image paths");
        };
        let queries: Vec<String> = env_json("TROVE_EMBED_QUERIES").unwrap_or_else(|| {
            ["a sunset", "a dog", "food on a plate", "a city at night"]
                .iter()
                .map(|s| s.to_string())
                .collect()
        });
        let helper = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("bin/vision-helper");
        assert!(helper.exists(), "build the helper first: {helper:?}");
        // `TROVE_CLIP_MODEL` lets this run against a model anywhere, so checking
        // the pipeline doesn't require installing 776 MB into the user's
        // Application Support directory.
        let model = match std::env::var("TROVE_CLIP_MODEL") {
            Ok(d) => PathBuf::from(d),
            Err(_) => {
                let app_data = dirs_app_data();
                assert!(installed(&app_data), "no model in {app_data:?}");
                model_dir(&app_data)
            }
        };
        assert!(model.join("tokenizer.json").exists(), "no model at {model:?}");

        // --- image side: through the same helper call the indexer makes.
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE assets (id INTEGER PRIMARY KEY, path TEXT, kind TEXT);
             CREATE TABLE asset_embeddings (
                asset_id INTEGER PRIMARY KEY, model TEXT NOT NULL,
                dim INTEGER NOT NULL, vec BLOB NOT NULL);",
        )
        .unwrap();
        let t0 = std::time::Instant::now();
        let results = crate::vision::run_batch(&helper, &paths, false, Some(&model));
        let elapsed = t0.elapsed();

        let tx = conn.transaction().unwrap();
        let mut stored = 0usize;
        for (i, p) in paths.iter().enumerate() {
            let id = i as i64 + 1;
            tx.execute(
                "INSERT INTO assets(id,path,kind) VALUES(?1,?2,'image')",
                rusqlite::params![id, p],
            )
            .unwrap();
            if let Some(v) = results.get(p).and_then(|d| d.embedding.as_ref()) {
                assert_eq!(v.len(), DIM, "{p} came back the wrong width");
                store(&tx, id, v).unwrap();
                stored += 1;
            }
        }
        tx.commit().unwrap();
        println!(
            "embedded {stored}/{} images in {:.1?} ({:.0} ms each)",
            paths.len(),
            elapsed,
            elapsed.as_secs_f64() * 1000.0 / paths.len() as f64
        );
        assert_eq!(stored, paths.len(), "every readable image gets a vector");
        assert_eq!(coverage(&conn), (stored as i64, paths.len() as i64));

        // --- query side: one helper process for every query.
        let enc = TextEncoder::new(&helper, &model).expect("tokenizer loads");
        let mut report = serde_json::Map::new();
        for q in &queries {
            let v = enc.encode(q).expect("query encodes");
            assert_eq!(v.len(), DIM);
            // Same text, same vector: a process reused across queries must not
            // carry state from the last one.
            assert_eq!(enc.encode(q).unwrap(), v, "encoding is not deterministic");

            let hits = search(&conn, &v, MATCH_FLOOR, 10, None);
            let mut last = f32::INFINITY;
            for (_, s) in &hits {
                assert!(*s <= last, "search returned out of order");
                assert!(*s >= MATCH_FLOOR, "a hit below the floor got through");
                last = *s;
            }
            println!("\n{q:?} -> {} hits above {MATCH_FLOOR}", hits.len());
            for (id, s) in hits.iter().take(5) {
                let p: String = conn
                    .query_row("SELECT path FROM assets WHERE id=?1", [id], |r| r.get(0))
                    .unwrap();
                let name = p.rsplit('/').next().unwrap_or(&p).to_string();
                println!("   {s:.4}  {name}");
            }
            report.insert(
                q.clone(),
                serde_json::json!({
                    "vector": v,
                    "hits": hits.iter().map(|(id, s)| {
                        let p: String = conn
                            .query_row("SELECT path FROM assets WHERE id=?1", [id], |r| r.get(0))
                            .unwrap();
                        serde_json::json!([p, s])
                    }).collect::<Vec<_>>(),
                }),
            );
        }
        if let Ok(out) = std::env::var("TROVE_EMBED_OUT") {
            std::fs::write(out, serde_json::to_string(&report).unwrap()).unwrap();
        }
    }

    /// Does the brute-force scan stay interactive at a large library's scale?
    ///
    /// `search` reads every stored vector on every query, which is a deliberate
    /// choice over an in-memory matrix or a vector index — but it is only the
    /// right choice if it is fast enough, and that was an assumption until this
    /// measured it. Synthetic vectors: the arithmetic and the bytes read are
    /// identical to real ones, and only the timing is under test.
    ///
    /// Measured on an M-series Mac, 50,000 vectors (76.8 MB of blobs):
    /// **35 ms release, 1,423 ms debug**. A 40× gap, because the inner loop is
    /// 38 million f16-to-f32 conversions and multiplies and that is precisely
    /// what an unoptimised build ruins. Release is what ships and 35 ms is well
    /// inside interactive; but `tauri dev` builds debug, so semantic search
    /// over a large library will feel sluggish in development and that is the
    /// build profile, not the design.
    ///
    ///     cargo test --release --bin trove -- --ignored --nocapture fifty_thousand
    #[test]
    #[ignore = "takes a few seconds and only reports a timing"]
    fn search_stays_interactive_at_fifty_thousand() {
        let n = std::env::var("TROVE_BENCH_N")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(50_000usize);
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE asset_embeddings (
                asset_id INTEGER PRIMARY KEY, model TEXT NOT NULL,
                dim INTEGER NOT NULL, vec BLOB NOT NULL);",
        )
        .unwrap();
        // A cheap deterministic spread; the distribution doesn't affect timing.
        let mut seed = 0x9E3779B97F4A7C15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f32 / 8_388_608.0 - 1.0
        };
        let tx = conn.transaction().unwrap();
        for id in 1..=n as i64 {
            let v: Vec<f32> = (0..DIM).map(|_| next()).collect();
            store(&tx, id, &v).unwrap();
        }
        tx.commit().unwrap();

        let q: Vec<f32> = (0..DIM).map(|_| next()).collect();
        let q = from_bytes(&to_bytes(&q)).unwrap();
        // One warm pass, then measure: the first query pays for SQLite's page
        // cache, and a user's first search pays that too but only once.
        let _ = search(&conn, &q, -1.0, 50, None);
        let t0 = std::time::Instant::now();
        let hits = search(&conn, &q, -1.0, 50, None);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(hits.len(), 50);
        let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
        println!(
            "{n} vectors scanned in {ms:.1} ms ({:.1} MB of blobs, {profile} build)",
            (n * DIM * 2) as f64 / 1e6
        );
        // Budget by profile: the same code is 40x slower unoptimised, and
        // asserting the release figure in a debug run only teaches people to
        // ignore the test.
        let budget = if cfg!(debug_assertions) { 4_000.0 } else { 200.0 };
        assert!(ms < budget, "{profile} search over {n} vectors took {ms:.0} ms");
    }

    fn dirs_app_data() -> PathBuf {
        PathBuf::from(std::env::var("HOME").unwrap())
            .join("Library/Application Support/com.trove.app")
    }
}
