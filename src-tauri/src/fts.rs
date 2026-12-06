//! Full-text search over everything Trove knows about an asset.
//!
//! Search used to be a single `LIKE '%q%'` over `name` and `ocr`, which meant
//! the scene labels, people names, places and cameras the indexer works hard to
//! collect were unreachable from the search box — and that `cat` matched
//! "location". This module puts all of it in one FTS5 table, ranked.
//!
//! **Why the table stores its own copy of the text.** FTS5 can read from an
//! external content table instead (`content='…'`), which saves the copy. Trove's
//! text is spread over four tables, so that content source has to be a view with
//! correlated subqueries — and FTS5 then re-runs those per row. Measured on
//! 50,000 rows: 6.7 s to populate the external-content form versus **0.14 s** for
//! a self-contained one built from a single set-based join, because the join
//! aggregates labels and people once instead of 50,000 times. The copy costs
//! ~4.5 MB per 50,000 assets (far less than one day of thumbnails) and makes
//! `snippet()` cheap, since the text is right there. Easy trade.

use rusqlite::Connection;

/// Bump when the FTS schema or the text fed into it changes; `ensure_schema`
/// then drops and recreates the table, and the next index pass refills it.
const FTS_VER: i64 = 1;

/// BM25 column weights, in the table's column order:
/// `name, ocr, labels, people, place, camera`.
///
/// A filename hit should beat a stray word buried in a 2,000-character OCR dump,
/// and a person's name should beat a camera model. OCR sits at 1.0 as the
/// baseline precisely because it is the longest and noisiest field.
const WEIGHTS: &str = "10.0, 1.0, 5.0, 8.0, 6.0, 2.0";

/// Zero-based index of the `ocr` column — the one worth showing a snippet of.
const OCR_COL: i64 = 1;

/// Snippet delimiters. Control characters, so they can't collide with anything
/// the OCR pass could plausibly have read off a photo; the UI splits on them to
/// highlight the match.
pub const MARK_OPEN: char = '\u{1}';
pub const MARK_CLOSE: char = '\u{2}';

/// Create the FTS table, recreating it if `FTS_VER` moved on, and fill it if
/// the folder is already indexed — otherwise search would quietly fall back to
/// the old substring behaviour until the next index pass happened to run.
pub fn ensure_schema(conn: &mut Connection) -> rusqlite::Result<()> {
    let stored: i64 = conn
        .query_row("SELECT v FROM meta WHERE k='fts_ver'", [], |r| {
            r.get::<_, String>(0)
        })
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    if stored != FTS_VER {
        conn.execute_batch("DROP TABLE IF EXISTS assets_fts")?;
    }
    conn.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS assets_fts USING fts5(
            name, ocr, labels, people, place, camera,
            tokenize='unicode61 remove_diacritics 2'
         );",
    )?;
    if stored != FTS_VER {
        conn.execute(
            "INSERT INTO meta(k,v) VALUES('fts_ver',?1)
             ON CONFLICT(k) DO UPDATE SET v=excluded.v",
            [FTS_VER.to_string()],
        )?;
    }
    // An index built before this table existed (or by an older FTS_VER) leaves
    // it empty against a populated `assets`. Measured at 0.085 s for a real
    // 340-asset library, so just do it here rather than make the user rescan.
    let empty: bool =
        conn.query_row("SELECT NOT EXISTS(SELECT 1 FROM assets_fts)", [], |r| r.get(0))?;
    let indexed: bool =
        conn.query_row("SELECT EXISTS(SELECT 1 FROM assets)", [], |r| r.get(0))?;
    if empty && indexed {
        rebuild(conn)?;
    }
    Ok(())
}

/// The one SELECT that assembles an asset's searchable text. Used whole for a
/// rebuild and with a `WHERE` for a single row.
const TEXT_SELECT: &str = "SELECT a.id, a.name, COALESCE(a.ocr,''),
            COALESCE(l.labels,''), COALESCE(pp.people,''),
            TRIM(COALESCE(a.place_city,'') || ' ' || COALESCE(a.place_country,'')),
            COALESCE(a.camera,'')
     FROM assets a
     LEFT JOIN (
        SELECT asset_id, GROUP_CONCAT(label, ' ') AS labels
        FROM asset_labels GROUP BY asset_id
     ) l ON l.asset_id = a.id
     LEFT JOIN (
        SELECT f.asset_id, GROUP_CONCAT(DISTINCT p.name) AS people
        FROM faces f JOIN people p ON p.cluster_id = f.cluster_id
        WHERE p.name IS NOT NULL AND p.name <> ''
        GROUP BY f.asset_id
     ) pp ON pp.asset_id = a.id";

const FTS_COLS: &str = "assets_fts(rowid, name, ocr, labels, people, place, camera)";

/// Repopulate the whole index from `assets` and its analysis tables. Cheap
/// enough (~0.14 s per 50,000 rows) to just run after the index and Vision
/// passes rather than maintain incrementally from four tables.
pub fn rebuild(conn: &mut Connection) -> rusqlite::Result<()> {
    let tx = crate::db::write_tx(conn)?;
    tx.execute("DELETE FROM assets_fts", [])?;
    tx.execute(&format!("INSERT INTO {FTS_COLS} {TEXT_SELECT}"), [])?;
    tx.commit()?;
    // Merges the b-tree segments left by a bulk insert into one, so the first
    // searches afterwards don't pay for it.
    let _ = conn.execute("INSERT INTO assets_fts(assets_fts) VALUES('optimize')", []);
    Ok(())
}

/// Refresh one asset's row — for a rename, where a rebuild would be absurd.
pub fn update_asset(tx: &rusqlite::Transaction, id: i64) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM assets_fts WHERE rowid = ?1", [id])?;
    tx.execute(
        &format!("INSERT INTO {FTS_COLS} {TEXT_SELECT} WHERE a.id = ?1"),
        [id],
    )?;
    Ok(())
}

/// Refresh every asset a face cluster appears in — for naming or merging a
/// person, where only the `people` column changed. Targeted rather than a full
/// rebuild because this runs on the UI's connection while the user waits.
pub fn update_cluster(conn: &mut Connection, cluster_id: i64) -> rusqlite::Result<()> {
    const MEMBERS: &str = "SELECT asset_id FROM faces WHERE cluster_id = ?1";
    let tx = crate::db::write_tx(conn)?;
    tx.execute(
        &format!("DELETE FROM assets_fts WHERE rowid IN ({MEMBERS})"),
        [cluster_id],
    )?;
    tx.execute(
        &format!("INSERT INTO {FTS_COLS} {TEXT_SELECT} WHERE a.id IN ({MEMBERS})"),
        [cluster_id],
    )?;
    tx.commit()
}

/// Drop one asset's row (deleted file).
pub fn remove_asset(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM assets_fts WHERE rowid = ?1", [id])?;
    Ok(())
}

/// Turn whatever the user typed into a safe FTS5 `MATCH` expression, or `None`
/// if there's nothing searchable in it.
///
/// Everything the user types is data, never query syntax: the input is split on
/// non-alphanumeric characters — the same boundaries the `unicode61` tokenizer
/// used when indexing — and each piece is emitted as a quoted phrase. So `AND`,
/// `NEAR`, `*`, `-`, `"` and `:` can't change the shape of the query, and
/// `IMG_1240.HEIC` becomes three terms that match the three tokens actually
/// stored for that filename rather than one term that matches nothing.
///
/// The last term gets a `*` so search works while you're still typing.
/// Diacritics need no handling here: FTS5 runs the query through the same
/// tokenizer, which was configured to fold them.
pub fn match_query(input: &str) -> Option<String> {
    Some(join(&terms(input)?, "AND"))
}

/// The same terms, but any one of them is enough — ranked, so a photo matching
/// three of them still comes first.
///
/// This is what a sentence needs. "in front of the Atlassian logo" ANDed
/// together asks for a photo whose indexed text contains every one of those
/// words and finds nothing; ORed, the photo with "Atlassian" read off the wall
/// comes top, which is the answer. Used as the fallback when the stricter form
/// finds nothing.
pub fn match_any(input: &str) -> Option<String> {
    let t = terms(input)?;
    (t.len() > 1).then(|| join(&t, "OR"))
}

/// Function words. They are indexed (the tokenizer keeps everything), so
/// leaving them in an `AND` query means a photo has to contain "the" to match,
/// and in an `OR` query they drag in the whole library. Dropped unless the
/// query is nothing but them, in which case they are all there is to search for.
const STOP: &[&str] = &[
    "a", "an", "the", "and", "or", "of", "in", "on", "at", "to", "for", "from", "with", "by",
    "is", "are", "was", "were", "be", "it", "its", "this", "that", "these", "those", "my", "me",
    "i", "we", "our", "there", "here", "near", "into", "onto", "over", "as",
];

/// Split the way the `unicode61` tokenizer did when indexing, so each term
/// matches tokens that are actually stored.
fn terms(input: &str) -> Option<Vec<String>> {
    let all: Vec<String> = input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .collect();
    if all.is_empty() {
        return None;
    }
    let kept: Vec<String> = all
        .iter()
        .filter(|t| !STOP.contains(&t.to_lowercase().as_str()))
        .cloned()
        .collect();
    Some(if kept.is_empty() { all } else { kept })
}

/// Quote every term as a phrase and join them, so nothing the user typed can
/// act as FTS5 syntax. The last term gets a `*` for search-as-you-type.
fn join(terms: &[String], op: &str) -> String {
    let last = terms.len() - 1;
    terms
        .iter()
        .enumerate()
        .map(|(i, t)| {
            if i == last {
                format!("\"{t}\"*")
            } else {
                format!("\"{t}\"")
            }
        })
        .collect::<Vec<_>>()
        .join(&format!(" {op} "))
}

/// The `WITH m AS (…)` clause that ranks matches and extracts a snippet.
///
/// It exposes only `fts_id`, `rank` and `snip` on purpose: `assets_fts` also has
/// `name` and `camera` columns, so a plain join would make those names ambiguous
/// in the filter conditions, which are written unqualified and shared with every
/// other browse query.
pub fn ranked_cte() -> String {
    format!(
        "WITH m AS (
            SELECT rowid AS fts_id,
                   bm25(assets_fts, {WEIGHTS}) AS rank,
                   snippet(assets_fts, {OCR_COL}, '{MARK_OPEN}', '{MARK_CLOSE}', '…', 10) AS snip
            FROM assets_fts
            WHERE assets_fts MATCH ?
         )"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_on_token_boundaries_like_the_indexer_does() {
        // One term per token actually stored for this filename.
        assert_eq!(
            match_query("IMG_1240.HEIC").unwrap(),
            "\"IMG\" AND \"1240\" AND \"HEIC\"*"
        );
    }

    #[test]
    fn user_text_can_never_become_query_syntax() {
        for raw in [
            "beach AND NOT food",
            "a\"b",
            "NEAR(x y)",
            "-beach",
            "col:value",
            "*",
        ] {
            let q = match_query(raw).unwrap_or_default();
            // Every bareword is quoted, so no FTS5 operator survives unquoted.
            for op in ['*', '-', ':', '('] {
                let outside_quotes = q
                    .split('"')
                    .step_by(2) // even segments are outside the quotes
                    .any(|seg| seg.contains(op) && op != '*');
                assert!(!outside_quotes, "{raw:?} leaked {op:?} into {q:?}");
            }
        }
    }

    #[test]
    fn nothing_searchable_is_none() {
        assert!(match_query("").is_none());
        assert!(match_query("   ").is_none());
        assert!(match_query("...---...").is_none());
    }

    #[test]
    fn last_term_is_a_prefix_so_typing_works() {
        assert_eq!(match_query("goa bea").unwrap(), "\"goa\" AND \"bea\"*");
    }

    #[test]
    fn function_words_are_dropped() {
        assert_eq!(
            match_query("in front of the Atlassian logo").unwrap(),
            "\"front\" AND \"Atlassian\" AND \"logo\"*"
        );
    }

    #[test]
    fn a_query_of_only_function_words_keeps_them() {
        assert_eq!(match_query("the").unwrap(), "\"the\"*");
    }

    #[test]
    fn any_mode_ors_the_terms_and_needs_two() {
        assert_eq!(
            match_any("in front of the Atlassian logo").unwrap(),
            "\"front\" OR \"Atlassian\" OR \"logo\"*"
        );
        assert!(match_any("beach").is_none(), "one term is already an OR of one");
    }

    // ---- End-to-end: the signals that used to be unreachable from the search
    // box, over a real database.

    fn seeded(tag: &str) -> rusqlite::Connection {
        // Per-test directory: these run in parallel inside one process, so a
        // shared file would have them stepping on each other's rows.
        let dir = std::env::temp_dir().join(format!("trove_fts_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut conn = crate::db::open(&dir.join("index.sqlite")).unwrap();
        conn.execute_batch(
            "INSERT INTO assets(id,path,name,ext,kind,size,mtime,capture_ts,year,month,day,
                                ocr,place_city,place_country,camera)
             VALUES
               (1,'/m/IMG_4821.HEIC','IMG_4821.HEIC','heic','image',1,1,100,2024,1,1,
                NULL,'Panaji','India','Apple iPhone 15 Pro'),
               (2,'/m/scan.png','scan.png','png','image',1,1,200,2024,1,2,
                'INVOICE Total Due 1,240.00 Acme Corporation',NULL,NULL,NULL),
               (3,'/m/beach.jpg','beach.jpg','jpg','image',1,1,300,2024,1,3,
                NULL,NULL,NULL,NULL);
             INSERT INTO asset_labels(asset_id,label) VALUES (1,'beach'),(1,'outdoor'),(2,'document');
             INSERT INTO people(cluster_id,name) VALUES (7,'Anita');
             INSERT INTO faces(id,asset_id,x,y,w,h,cluster_id) VALUES (1,1,0.1,0.1,0.2,0.2,7);",
        )
        .unwrap();
        rebuild(&mut conn).unwrap();
        conn
    }

    /// `(name, snippet)` for a query, ranked, the way `search_assets` runs it.
    fn search(conn: &rusqlite::Connection, q: &str) -> Vec<(String, Option<String>)> {
        let expr = match_query(q).expect("searchable query");
        let sql = format!(
            "{} SELECT name, m.snip FROM assets JOIN m ON m.fts_id = assets.id
             ORDER BY m.rank, capture_ts DESC",
            ranked_cte()
        );
        let mut stmt = conn.prepare(&sql).unwrap();
        let rows = stmt
            .query_map([expr], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?)))
            .unwrap();
        rows.map(|r| r.unwrap()).collect()
    }

    fn names(conn: &rusqlite::Connection, q: &str) -> Vec<String> {
        search(conn, q).into_iter().map(|(n, _)| n).collect()
    }

    /// The same, with `match_any`: what a sentence needs.
    fn names_any(conn: &rusqlite::Connection, q: &str) -> Vec<String> {
        let expr = match_any(q).expect("searchable query");
        let sql = format!(
            "{} SELECT name FROM assets JOIN m ON m.fts_id = assets.id
             ORDER BY m.rank, capture_ts DESC",
            ranked_cte()
        );
        let mut stmt = conn.prepare(&sql).unwrap();
        let rows = stmt.query_map([expr], |r| r.get::<_, String>(0)).unwrap();
        rows.map(|r| r.unwrap()).collect()
    }

    /// A sentence finds nothing when every word is required, and the right
    /// photo when any word will do.
    #[test]
    fn a_sentence_matches_on_any_word() {
        let conn = seeded("sentence");
        // No one photo is an Acme invoice *and* in Panaji, so requiring every
        // word finds nothing at all.
        let sentence = "the acme invoice i took in panaji";
        assert!(names(&conn, sentence).is_empty());
        // Any word will do, and the photo matching the most comes first.
        let any = names_any(&conn, sentence);
        assert_eq!(any[0], "scan.png", "{any:?}");
        assert!(any.contains(&"IMG_4821.HEIC".to_string()), "{any:?}");
    }

    #[test]
    fn finds_scene_labels_people_and_places() {
        let conn = seeded("signals");
        // A scene label: two assets, one by label and one by file name.
        assert_eq!(names(&conn, "beach"), ["beach.jpg", "IMG_4821.HEIC"]);
        // A person's name, which search could not reach at all before.
        assert_eq!(names(&conn, "anita"), ["IMG_4821.HEIC"]);
        // A place, likewise.
        assert_eq!(names(&conn, "panaji"), ["IMG_4821.HEIC"]);
        assert_eq!(names(&conn, "india"), ["IMG_4821.HEIC"]);
        // And a camera.
        assert_eq!(names(&conn, "iphone"), ["IMG_4821.HEIC"]);
    }

    #[test]
    fn a_name_hit_outranks_an_ocr_hit() {
        let conn = seeded("rank");
        // "beach" is this file's whole name, and only a label on the other.
        let ranked = names(&conn, "beach");
        assert_eq!(ranked.first().unwrap(), "beach.jpg", "got {ranked:?}");
    }

    #[test]
    fn an_ocr_hit_carries_a_marked_snippet() {
        let conn = seeded("snippet");
        let hits = search(&conn, "acme");
        assert_eq!(hits.len(), 1);
        let snip = hits[0].1.as_deref().expect("snippet for an OCR hit");
        assert!(snip.contains(MARK_OPEN), "no open mark in {snip:?}");
        assert!(snip.contains(MARK_CLOSE), "no close mark in {snip:?}");
        assert!(snip.contains("Acme"), "snippet lost the match: {snip:?}");
    }

    #[test]
    fn a_non_ocr_hit_has_no_snippet_to_show() {
        let conn = seeded("nosnippet");
        // Matched on the people column; the OCR column is empty for this row,
        // so there is nothing worth showing and main.rs filters it out.
        let (_, snip) = search(&conn, "anita").remove(0);
        assert!(
            snip.as_deref().map_or(true, |s| !s.contains(MARK_OPEN)),
            "unexpected marked snippet: {snip:?}"
        );
    }

    #[test]
    fn whole_token_matching_kills_the_substring_trap() {
        let conn = seeded("substring");
        // The old LIKE '%cat%' matched "location"; this must not.
        assert!(match_query("cat").is_some());
        assert_eq!(names(&conn, "cat"), Vec::<String>::new());
    }

    #[test]
    fn a_filename_is_searchable_by_its_parts() {
        let conn = seeded("filename");
        assert_eq!(names(&conn, "4821"), ["IMG_4821.HEIC"]);
        assert_eq!(names(&conn, "IMG_4821.HEIC"), ["IMG_4821.HEIC"]);
    }

    /// `bm25()` only works while the FTS table's own scan is the live context.
    /// If a future SQLite flattened `ranked_cte()` differently, the function
    /// would stop erroring and quietly return 0 for every row — ranking would
    /// silently collapse to "newest first" with nothing to notice. So assert a
    /// rare term still scores.
    #[test]
    fn ranking_is_live_not_silently_zero() {
        let conn = seeded("live_rank");
        let sql = format!(
            "{} SELECT m.rank FROM assets JOIN m ON m.fts_id = assets.id",
            ranked_cte()
        );
        // "acme" is in one of three documents, so its IDF is firmly positive;
        // a term in *most* documents legitimately scores ~0 under BM25.
        let rank: f64 = conn
            .query_row(&sql, [match_query("acme").unwrap()], |r| r.get(0))
            .unwrap();
        assert!(rank < -0.01, "bm25 lost its scan context and returned {rank}");
    }

    #[test]
    fn renaming_a_person_updates_their_photos() {
        let mut conn = seeded("person");
        conn.execute("UPDATE people SET name='Anita Rao' WHERE cluster_id=7", [])
            .unwrap();
        update_cluster(&mut conn, 7).unwrap();
        assert_eq!(names(&conn, "rao"), ["IMG_4821.HEIC"]);
    }
}
