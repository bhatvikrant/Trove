//! Read-only views of a plan for the Organize screen: the folders it makes,
//! the files in each group, and the disks involved.

use super::fsx;
use super::layout::{Layout, MonthStyle};
use super::plan::{Action, Bucket, Plan, Why};
use super::scan::Scan;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One destination folder the plan writes into.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderRow {
    /// Relative to the destination, with `/` between folders.
    pub dir: String,
    /// dated, undated, unsupported or duplicates (companions count as dated).
    pub bucket: &'static str,
    pub year: Option<i32>,
    pub month: Option<u32>,
    pub day: Option<u32>,
    pub files: u64,
    pub bytes: u64,
    /// The folder is there already; otherwise the run creates it.
    pub exists: bool,
}

fn bucket_key(b: Bucket) -> &'static str {
    match b {
        Bucket::Dated | Bucket::Companion => "dated",
        Bucket::Undated => "undated",
        Bucket::Unsupported => "unsupported",
        Bucket::Duplicates => "duplicates",
    }
}

/// Year, month and day of a dated folder, read back from its name.
fn date_of(rel: &Path, layout: &Layout) -> (Option<i32>, Option<u32>, Option<u32>) {
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    let year = parts.first().and_then(|y| (y.len() == 4).then(|| y.parse().ok()).flatten());
    let month = parts.get(1).and_then(|m| MonthStyle::parse(m)).map(|(m, _)| m);
    let day = layout
        .day_folders
        .then(|| parts.get(2).and_then(|d| d.parse().ok()).filter(|d: &u32| (1..=31).contains(d)))
        .flatten();
    (year, month, day)
}

pub fn folders(scan: &Scan, plan: &Plan, layout: &Layout) -> Vec<FolderRow> {
    let mut by_dir: BTreeMap<PathBuf, FolderRow> = BTreeMap::new();
    for (f, a) in scan.files.iter().zip(&plan.actions) {
        let Action::Write { to, bucket } = a else { continue };
        let Some(dir) = to.parent() else { continue };
        let rel = dir.strip_prefix(&scan.dest).unwrap_or(dir).to_path_buf();
        let row = by_dir.entry(rel.clone()).or_insert_with(|| {
            let key = bucket_key(*bucket);
            let (year, month, day) = if key == "dated" { date_of(&rel, layout) } else { (None, None, None) };
            FolderRow {
                dir: rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"),
                bucket: key,
                year,
                month,
                day,
                files: 0,
                bytes: 0,
                exists: dir.is_dir(),
            }
        });
        row.files += 1;
        row.bytes += f.size;
    }
    by_dir.into_values().collect()
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRow {
    pub from: PathBuf,
    /// Where it goes, or where its copy already is.
    pub to: Option<PathBuf>,
    /// The source file it's a copy of.
    pub of: Option<PathBuf>,
    /// The plan's word for it: undated, unsupported, duplicates, alreadyThere,
    /// copyOf, excluded, photosLibrary, cloud, sidecarOff, unreadable, junk, link.
    pub why: &'static str,
    pub size: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilePage {
    pub total: u64,
    pub rows: Vec<FileRow>,
}

/// The files in one group, a page at a time. Groups: undated, copies (left
/// as copies, or set aside), there (already in the destination), left (stays
/// for another reason), unsupported.
pub fn files(scan: &Scan, plan: &Plan, group: &str, offset: usize, limit: usize) -> FilePage {
    let mut total = 0u64;
    let mut rows = Vec::new();
    for (f, a) in scan.files.iter().zip(&plan.actions) {
        let row = match (group, a) {
            ("undated", Action::Write { to, bucket: Bucket::Undated })
            | ("unsupported", Action::Write { to, bucket: Bucket::Unsupported }) => {
                FileRow { from: f.path.clone(), to: Some(to.clone()), of: None, why: super::plan::after_key(a), size: f.size }
            }
            ("copies", Action::Write { to, bucket: Bucket::Duplicates }) => {
                FileRow { from: f.path.clone(), to: Some(to.clone()), of: None, why: "duplicates", size: f.size }
            }
            ("copies", Action::Leave(Why::CopyOf { of })) => FileRow {
                from: f.path.clone(),
                to: None,
                of: scan.files.get(*of).map(|o| o.path.clone()),
                why: "copyOf",
                size: f.size,
            },
            ("there", Action::Leave(Why::AlreadyThere { at })) => {
                FileRow { from: f.path.clone(), to: Some(at.clone()), of: None, why: "alreadyThere", size: f.size }
            }
            ("left", Action::Leave(w)) if !matches!(w, Why::AlreadyThere { .. } | Why::CopyOf { .. }) => {
                FileRow { from: f.path.clone(), to: None, of: None, why: super::plan::after_key(a), size: f.size }
            }
            _ => continue,
        };
        if total as usize >= offset && rows.len() < limit {
            rows.push(row);
        }
        total += 1;
    }
    FilePage { total, rows }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskInfo {
    pub free: Option<u64>,
    /// Same number, same disk: a move between them is a rename.
    pub device: Option<u64>,
    pub is_volume: bool,
    pub exists: bool,
}

pub fn disk(path: &Path) -> DiskInfo {
    // A destination that doesn't exist yet lives on its nearest parent's disk.
    let mut p = path;
    while !p.exists() {
        match p.parent() {
            Some(parent) => p = parent,
            None => break,
        }
    }
    DiskInfo {
        free: fsx::free_space(p),
        device: fsx::device(p),
        is_volume: super::originals::is_volume(path),
        exists: path.exists(),
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub path: PathBuf,
    pub files: u64,
    pub bytes: u64,
    pub device: Option<u64>,
    pub is_volume: bool,
}

pub fn sources(scan: &Scan) -> Vec<SourceInfo> {
    let mut out: Vec<SourceInfo> = scan
        .sources
        .iter()
        .map(|s| SourceInfo { path: s.clone(), files: 0, bytes: 0, device: fsx::device(s), is_volume: super::originals::is_volume(s) })
        .collect();
    for f in &scan.files {
        if let Some(s) = out.get_mut(f.source) {
            s.files += 1;
            s.bytes += f.size;
        }
    }
    out
}
