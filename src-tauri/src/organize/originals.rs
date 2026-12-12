//! After a run: is each source folder safe to delete? And moving one to the
//! Trash, and putting it back.
//!
//! The check doesn't trust the plan or the run. It lists the folder again and
//! looks for every file's bytes in the destination, comparing in full. The run
//! only says where to look first.

use super::fsx;
use super::run::trove_dir;
use super::scan::{self, DestIndex, Walked};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    /// Every file has a byte-for-byte copy in the destination.
    Safe,
    /// Some files are only here.
    NotYet,
    /// The destination is inside this folder: deleting it deletes the library.
    DestInside,
    /// The folder isn't there any more.
    Gone,
    Cancelled,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Blocker {
    /// excluded, photosLibrary, cloud, sidecarOff, unreadable, unlisted, notCopied
    pub why: String,
    pub files: u64,
    pub bytes: u64,
    pub examples: Vec<PathBuf>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Original {
    pub path: PathBuf,
    pub name: String,
    pub verdict: Verdict,
    /// Files counted, not including .DS_Store and the like.
    pub files: u64,
    pub bytes: u64,
    /// Files with a checked copy in the destination.
    pub matched: u64,
    pub blockers: Vec<Blocker>,
    /// Disk space the Trash gives back once emptied.
    pub frees: u64,
    /// A whole drive: its contents go to the drive's own Trash.
    pub is_volume: bool,
    /// Syncs with iCloud Drive: the Trash removes it from other devices too.
    pub syncs_icloud: bool,
    /// Its name asks to be kept ("DO NOT DELETE").
    pub name_says_keep: bool,
}

pub fn is_volume(p: &Path) -> bool {
    let parts: Vec<_> = p.components().collect();
    parts.len() == 3 && parts[1].as_os_str() == "Volumes"
}

fn syncs_icloud(p: &Path) -> bool {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return false };
    if p.starts_with(home.join("Library/Mobile Documents")) {
        return true;
    }
    // Desktop & Documents sync puts those two folders in iCloud Drive.
    let cloud = home.join("Library/Mobile Documents/com~apple~CloudDocs");
    ["Desktop", "Documents"]
        .iter()
        .any(|d| p.starts_with(home.join(d)) && cloud.join(d).exists())
}

fn name_says_keep(name: &str) -> bool {
    let l = name.to_lowercase().replace('’', "'");
    ["do not delete", "don't delete", "dont delete", "do not remove", "don't remove"]
        .iter()
        .any(|s| l.contains(s))
        || l.split(|c: char| !c.is_alphanumeric()).any(|w| w == "keep")
}

/// Check one source folder. `hints` says where the run put (or found) each
/// file; `reasons` why the plan left a file where it was.
pub fn check(
    source: &Path,
    dest: &Path,
    idx: &DestIndex,
    hints: &HashMap<PathBuf, PathBuf>,
    reasons: &HashMap<PathBuf, &'static str>,
    prints: &mut HashMap<PathBuf, Option<u64>>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Original {
    let name = source.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut o = Original {
        path: source.to_path_buf(),
        verdict: Verdict::Safe,
        files: 0,
        bytes: 0,
        matched: 0,
        blockers: Vec::new(),
        frees: 0,
        is_volume: is_volume(source),
        syncs_icloud: syncs_icloud(source),
        name_says_keep: name_says_keep(&name),
        name,
    };
    if !source.exists() {
        o.verdict = Verdict::Gone;
        return o;
    }
    let canon = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if canon(dest).starts_with(canon(source)) {
        o.verdict = Verdict::DestInside;
        return o;
    }

    let mut items: Vec<(PathBuf, fs::Metadata)> = Vec::new();
    let mut blocked: BTreeMap<&'static str, Blocker> = BTreeMap::new();
    let mut block = |why: &'static str, path: &Path, bytes: u64| {
        let b = blocked.entry(why).or_insert_with(|| Blocker { why: why.into(), files: 0, bytes: 0, examples: Vec::new() });
        b.files += 1;
        b.bytes += bytes;
        if b.examples.len() < 20 {
            b.examples.push(path.to_path_buf());
        }
    };
    scan::walk(source, &[], cancel, |w| match w {
        Walked::File { path, md } => items.push((path, md)),
        Walked::Link { .. } => {}
        Walked::Unlisted { path } => block("unlisted", &path, 0),
    });
    let total = items.len() as u64;
    for (n, (path, md)) in items.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            o.verdict = Verdict::Cancelled;
            return o;
        }
        progress(n as u64, total);
        let fname = path.file_name().and_then(|f| f.to_str()).unwrap_or("");
        if scan::is_junk(fname) {
            continue;
        }
        let size = md.len();
        o.files += 1;
        o.bytes += size;
        if fsx::dataless(&md) {
            block("cloud", &path, size);
            continue;
        }
        o.frees += size;
        let mut found = false;
        let mut unreadable = false;
        if let Some(h) = hints.get(&path) {
            match fsx::same_bytes(&path, h, false) {
                Ok(same) => found = same,
                Err(_) if !path.exists() => continue,
                Err(_) => {}
            }
        }
        if !found {
            let cands = idx.by_size.get(&size).map(Vec::as_slice).unwrap_or(&[]);
            if !cands.is_empty() {
                match fsx::fingerprint(&path, size) {
                    Err(_) => unreadable = true,
                    Ok(fp) => {
                        for c in cands {
                            let cp = *prints.entry(c.clone()).or_insert_with(|| fsx::fingerprint(c, size).ok());
                            if cp == Some(fp) && fsx::same_bytes(&path, c, false).unwrap_or(false) {
                                found = true;
                                break;
                            }
                        }
                    }
                }
            } else if fs::File::open(&path).is_err() {
                unreadable = true;
            }
        }
        if found {
            o.matched += 1;
        } else if unreadable {
            block("unreadable", &path, size);
        } else {
            block(reasons.get(&path).copied().unwrap_or("notCopied"), &path, size);
        }
    }
    progress(total, total);
    o.blockers = blocked.into_values().collect();
    if !o.blockers.is_empty() {
        o.verdict = Verdict::NotYet;
    }
    o
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trashed {
    pub original: PathBuf,
    pub in_trash: PathBuf,
    pub date: String,
}

fn records_path(dest: &Path) -> PathBuf {
    trove_dir(dest).join("trashed.json")
}

pub fn trashed(dest: &Path) -> Vec<Trashed> {
    fs::read_to_string(records_path(dest))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save(dest: &Path, recs: &[Trashed]) -> Result<(), String> {
    fs::create_dir_all(trove_dir(dest)).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(recs).map_err(|e| e.to_string())?;
    fs::write(records_path(dest), json).map_err(|e| e.to_string())
}

/// Originals of this library that are in the Trash right now.
pub fn in_trash(dest: &Path) -> Vec<Trashed> {
    trashed(dest).into_iter().filter(|t| t.in_trash.exists() || t.in_trash.as_os_str().is_empty()).collect()
}

#[cfg(target_os = "macos")]
fn trash_one(p: &Path) -> Result<PathBuf, String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let s = p.to_str().ok_or_else(|| "The folder's name can't be read.".to_string())?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(s));
    let mut out: Option<objc2::rc::Retained<NSURL>> = None;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, Some(&mut out))
        .map_err(|e| e.localizedDescription().to_string())?;
    Ok(out.and_then(|u| u.path()).map(|p| PathBuf::from(p.to_string())).unwrap_or_default())
}

#[cfg(not(target_os = "macos"))]
fn trash_one(p: &Path) -> Result<PathBuf, String> {
    trash::delete(p).map_err(|e| e.to_string())?;
    Ok(PathBuf::new())
}

/// Move a source folder to the Trash; for a whole drive, everything on it
/// except what the drive keeps for itself. Recorded in the library, so Trove
/// can put it back.
pub fn to_trash(source: &Path, dest: &Path) -> Result<Vec<Trashed>, String> {
    let targets: Vec<PathBuf> = if is_volume(source) {
        let mut v: Vec<PathBuf> = fs::read_dir(source)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                !(n.starts_with('.') && (scan::is_junk(n) || n.len() > 1 && is_system(n)))
            })
            .filter(|p| !dest.starts_with(p))
            .collect();
        v.sort();
        v
    } else {
        vec![source.to_path_buf()]
    };
    let mut recs = trashed(dest);
    let mut done = Vec::new();
    for t in targets {
        let in_trash = trash_one(&t)?;
        let r = Trashed { original: t, in_trash, date: chrono::Local::now().to_rfc3339() };
        recs.push(r.clone());
        done.push(r);
        save(dest, &recs)?;
    }
    Ok(done)
}

fn is_system(n: &str) -> bool {
    matches!(
        n,
        ".Trashes" | ".Spotlight-V100" | ".fseventsd" | ".TemporaryItems" | ".DocumentRevisions-V100"
            | ".PKInstallSandboxManager" | ".PKInstallSandboxManager-SystemSoftware" | ".trove"
    )
}

/// Put back what was trashed from `original` (a folder, or a drive's contents).
pub fn put_back(original: &Path, dest: &Path) -> Result<u64, String> {
    let mut recs = trashed(dest);
    let mut n = 0;
    let mut err = None;
    recs.retain(|r| {
        if !(r.original == original || r.original.parent() == Some(original)) {
            return true;
        }
        if r.in_trash.as_os_str().is_empty() || !r.in_trash.exists() {
            err = Some("It isn't in the Trash any more. If the Trash was emptied, it's gone.".to_string());
            return true;
        }
        if let Some(p) = r.original.parent() {
            let _ = fs::create_dir_all(p);
        }
        match fsx::rename_new(&r.in_trash, &r.original) {
            Ok(()) => {
                n += 1;
                false
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                err = Some(format!("Something new is at “{}” now. Use Put Back in Finder's Trash instead.", r.original.display()));
                true
            }
            Err(e) => {
                err = Some(format!("{e}. Use Put Back in Finder's Trash instead."));
                true
            }
        }
    });
    save(dest, &recs)?;
    match (n, err) {
        (0, Some(e)) => Err(e),
        _ => Ok(n),
    }
}
