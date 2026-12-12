//! Walk the source folders and the destination. Reads names and sizes for
//! every file, and dates (EXIF headers, video atoms) for media only.

use super::dates::{self, DateSource};
use super::fsx;
use super::layout::MANIFEST;
use crate::metadata;
use chrono::NaiveDate;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "t", content = "kind")]
pub enum Kind {
    /// image, video, audio or pdf
    Media(&'static str),
    /// .AAE, .XMP, .THM, .LRV, .LRF, Takeout .json: belongs to a media file
    Sidecar,
    /// .DS_Store and the like, which Finder makes again
    Junk,
    /// A symbolic link. Its target is counted where it lives.
    Link,
    /// Anything Trove doesn't show: .zip, .psd, .dmg…
    Other,
}

#[derive(Clone, Debug)]
pub struct SrcFile {
    pub source: usize,
    pub path: PathBuf,
    /// Relative to its source folder.
    pub rel: PathBuf,
    pub name: String,
    /// Lowercase, no dot.
    pub ext: String,
    pub size: u64,
    pub mtime: i64,
    pub kind: Kind,
    /// Inside a Photos library; true for its original files.
    pub photos_lib: Option<bool>,
    /// Only in iCloud: not downloaded to this Mac.
    pub cloud: bool,
    pub date: Option<(NaiveDate, DateSource)>,
    /// An action, 360° or drone camera, for its own folder in the day.
    pub camera: Option<super::camera::Camera>,
}

/// Folders a volume or Windows keeps for itself, and Trove's own.
const SYSTEM_DIRS: [&str; 11] = [
    ".Trashes",
    ".Trash",
    ".Spotlight-V100",
    ".fseventsd",
    ".TemporaryItems",
    ".DocumentRevisions-V100",
    ".PKInstallSandboxManager",
    ".PKInstallSandboxManager-SystemSoftware",
    ".trove",
    "$RECYCLE.BIN",
    "System Volume Information",
];

pub fn is_junk(name: &str) -> bool {
    name.starts_with("._")
        || matches!(
            name,
            ".DS_Store"
                | "Thumbs.db"
                | "desktop.ini"
                | ".localized"
                | "Icon\r"
                | ".apdisk"
                | ".VolumeIcon.icns"
                | ".com.apple.timemachine.donotpresent"
        )
}

pub fn classify(name: &str, ext: &str) -> Kind {
    if is_junk(name) {
        return Kind::Junk;
    }
    // .THM and .LRV are GoPro and Insta360 thumbnails and proxies; .LRF is DJI's.
    if matches!(ext, "aae" | "xmp" | "thm" | "lrv" | "lrf") {
        return Kind::Sidecar;
    }
    // Insta360's own formats: an MP4 and a JPEG under other names.
    match ext {
        "insv" => return Kind::Media("video"),
        "insp" => return Kind::Media("image"),
        _ => {}
    }
    if ext == "json" {
        // Google Takeout writes IMG_1234.jpg.json beside each photo.
        let inner = Path::new(&name[..name.len() - 5]);
        let inner_ext = inner.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        if metadata::is_media(metadata::classify(&inner_ext)) {
            return Kind::Sidecar;
        }
    }
    match metadata::classify(ext) {
        k if metadata::is_media(k) => Kind::Media(k),
        _ => Kind::Other,
    }
}

pub enum Walked {
    File { path: PathBuf, md: fs::Metadata },
    Link { path: PathBuf },
    /// A folder that couldn't be listed: whatever is in it can't be counted.
    Unlisted { path: PathBuf },
}

/// Every file under `root`, depth first in name order, without following links,
/// skipping system folders and any path in `skip`.
pub fn walk(root: &Path, skip: &[PathBuf], cancel: &AtomicBool, mut f: impl FnMut(Walked)) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let rd = match fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(_) => {
                f(Walked::Unlisted { path: dir });
                continue;
            }
        };
        let mut entries: Vec<fs::DirEntry> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        let mut subdirs = Vec::new();
        for e in entries {
            let path = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                f(Walked::Link { path });
            } else if ft.is_dir() {
                let name = e.file_name();
                if SYSTEM_DIRS.iter().any(|s| name == *s) || skip.iter().any(|s| *s == path) {
                    continue;
                }
                subdirs.push(path);
            } else if ft.is_file() {
                match e.metadata() {
                    Ok(md) => f(Walked::File { path, md }),
                    Err(_) => f(Walked::Unlisted { path }),
                }
            }
        }
        stack.extend(subdirs.into_iter().rev());
    }
}

fn mtime(md: &fs::Metadata) -> i64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn photos_lib(rel: &Path) -> Option<bool> {
    let parts: Vec<String> =
        rel.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    let i = parts.iter().position(|p| p.ends_with(".photoslibrary"))?;
    Some(matches!(parts.get(i + 1).map(String::as_str), Some("originals" | "masters")))
}

/// Files already in the destination, by size, for finding what's there.
#[derive(Default)]
pub struct DestIndex {
    pub by_size: HashMap<u64, Vec<PathBuf>>,
    pub files: u64,
    pub bytes: u64,
}

pub fn index_dest(dest: &Path, skip: &[PathBuf], cancel: &AtomicBool) -> DestIndex {
    let mut idx = DestIndex::default();
    if !dest.exists() {
        return idx;
    }
    walk(dest, skip, cancel, |w| {
        if let Walked::File { path, md } = w {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if is_junk(name) || name == MANIFEST || name.ends_with(".trove-part") {
                return;
            }
            idx.files += 1;
            idx.bytes += md.len();
            idx.by_size.entry(md.len()).or_default().push(path);
        }
    });
    idx
}

pub struct Scan {
    pub sources: Vec<PathBuf>,
    pub dest: PathBuf,
    pub files: Vec<SrcFile>,
    pub unlisted: Vec<PathBuf>,
    pub dest_index: DestIndex,
    /// Fingerprints computed so far, so re-planning doesn't read files again.
    pub prints: HashMap<PathBuf, Option<u64>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub phase: &'static str,
    pub done: u64,
    pub total: u64,
    pub source: Option<usize>,
}

/// Drop a source that sits inside another one: its files are already counted.
pub fn distinct_sources(sources: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for s in sources {
        if sources.iter().any(|o| o != s && s.starts_with(o)) || out.contains(s) {
            continue;
        }
        out.push(s.clone());
    }
    out
}

pub fn scan(
    sources: &[PathBuf],
    dest: &Path,
    cancel: &AtomicBool,
    progress: &(dyn Fn(ScanProgress) + Sync),
) -> Scan {
    let sources = distinct_sources(sources);
    let mut files = Vec::new();
    let mut unlisted = Vec::new();
    for (si, root) in sources.iter().enumerate() {
        // The destination is never read as a source, even inside one. (An
        // empty one isn't chosen yet: see `set_dest`.)
        let skip: Vec<PathBuf> = if dest.as_os_str().is_empty() { vec![] } else { vec![dest.to_path_buf()] };
        walk(root, &skip, cancel, |w| match w {
            Walked::File { path, md } => {
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_lowercase)
                    .unwrap_or_default();
                let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
                files.push(SrcFile {
                    source: si,
                    kind: classify(&name, &ext),
                    photos_lib: photos_lib(&rel),
                    cloud: fsx::dataless(&md),
                    size: md.len(),
                    mtime: mtime(&md),
                    path,
                    rel,
                    name,
                    ext,
                    date: None,
                    camera: None,
                });
                if files.len() % 500 == 0 {
                    progress(ScanProgress { phase: "listing", done: files.len() as u64, total: 0, source: Some(si) });
                }
            }
            Walked::Link { path } => {
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                files.push(SrcFile {
                    source: si,
                    rel: path.strip_prefix(root).unwrap_or(&path).to_path_buf(),
                    path,
                    name,
                    ext: String::new(),
                    size: 0,
                    mtime: 0,
                    kind: Kind::Link,
                    photos_lib: None,
                    cloud: false,
                    date: None,
                    camera: None,
                });
            }
            Walked::Unlisted { path } => unlisted.push(path),
        });
    }

    // Dates and cameras, read in parallel. Undownloaded iCloud files are
    // skipped: reading their headers would download them.
    let todo: Vec<usize> = files
        .iter()
        .enumerate()
        .filter(|(_, f)| matches!(f.kind, Kind::Media(_)) && !f.cloud)
        .map(|(i, _)| i)
        .collect();
    let total = todo.len() as u64;
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(6);
    type Read = (usize, Option<(NaiveDate, DateSource)>, Option<super::camera::Camera>);
    let results: Vec<Vec<Read>> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        if cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        let k = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&i) = todo.get(k) else { break };
                        let f = &files[i];
                        let Kind::Media(kind) = f.kind else { continue };
                        out.push((
                            i,
                            dates::capture_day(&f.path, &f.name, kind, &f.ext, None, false),
                            super::camera::detect(&f.path, &f.name, kind, &f.ext),
                        ));
                        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                        if n % 200 == 0 {
                            progress(ScanProgress { phase: "dates", done: n as u64, total, source: Some(f.source) });
                        }
                    }
                    out
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
    });
    for (i, d, cam) in results.into_iter().flatten() {
        files[i].date = d;
        files[i].camera = cam;
    }
    // Cloud-only media can still be dated by name.
    for f in files.iter_mut().filter(|f| f.cloud && matches!(f.kind, Kind::Media(_))) {
        f.date = dates::from_name(&f.name).map(|d| (d, DateSource::FileName));
    }

    progress(ScanProgress { phase: "destination", done: 0, total: 0, source: None });
    // Sources inside the destination are not "already there": they're what's
    // being sorted.
    let dest_index = index_dest(dest, &sources, cancel);

    Scan { sources, dest: dest.to_path_buf(), files, unlisted, dest_index, prints: HashMap::new() }
}

/// Point a finished scan at another destination, so the sources can be read
/// while the destination is still being chosen. Files inside the destination
/// stop being sources, as if the scan had skipped them.
pub fn set_dest(s: &mut Scan, dest: &Path, cancel: &AtomicBool) {
    s.dest = dest.to_path_buf();
    if !dest.as_os_str().is_empty() {
        s.files.retain(|f| !f.path.starts_with(dest));
        s.unlisted.retain(|p| !p.starts_with(dest));
    }
    s.dest_index = index_dest(dest, &s.sources, cancel);
}
