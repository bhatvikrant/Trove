//! Reading a sentence as a query.
//!
//! The search box takes English, not keywords: "show me all the photos I have
//! in front of the Atlassian logo in Bangalore" has to find those photos. Three
//! different things are tangled together in a sentence like that, and each is
//! answered by a different part of the index:
//!
//! * **"in Bangalore"** is metadata. The indexer already reverse-geocoded every
//!   photo's GPS into a city and a country, so this is a `WHERE` clause — not
//!   something to ask an image encoder about, which could only ever guess from
//!   what the place looks like.
//! * **"in front of the Atlassian logo"** is what the photo looks like, and
//!   what is written in it. That goes to SigLIP and to the full-text index.
//! * **"show me all the photos I have"** is nothing at all. Left in the string
//!   it dilutes the embedding, and ANDed into a full-text query it guarantees
//!   zero hits.
//!
//! So this module splits the sentence into constraints (place, person, date,
//! camera, media kind, favourites, quoted text) and a residual phrase, and
//! hands each to the part of the index that can actually answer it.
//!
//! **Only what the library contains.** A word is read as a place or a person
//! because this folder has photos with that city, country or face name — the
//! vocabulary comes from the index, never from a built-in gazetteer. A word
//! that isn't in it stays in the phrase, where full-text search still matches
//! it against the `place` column. Being wrong about "Bangalore" therefore costs
//! a filter, not the result.
//!
//! Everything here is a guess about what someone meant, so every guess is
//! reported back to the UI as a chip the user can see (`Plan::chips`).

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone};
use rusqlite::Connection;
use serde::Serialize;

type Bind = Box<dyn rusqlite::types::ToSql>;

/// Words that carry no constraint and describe no scene: the way people address
/// a search box. Stripped from the ends of the residual phrase, so "show me all
/// the photos of the beach" leaves "beach" while "in front of the Atlassian
/// logo" keeps its "in … of … the" (they're in the middle, holding the phrase
/// together).
const FILLER: &[&str] = &[
    "show", "showing", "shows", "find", "finding", "get", "give", "display", "search", "searching",
    "look", "looking", "want", "wanted", "need", "please", "pls", "me", "us", "my", "mine", "our",
    "all", "any", "every", "some", "both", "the", "a", "an", "that", "those", "these", "which",
    "what", "where", "when", "who", "i", "we", "it", "have", "has", "had", "there", "here", "is",
    "are", "was", "were", "am", "be", "been", "do", "does", "did", "of", "to", "for", "with",
    "stuff", "things", "thing", "ones", "taken", "shot", "shots", "containing", "showed",
];

/// Media-kind words, mapped to `assets.kind`.
const KIND_WORDS: &[(&str, &str)] = &[
    ("photo", "image"),
    ("photos", "image"),
    ("photograph", "image"),
    ("photographs", "image"),
    ("picture", "image"),
    ("pictures", "image"),
    ("pic", "image"),
    ("pics", "image"),
    ("image", "image"),
    ("images", "image"),
    ("snap", "image"),
    ("snaps", "image"),
    ("video", "video"),
    ("videos", "video"),
    ("movie", "video"),
    ("movies", "video"),
    ("clip", "video"),
    ("clips", "video"),
    ("footage", "video"),
    ("pdf", "pdf"),
    ("pdfs", "pdf"),
    ("document", "pdf"),
    ("documents", "pdf"),
    ("audio", "audio"),
    ("recording", "audio"),
    ("recordings", "audio"),
];

/// Words that ask for favourites.
const FAVE_WORDS: &[&str] = &["favourite", "favourites", "favorite", "favorites", "starred", "loved"];

/// Words that ask for the Screenshots collection.
const SHOT_WORDS: &[&str] = &["screenshot", "screenshots", "screengrab", "screengrabs"];

/// Prepositions that introduce a place, a date or a camera. Swallowed with the
/// thing they introduce so they don't end up in the phrase.
const PREPS: &[&str] = &["in", "at", "near", "around", "from", "on", "during", "over", "by", "inside", "within"];

/// A constraint the planner read out of the query, for the UI to show. The user
/// can see every guess this module made, and clear the search if one is wrong.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Chip {
    /// date | place | person | camera | media | favourite | text
    pub kind: String,
    pub label: String,
}

fn chip(kind: &str, label: impl Into<String>) -> Chip {
    Chip { kind: kind.to_string(), label: label.into() }
}

/// What this library contains, so the planner can only recognise places and
/// people that are actually in it.
pub struct Vocab {
    /// (normalised form, canonical value as stored in the index).
    cities: Vec<(String, String)>,
    countries: Vec<(String, String)>,
    people: Vec<(String, String)>,
    cameras: Vec<(String, String)>,
}

impl Vocab {
    /// Four small `DISTINCT` reads, all index-backed. Loaded per search rather
    /// than cached: it is dominated by the SigLIP round trip next door, and a
    /// cache would have to be invalidated by naming a person, geocoding a
    /// photo, or opening another folder.
    pub fn load(conn: &Connection) -> Self {
        let col = |sql: &str| -> Vec<(String, String)> {
            let mut out = Vec::new();
            if let Ok(mut stmt) = conn.prepare(sql) {
                if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                    for v in rows.flatten() {
                        let n = normalise(&v);
                        if !n.is_empty() {
                            out.push((n, v));
                        }
                    }
                }
            }
            out
        };
        let mut people = col(
            "SELECT DISTINCT name FROM people WHERE name IS NOT NULL AND TRIM(name) <> ''",
        );
        // A first name on its own is how people search ("photos with asha"), but
        // only when it picks out one person in this library.
        let mut firsts: std::collections::HashMap<String, Option<String>> =
            std::collections::HashMap::new();
        for (n, full) in &people {
            if let Some(first) = n.split(' ').next() {
                if first != n.as_str() {
                    firsts
                        .entry(first.to_string())
                        .and_modify(|e| *e = None) // two people share it: ambiguous
                        .or_insert_with(|| Some(full.clone()));
                }
            }
        }
        for (first, full) in firsts {
            if let Some(full) = full {
                people.push((first, full));
            }
        }
        Self {
            cities: col(
                "SELECT DISTINCT place_city FROM assets WHERE place_city IS NOT NULL AND place_city <> ''",
            ),
            countries: col(
                "SELECT DISTINCT place_country FROM assets WHERE place_country IS NOT NULL AND place_country <> ''",
            ),
            cameras: col(
                "SELECT DISTINCT camera FROM assets WHERE camera IS NOT NULL AND camera <> ''",
            ),
            people,
        }
    }
}

/// A query, split into the parts different halves of the index can answer.
#[derive(Debug, Default)]
pub struct Plan {
    /// What's left to match on content: fed to SigLIP and to full-text search.
    /// Empty when the whole query was constraints ("videos in Goa last summer").
    pub phrase: String,
    pub cities: Vec<String>,
    pub countries: Vec<String>,
    pub people: Vec<String>,
    pub cameras: Vec<String>,
    pub kinds: Vec<String>,
    pub collection: Option<String>,
    pub favorite: bool,
    /// Inclusive lower bound, unix seconds.
    pub start: Option<i64>,
    /// Exclusive upper bound, unix seconds.
    pub end: Option<i64>,
    /// Quoted phrases: matched literally against the file name and the text in
    /// the photo, because quoting something is asking for exactly it.
    pub texts: Vec<String>,
    pub chips: Vec<Chip>,
}

impl Plan {
    /// Did anything become a constraint? When nothing did and there's no phrase
    /// either, the caller should search the raw string instead — the sentence
    /// was all filler, and a search for nothing should not return everything.
    pub fn is_filtered(&self) -> bool {
        !self.cities.is_empty()
            || !self.countries.is_empty()
            || !self.people.is_empty()
            || !self.cameras.is_empty()
            || !self.kinds.is_empty()
            || self.collection.is_some()
            || self.favorite
            || self.start.is_some()
            || self.end.is_some()
            || !self.texts.is_empty()
    }

    /// SQL conditions for everything the planner recognised, ANDed together and
    /// ANDed with whatever filter the UI already had.
    pub fn conditions(&self, conds: &mut Vec<String>, binds: &mut Vec<Bind>) {
        let in_clause = |col: &str, vals: &[String], conds: &mut Vec<String>, binds: &mut Vec<Bind>| {
            if !vals.is_empty() {
                let ph = std::iter::repeat_n("?", vals.len()).collect::<Vec<_>>().join(",");
                conds.push(format!("{col} IN ({ph})"));
                for v in vals {
                    binds.push(Box::new(v.clone()));
                }
            }
        };
        in_clause("place_city", &self.cities, conds, binds);
        in_clause("place_country", &self.countries, conds, binds);
        in_clause("camera", &self.cameras, conds, binds);
        in_clause("kind", &self.kinds, conds, binds);
        if !self.people.is_empty() {
            let ph = std::iter::repeat_n("?", self.people.len()).collect::<Vec<_>>().join(",");
            conds.push(format!(
                "id IN (SELECT f.asset_id FROM faces f JOIN people p ON p.cluster_id = f.cluster_id \
                 WHERE p.name IN ({ph}))"
            ));
            for p in &self.people {
                binds.push(Box::new(p.clone()));
            }
        }
        if self.favorite {
            conds.push("favorite = 1".into());
        }
        if let Some(c) = self.collection.as_deref() {
            crate::library::collection_condition(c, conds, binds);
        }
        if let Some(lo) = self.start {
            conds.push("capture_ts >= ?".into());
            binds.push(Box::new(lo));
        }
        if let Some(hi) = self.end {
            conds.push("capture_ts < ?".into());
            binds.push(Box::new(hi));
        }
        for t in &self.texts {
            let like = format!("%{}%", t.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
            conds.push("(name LIKE ? ESCAPE '\\' OR ocr LIKE ? ESCAPE '\\')".into());
            binds.push(Box::new(like.clone()));
            binds.push(Box::new(like));
        }
    }
}

/// Lowercase, and reduce anything that isn't a letter or digit to a single
/// space — the same boundaries the FTS tokenizer uses, so "iPhone 15 Pro" and
/// "iphone-15-pro" are one thing.
fn normalise(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.trim().to_string()
}

/// One word of the query: what the user typed, its normalised form, and whether
/// some constraint has claimed it.
#[derive(Debug)]
struct Tok {
    raw: String,
    low: String,
    used: bool,
}

fn tokenize(s: &str) -> Vec<Tok> {
    s.split_whitespace()
        .map(|w| {
            let raw = w
                .trim_matches(|c: char| !c.is_alphanumeric() && c != '#' && c != '\'')
                .to_string();
            Tok { low: normalise(&raw), raw, used: false }
        })
        .filter(|t| !t.low.is_empty())
        .collect()
}

/// Pull out `"quoted phrases"` before anything else, replacing them with spaces
/// so the words inside can't also be read as constraints.
fn take_quoted(input: &str) -> (String, Vec<String>) {
    let mut rest = String::with_capacity(input.len());
    let mut quoted = Vec::new();
    let mut current: Option<String> = None;
    for c in input.chars() {
        let is_quote = c == '"' || c == '\u{201c}' || c == '\u{201d}';
        match (&mut current, is_quote) {
            (None, true) => current = Some(String::new()),
            (Some(buf), true) => {
                let t = buf.trim().to_string();
                if !t.is_empty() {
                    quoted.push(t);
                }
                current = None;
                rest.push(' ');
            }
            (Some(buf), false) => buf.push(c),
            (None, false) => rest.push(c),
        }
    }
    // An unclosed quote is someone mid-typing: put the text back.
    if let Some(buf) = current {
        rest.push(' ');
        rest.push_str(&buf);
    }
    (rest, quoted)
}

/// Claim the longest run of unused tokens that matches a vocabulary entry,
/// plus the preposition in front of it. Longest-first so "new york" wins over
/// "new", and repeated so "photos in Goa and Mumbai" finds both.
fn take_vocab(toks: &mut [Tok], vocab: &[(String, String)], max_words: usize) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    if vocab.is_empty() {
        return found;
    }
    let n = toks.len();
    for start in 0..n {
        for len in (1..=max_words.min(n - start)).rev() {
            let span = &toks[start..start + len];
            if span.iter().any(|t| t.used) {
                continue;
            }
            // A single filler word is never a place or a person, however the
            // library happens to be labelled.
            if len == 1 && (FILLER.contains(&span[0].low.as_str()) || span[0].low.len() < 2) {
                continue;
            }
            let joined = span.iter().map(|t| t.low.as_str()).collect::<Vec<_>>().join(" ");
            if let Some((_, canonical)) = vocab.iter().find(|(norm, _)| *norm == joined) {
                for t in &mut toks[start..start + len] {
                    t.used = true;
                }
                take_prep(toks, start);
                if !found.iter().any(|f| f == canonical) {
                    found.push(canonical.clone());
                }
                break;
            }
        }
    }
    found
}

/// A camera is named in a query loosely ("shot on my iPhone", "the Fuji ones"),
/// so match a run of tokens that appears *inside* a camera string. One word
/// only counts when a preposition introduced it, since a single word is
/// otherwise as likely to be part of the scene.
fn take_cameras(toks: &mut [Tok], vocab: &[(String, String)]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    if vocab.is_empty() {
        return found;
    }
    let n = toks.len();
    for start in 0..n {
        for len in (1..=5.min(n - start)).rev() {
            let span = &toks[start..start + len];
            if span.iter().any(|t| t.used) {
                continue;
            }
            if len == 1 && (FILLER.contains(&span[0].low.as_str()) || span[0].low.len() < 3) {
                continue;
            }
            let introduced = prep_before(toks, start).is_some();
            if len == 1 && !introduced {
                continue;
            }
            let joined = span.iter().map(|t| t.low.as_str()).collect::<Vec<_>>().join(" ");
            let hit = vocab.iter().find(|(norm, _)| {
                *norm == joined || norm.split(' ').collect::<Vec<_>>().windows(len).any(|w| w.join(" ") == joined)
            });
            if let Some((_, canonical)) = hit {
                for t in &mut toks[start..start + len] {
                    t.used = true;
                }
                take_prep(toks, start);
                if !found.iter().any(|f| f == canonical) {
                    found.push(canonical.clone());
                }
                break;
            }
        }
    }
    found
}

/// The preposition introducing whatever starts at `start`, looking past filler
/// ("shot on **my** iPhone", "in **the** summer").
fn prep_before(toks: &[Tok], start: usize) -> Option<usize> {
    for i in (0..start).rev() {
        let t = &toks[i];
        if t.used || FILLER.contains(&t.low.as_str()) {
            continue;
        }
        return if PREPS.contains(&t.low.as_str()) { Some(i) } else { None };
    }
    None
}

/// Claim that preposition, so it doesn't end up in the middle of the phrase.
fn take_prep(toks: &mut [Tok], start: usize) {
    if let Some(i) = prep_before(toks, start) {
        toks[i].used = true;
    }
}

/// Media kinds, favourites and screenshots — single words, anywhere.
fn take_flags(toks: &mut [Tok], plan: &mut Plan) {
    for t in toks.iter_mut() {
        if t.used {
            continue;
        }
        if SHOT_WORDS.contains(&t.low.as_str()) {
            plan.collection = Some("screenshots".into());
            t.used = true;
        } else if FAVE_WORDS.contains(&t.low.as_str()) {
            plan.favorite = true;
            t.used = true;
        } else if let Some((_, kind)) = KIND_WORDS.iter().find(|(w, _)| *w == t.low) {
            if !plan.kinds.iter().any(|k| k == kind) {
                plan.kinds.push((*kind).to_string());
            }
            t.used = true;
        }
    }
}

/// What's left after every constraint took its words: the scene to match on.
/// Filler is stripped from both ends only, so the shape of a phrase survives
/// ("in front of the Atlassian logo") while the way it was asked for does not
/// ("show me all the photos of …").
fn residual(toks: &[Tok]) -> String {
    let mut words: Vec<&str> = toks.iter().filter(|t| !t.used).map(|t| t.raw.as_str()).collect();
    let is_filler = |w: &str| FILLER.contains(&normalise(w).as_str());
    while words.first().is_some_and(|w| is_filler(w)) {
        words.remove(0);
    }
    while words.last().is_some_and(|w| is_filler(w)) {
        words.pop();
    }
    words.join(" ")
}

/// Read a query. `now` is taken as an argument so relative dates are testable.
pub fn plan(input: &str, vocab: &Vocab, now: DateTime<Local>) -> Plan {
    let (rest, quoted) = take_quoted(input);
    let mut toks = tokenize(&rest);
    let mut plan = Plan { texts: quoted, ..Default::default() };

    // Dates first: they claim words ("last may") that a place or a person might
    // otherwise take, and a date is the one constraint a sentence states
    // unambiguously.
    let date_label = take_dates(&mut toks, now, &mut plan);
    plan.cities = take_vocab(&mut toks, &vocab.cities, 4);
    plan.countries = take_vocab(&mut toks, &vocab.countries, 4);
    plan.people = take_vocab(&mut toks, &vocab.people, 3);
    plan.cameras = take_cameras(&mut toks, &vocab.cameras);
    take_flags(&mut toks, &mut plan);
    plan.phrase = residual(&toks);

    if let Some(l) = date_label {
        plan.chips.push(chip("date", l));
    }
    for c in &plan.cities {
        plan.chips.push(chip("place", c.clone()));
    }
    for c in &plan.countries {
        plan.chips.push(chip("place", c.clone()));
    }
    for p in &plan.people {
        plan.chips.push(chip("person", p.clone()));
    }
    for c in &plan.cameras {
        plan.chips.push(chip("camera", c.clone()));
    }
    if plan.collection.is_some() {
        plan.chips.push(chip("media", "Screenshots"));
    }
    for k in &plan.kinds {
        plan.chips.push(chip("media", kind_label(k)));
    }
    if plan.favorite {
        plan.chips.push(chip("favourite", "Favourites"));
    }
    for t in &plan.texts {
        plan.chips.push(chip("text", format!("“{t}”")));
    }
    plan
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "image" => "Photos",
        "video" => "Videos",
        "audio" => "Audio",
        "pdf" => "PDFs",
        _ => "Files",
    }
}

// ------------------------------------------------------------------- dates

/// Month names and abbreviations, in calendar order.
const MONTHS: &[(&str, u32, &str)] = &[
    ("january", 1, "January"), ("jan", 1, "January"),
    ("february", 2, "February"), ("feb", 2, "February"),
    ("march", 3, "March"), ("mar", 3, "March"),
    ("april", 4, "April"), ("apr", 4, "April"),
    ("may", 5, "May"),
    ("june", 6, "June"), ("jun", 6, "June"),
    ("july", 7, "July"), ("jul", 7, "July"),
    ("august", 8, "August"), ("aug", 8, "August"),
    ("september", 9, "September"), ("sept", 9, "September"), ("sep", 9, "September"),
    ("october", 10, "October"), ("oct", 10, "October"),
    ("november", 11, "November"), ("nov", 11, "November"),
    ("december", 12, "December"), ("dec", 12, "December"),
];

/// Seasons as the three months they start, northern-hemisphere. A season is the
/// vaguest thing anyone searches by and there is no way to be right for both
/// hemispheres from a date alone; the chip says which months were used, so a
/// wrong guess is visible rather than silent.
const SEASONS: &[(&str, u32, &str)] = &[
    ("spring", 3, "Spring"),
    ("summer", 6, "Summer"),
    ("autumn", 9, "Autumn"),
    ("fall", 9, "Autumn"),
    ("winter", 12, "Winter"),
];

const NUMBER_WORDS: &[(&str, i64)] = &[
    ("one", 1), ("two", 2), ("three", 3), ("four", 4), ("five", 5), ("six", 6),
    ("seven", 7), ("eight", 8), ("nine", 9), ("ten", 10), ("eleven", 11), ("twelve", 12),
    ("couple", 2), ("few", 3),
];

/// A date expression: the half-open span it covers, what to call it, and how
/// many tokens it ate.
struct Span {
    from: i64,
    to: i64,
    label: String,
    len: usize,
}

/// Local midnight at the start of `d`. `earliest()` rather than `single()`
/// because a DST spring-forward can leave local midnight non-existent in some
/// zones, and the start of that day is still a real instant.
fn midnight(d: NaiveDate) -> i64 {
    d.and_hms_opt(0, 0, 0)
        .and_then(|t| Local.from_local_datetime(&t).earliest())
        .map(|t| t.timestamp())
        .unwrap_or(0)
}

fn first_of(y: i32, m: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, 1).unwrap_or_else(|| NaiveDate::from_ymd_opt(y, 1, 1).unwrap())
}

/// First of the month `n` months after the first of `y`-`m`.
fn month_after(y: i32, m: u32, n: i32) -> NaiveDate {
    let total = y * 12 + (m as i32 - 1) + n;
    first_of(total.div_euclid(12), total.rem_euclid(12) as u32 + 1)
}

fn week_start(d: NaiveDate) -> NaiveDate {
    d - Duration::days(d.weekday().num_days_from_monday() as i64)
}

fn span(from: NaiveDate, to: NaiveDate, label: impl Into<String>, len: usize) -> Span {
    Span { from: midnight(from), to: midnight(to), label: label.into(), len }
}

/// The most recent `month` before or including now: bare ("in december") takes
/// this year when it has already come round, otherwise last year.
fn recent_month(now: &DateTime<Local>, month: u32, strictly_past: bool) -> i32 {
    let (y, m) = (now.year(), now.month());
    if month < m || (month == m && !strictly_past) {
        y
    } else {
        y - 1
    }
}

/// The occurrence of a season to use for "last"/"this": the latest one that has
/// finished, falling back to the one in progress.
fn season_year(now: &DateTime<Local>, start_month: u32, want_current: bool) -> i32 {
    let today = now.date_naive();
    for back in 0..3 {
        let y = now.year() - back;
        let from = first_of(y, start_month);
        let to = month_after(y, start_month, 3);
        if want_current && from <= today && today < to {
            return y;
        }
        if !want_current && to <= today {
            return y;
        }
    }
    now.year() - if want_current { 0 } else { 1 }
}

fn month_of(word: &str) -> Option<(u32, &'static str)> {
    MONTHS.iter().find(|(w, _, _)| *w == word).map(|(_, m, l)| (*m, *l))
}

fn season_of(word: &str) -> Option<(u32, &'static str)> {
    SEASONS.iter().find(|(w, _, _)| *w == word).map(|(_, m, l)| (*m, *l))
}

fn year_of(word: &str) -> Option<i32> {
    if word.len() == 4 && word.chars().all(|c| c.is_ascii_digit()) {
        word.parse::<i32>().ok().filter(|y| (1900..=2100).contains(y))
    } else {
        None
    }
}

fn count_of(word: &str) -> Option<i64> {
    word.parse::<i64>()
        .ok()
        .or_else(|| NUMBER_WORDS.iter().find(|(w, _)| *w == word).map(|(_, n)| *n))
        .filter(|n| (1..=400).contains(n))
}

/// Read a date expression starting at `i`, or None if there isn't one.
fn read_span(toks: &[Tok], i: usize, now: &DateTime<Local>) -> Option<Span> {
    let at = |k: usize| -> &str { toks.get(k).map_or("", |t| t.low.as_str()) };
    let free = |k: usize| -> bool { toks.get(k).is_some_and(|t| !t.used) };
    if !free(i) {
        return None;
    }
    let today = now.date_naive();
    let w = at(i);

    // Fixed points.
    match w {
        "today" => return Some(span(today, today + Duration::days(1), "Today", 1)),
        "yesterday" => return Some(span(today - Duration::days(1), today, "Yesterday", 1)),
        "recent" | "recently" | "lately" => {
            return Some(span(today - Duration::days(30), today + Duration::days(1), "Last 30 days", 1))
        }
        _ => {}
    }

    // "last night" — the evening, not the calendar day, because that is what it
    // means: photos taken after midnight still belong to it.
    if (w == "last" || w == "yesterday") && at(i + 1) == "night" && free(i + 1) {
        let y = today - Duration::days(1);
        return Some(Span {
            from: midnight(y) + 18 * 3600,
            to: midnight(today) + 6 * 3600,
            label: "Last night".into(),
            len: 2,
        });
    }

    let relative = matches!(w, "last" | "past" | "previous" | "this" | "current");
    let current = matches!(w, "this" | "current");

    if relative && free(i + 1) {
        // "last 3 months", "past couple of weeks"
        if let Some(n) = count_of(at(i + 1)) {
            let mut k = i + 2;
            if at(k) == "of" && free(k) {
                k += 1;
            }
            if free(k) {
                let unit = at(k);
                let len = k + 1 - i;
                let tomorrow = today + Duration::days(1);
                let (from, label) = match unit {
                    "day" | "days" => (today - Duration::days(n), format!("Last {n} days")),
                    "week" | "weeks" => (today - Duration::weeks(n), format!("Last {n} weeks")),
                    "month" | "months" => (
                        month_after(today.year(), today.month(), -(n as i32))
                            .with_day(today.day())
                            .unwrap_or_else(|| month_after(today.year(), today.month(), -(n as i32))),
                        format!("Last {n} months"),
                    ),
                    "year" | "years" => (
                        NaiveDate::from_ymd_opt(today.year() - n as i32, today.month(), today.day())
                            .unwrap_or_else(|| first_of(today.year() - n as i32, today.month())),
                        format!("Last {n} years"),
                    ),
                    _ => return None,
                };
                return Some(span(from, tomorrow, label, len));
            }
        }

        // "last week", "this month", "last summer", "last may"
        let unit = at(i + 1);
        if let Some((m0, name)) = season_of(unit) {
            let y = if let Some(y) = year_of(at(i + 2)).filter(|_| free(i + 2)) {
                y
            } else {
                season_year(now, m0, current)
            };
            let len = if free(i + 2) && year_of(at(i + 2)).is_some() { 3 } else { 2 };
            return Some(span(
                first_of(y, m0),
                month_after(y, m0, 3),
                format!("{name} {y}"),
                len,
            ));
        }
        if let Some((m, name)) = month_of(unit) {
            let y = recent_month(now, m, !current);
            return Some(span(first_of(y, m), month_after(y, m, 1), format!("{name} {y}"), 2));
        }
        match unit {
            "week" => {
                let s = week_start(today) - Duration::days(if current { 0 } else { 7 });
                let label = if current { "This week" } else { "Last week" };
                return Some(span(s, s + Duration::days(7), label, 2));
            }
            "weekend" => {
                let sat = week_start(today) + Duration::days(5) - Duration::days(if current { 0 } else { 7 });
                let label = if current { "This weekend" } else { "Last weekend" };
                return Some(span(sat, sat + Duration::days(2), label, 2));
            }
            "month" => {
                let n = if current { 0 } else { -1 };
                let s = month_after(today.year(), today.month(), n);
                let label = if current {
                    "This month".to_string()
                } else {
                    format!("{}", s.format("%B %Y"))
                };
                return Some(span(s, month_after(s.year(), s.month(), 1), label, 2));
            }
            "year" => {
                let y = today.year() - if current { 0 } else { 1 };
                return Some(span(first_of(y, 1), first_of(y + 1, 1), y.to_string(), 2));
            }
            "day" => {
                let d = today - Duration::days(if current { 0 } else { 1 });
                let label = if current { "Today" } else { "Yesterday" };
                return Some(span(d, d + Duration::days(1), label, 2));
            }
            _ => {}
        }
        return None;
    }

    // "december", "december 2023"
    if let Some((m, name)) = month_of(w) {
        if let Some(y) = year_of(at(i + 1)).filter(|_| free(i + 1)) {
            return Some(span(first_of(y, m), month_after(y, m, 1), format!("{name} {y}"), 2));
        }
        let y = recent_month(now, m, false);
        return Some(span(first_of(y, m), month_after(y, m, 1), format!("{name} {y}"), 1));
    }

    // "summer", "summer 2024"
    if let Some((m0, name)) = season_of(w) {
        if let Some(y) = year_of(at(i + 1)).filter(|_| free(i + 1)) {
            return Some(span(first_of(y, m0), month_after(y, m0, 3), format!("{name} {y}"), 2));
        }
        let y = season_year(now, m0, true);
        return Some(span(first_of(y, m0), month_after(y, m0, 3), format!("{name} {y}"), 1));
    }

    // A bare year.
    if let Some(y) = year_of(w) {
        return Some(span(first_of(y, 1), first_of(y + 1, 1), y.to_string(), 1));
    }
    None
}

/// Find the first date expression in the query, apply it to the plan, and
/// return its label. Only the first: two date ranges in one sentence are more
/// likely a misread than a request, and ANDing them would return nothing.
fn take_dates(toks: &mut [Tok], now: DateTime<Local>, plan: &mut Plan) -> Option<String> {
    let n = toks.len();
    for i in 0..n {
        if toks[i].used {
            continue;
        }
        // "since 2019", "before last summer" — one open end.
        let open = match toks[i].low.as_str() {
            "since" | "after" => Some(true),
            "before" | "until" | "til" | "till" => Some(false),
            _ => None,
        };
        if let Some(lower) = open {
            if let Some(s) = read_span(toks, i + 1, &now) {
                let label = if lower {
                    plan.start = Some(if toks[i].low == "since" { s.from } else { s.to });
                    format!("{} {}", if toks[i].low == "since" { "Since" } else { "After" }, s.label)
                } else {
                    plan.end = Some(s.from);
                    format!("Before {}", s.label)
                };
                for t in toks[i..i + 1 + s.len].iter_mut() {
                    t.used = true;
                }
                take_prep(toks, i);
                return Some(label);
            }
        }
        if let Some(s) = read_span(toks, i, &now) {
            plan.start = Some(s.from);
            plan.end = Some(s.to);
            for t in toks[i..i + s.len].iter_mut() {
                t.used = true;
            }
            take_prep(toks, i);
            return Some(s.label);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocab() -> Vocab {
        let pairs = |v: &[&str]| -> Vec<(String, String)> {
            v.iter().map(|s| (normalise(s), s.to_string())).collect()
        };
        Vocab {
            cities: pairs(&["Bangalore", "New York", "Goa", "Mumbai"]),
            countries: pairs(&["India", "United States"]),
            people: pairs(&["Asha Rao", "Asha", "Vikrant Bhat", "Vikrant"]),
            cameras: pairs(&["Apple iPhone 15 Pro", "FUJIFILM X-T4"]),
        }
    }

    fn now() -> DateTime<Local> {
        Local
            .from_local_datetime(&NaiveDate::from_ymd_opt(2026, 12, 6).unwrap().and_hms_opt(11, 0, 0).unwrap())
            .earliest()
            .unwrap()
    }

    fn at(y: i32, m: u32, d: u32) -> i64 {
        midnight(NaiveDate::from_ymd_opt(y, m, d).unwrap())
    }

    fn labels(p: &Plan) -> Vec<String> {
        p.chips.iter().map(|c| format!("{}:{}", c.kind, c.label)).collect()
    }

    /// The query this feature exists for: a scene, a place, and a sentence's
    /// worth of politeness around them.
    #[test]
    fn splits_the_sentence_into_a_place_and_a_scene() {
        let p = plan(
            "show me all the photos that I have in front of the Atlassian logo in Bangalore",
            &vocab(),
            now(),
        );
        assert_eq!(p.phrase, "in front of the Atlassian logo");
        assert_eq!(p.cities, ["Bangalore"]);
        assert_eq!(p.kinds, ["image"]);
        assert!(p.is_filtered());
    }

    #[test]
    fn a_plain_phrase_is_left_alone() {
        let p = plan("beach sunset", &vocab(), now());
        assert_eq!(p.phrase, "beach sunset");
        assert!(!p.is_filtered(), "nothing to filter on: {:?}", labels(&p));
    }

    #[test]
    fn an_unknown_place_stays_in_the_phrase() {
        // Reykjavik isn't in this library, so it must still reach the text
        // index rather than being silently dropped.
        let p = plan("photos in Reykjavik", &vocab(), now());
        assert_eq!(p.phrase, "in Reykjavik");
        assert!(p.cities.is_empty());
    }

    #[test]
    fn strips_the_lead_in_but_not_the_middle_of_a_phrase() {
        assert_eq!(plan("find me pictures of a dog on a skateboard", &vocab(), now()).phrase,
                   "dog on a skateboard");
        assert_eq!(plan("photos of the beach", &vocab(), now()).phrase, "beach");
    }

    #[test]
    fn reads_people_places_and_media_kind_together() {
        let p = plan("videos with Asha in Goa", &vocab(), now());
        assert_eq!(p.people, ["Asha"]);
        assert_eq!(p.cities, ["Goa"]);
        assert_eq!(p.kinds, ["video"]);
        assert_eq!(p.phrase, "");
        assert_eq!(labels(&p), ["place:Goa", "person:Asha", "media:Videos"]);
    }

    #[test]
    fn two_places_are_both_kept() {
        let p = plan("photos in Goa and Mumbai", &vocab(), now());
        assert_eq!(p.cities, ["Goa", "Mumbai"]);
        assert_eq!(p.phrase, "and");
    }

    #[test]
    fn a_multiword_place_wins_over_its_first_word() {
        let p = plan("new york skyline", &vocab(), now());
        assert_eq!(p.cities, ["New York"]);
        assert_eq!(p.phrase, "skyline");
    }

    #[test]
    fn reads_a_camera_when_a_preposition_introduces_it() {
        let p = plan("sunsets shot on my iphone", &vocab(), now());
        assert_eq!(p.cameras, ["Apple iPhone 15 Pro"]);
        assert_eq!(p.phrase, "sunsets");
    }

    #[test]
    fn favourites_and_screenshots() {
        let p = plan("favourite screenshots", &vocab(), now());
        assert!(p.favorite);
        assert_eq!(p.collection.as_deref(), Some("screenshots"));
        assert_eq!(p.phrase, "");
    }

    #[test]
    fn quoted_text_is_matched_literally() {
        let p = plan("receipts with \"ORDER 4821\" from Goa", &vocab(), now());
        assert_eq!(p.texts, ["ORDER 4821"]);
        assert_eq!(p.cities, ["Goa"]);
        assert_eq!(p.phrase, "receipts");
    }

    #[test]
    fn an_unclosed_quote_is_still_searchable() {
        let p = plan("\"order 48", &vocab(), now());
        assert!(p.texts.is_empty());
        assert_eq!(p.phrase, "order 48");
    }

    #[test]
    fn a_bare_year() {
        let p = plan("goa 2023", &vocab(), now());
        assert_eq!(p.start, Some(at(2023, 1, 1)));
        assert_eq!(p.end, Some(at(2024, 1, 1)));
        assert_eq!(labels(&p), ["date:2023", "place:Goa"]);
    }

    #[test]
    fn a_month_rolls_back_to_the_last_one_that_happened() {
        // "december" in December means this December; "march" means March gone.
        let dec = plan("december", &vocab(), now());
        assert_eq!(dec.start, Some(at(2026, 12, 1)));
        assert_eq!(dec.end, Some(at(2027, 1, 1)));
        let mar = plan("photos from march", &vocab(), now());
        assert_eq!(mar.start, Some(at(2026, 3, 1)));
        assert_eq!(mar.end, Some(at(2026, 4, 1)));
        assert_eq!(labels(&mar), ["date:March 2026", "media:Photos"]);
    }

    #[test]
    fn last_summer_is_the_summer_that_finished() {
        let p = plan("beach photos from last summer", &vocab(), now());
        assert_eq!(p.start, Some(at(2026, 6, 1)));
        assert_eq!(p.end, Some(at(2026, 9, 1)));
        assert_eq!(p.phrase, "beach");
        assert_eq!(labels(&p), ["date:Summer 2026", "media:Photos"]);
    }

    #[test]
    fn last_winter_crosses_the_year() {
        let p = plan("last winter", &vocab(), now());
        assert_eq!(p.start, Some(at(2025, 12, 1)));
        assert_eq!(p.end, Some(at(2026, 3, 1)));
    }

    #[test]
    fn relative_ranges() {
        let yesterday = plan("yesterday", &vocab(), now());
        assert_eq!(yesterday.start, Some(at(2026, 12, 5)));
        assert_eq!(yesterday.end, Some(at(2026, 12, 6)));

        let week = plan("photos from last week", &vocab(), now());
        // 6 Dec 2026 is a Sunday, so this week began Monday the 30th.
        assert_eq!(week.start, Some(at(2026, 11, 23)));
        assert_eq!(week.end, Some(at(2026, 11, 30)));

        let days = plan("anything from the last 3 days", &vocab(), now());
        assert_eq!(days.start, Some(at(2026, 12, 3)));
        assert_eq!(days.end, Some(at(2026, 12, 7)));
        assert_eq!(labels(&days), ["date:Last 3 days"]);

        let lastmonth = plan("last month", &vocab(), now());
        assert_eq!(lastmonth.start, Some(at(2026, 11, 1)));
        assert_eq!(lastmonth.end, Some(at(2026, 12, 1)));
        assert_eq!(labels(&lastmonth), ["date:November 2026"]);
    }

    #[test]
    fn last_night_is_an_evening_not_a_day() {
        let p = plan("last night", &vocab(), now());
        assert_eq!(p.start, Some(at(2026, 12, 5) + 18 * 3600));
        assert_eq!(p.end, Some(at(2026, 12, 6) + 6 * 3600));
    }

    #[test]
    fn open_ended_dates() {
        let since = plan("goa since 2024", &vocab(), now());
        assert_eq!(since.start, Some(at(2024, 1, 1)));
        assert_eq!(since.end, None);
        assert_eq!(labels(&since), ["date:Since 2024", "place:Goa"]);

        let before = plan("before 2020", &vocab(), now());
        assert_eq!(before.start, None);
        assert_eq!(before.end, Some(at(2020, 1, 1)));
    }

    #[test]
    fn only_the_first_date_counts() {
        let p = plan("2023 and 2024", &vocab(), now());
        assert_eq!(p.start, Some(at(2023, 1, 1)));
        assert_eq!(p.end, Some(at(2024, 1, 1)));
    }

    #[test]
    fn nothing_but_filler_plans_nothing() {
        let p = plan("show me all the photos i have", &vocab(), now());
        assert_eq!(p.phrase, "");
        // A media kind is the only thing in it, which is not worth filtering a
        // library by on its own — but the caller sees an empty phrase and a
        // plan with no scene, and falls back to listing.
        assert_eq!(p.kinds, ["image"]);
    }

    #[test]
    fn a_person_is_only_a_person_if_the_library_knows_them() {
        let p = plan("photos with Ravi", &vocab(), now());
        assert!(p.people.is_empty());
        assert_eq!(p.phrase, "Ravi");
    }

    #[test]
    fn conditions_bind_every_constraint() {
        let p = plan("videos with Asha in Goa last summer", &vocab(), now());
        let mut conds = Vec::new();
        let mut binds: Vec<Bind> = Vec::new();
        p.conditions(&mut conds, &mut binds);
        let sql = conds.join(" AND ");
        assert!(sql.contains("place_city IN (?)"), "{sql}");
        assert!(sql.contains("kind IN (?)"), "{sql}");
        assert!(sql.contains("faces f JOIN people p"), "{sql}");
        assert!(sql.contains("capture_ts >= ?") && sql.contains("capture_ts < ?"), "{sql}");
        assert_eq!(binds.len(), 5, "city, camera-less, kind, person, two dates");
    }

    #[test]
    fn normalising_folds_punctuation_and_case() {
        assert_eq!(normalise("FUJIFILM X-T4"), "fujifilm x t4");
        assert_eq!(normalise("  Bengalūru  "), "bengalūru");
    }
}
