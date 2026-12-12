//! Decide, for every file found, where it goes or why it stays. Nothing is
//! written here; the plan can be redone as often as the settings change.

use super::fsx;
use super::layout::Layout;
use super::scan::{Kind, Scan};
use chrono::{Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Copy,
    Move,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Copies {
    /// Copy one; the rest are left where they are.
    KeepOne,
    /// Copy one, and the rest into the Duplicates folder.
    SetAside,
    /// Copy every one into the dated folders.
    KeepAll,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    pub mode: Mode,
    pub layout: Layout,
    /// Media kinds to sort: image, video, audio, pdf.
    pub include: Vec<String>,
    /// Date files that have no other date by their modified time.
    pub use_modified: bool,
    pub copies: Copies,
    /// Copy the original files out of Photos libraries.
    pub photos_originals: bool,
    /// Download files that are only in iCloud, and sort them too.
    pub download_cloud: bool,
    /// Put unsupported files in the Unsupported folder (else leave them).
    pub unsupported_folder: bool,
    /// Keep .AAE, .XMP and other sidecars with their photo.
    pub sidecars: bool,
    /// Keep a Live Photo's video beside its photo, under the photo's date.
    pub live_photos: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            mode: Mode::Copy,
            layout: Layout::default(),
            include: ["image", "video", "audio", "pdf"].map(String::from).to_vec(),
            use_modified: false,
            copies: Copies::KeepOne,
            photos_originals: false,
            download_cloud: true,
            unsupported_folder: true,
            sidecars: true,
            live_photos: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Bucket {
    Dated,
    Undated,
    Unsupported,
    Duplicates,
    /// A sidecar or Live Photo video, beside the file it belongs to.
    Companion,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase", tag = "why")]
pub enum Why {
    /// The same bytes are already in the destination.
    AlreadyThere { at: PathBuf },
    /// The same bytes as another source file, which is copied instead.
    CopyOf { of: usize },
    /// A kind left out in the settings.
    Excluded,
    PhotosLibrary,
    Cloud,
    SidecarOff,
    Unreadable,
    Junk,
    Link,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "t")]
pub enum Action {
    Write { to: PathBuf, bucket: Bucket },
    Leave(Why),
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Tally {
    pub files: u64,
    pub bytes: u64,
}

impl Tally {
    fn add(&mut self, bytes: u64) {
        self.files += 1;
        self.bytes += bytes;
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct YearRow {
    pub year: i32,
    pub there: u64,
    pub adding: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub files: Tally,
    pub write: Tally,
    /// What was found, by kind: image, video, audio, pdf, sidecar, other, junk, link.
    pub before: BTreeMap<String, Tally>,
    /// Where it goes: dated, undated, unsupported, duplicates, companion, or a
    /// reason it stays.
    pub after: BTreeMap<String, Tally>,
    pub new_folders: u64,
    /// Different files given a numbered name because the name was taken.
    pub renamed: u64,
    pub years: Vec<YearRow>,
    /// Files only in iCloud, whether or not they're downloaded and sorted.
    pub cloud: Tally,
    /// Original files inside Photos libraries, whether or not they're copied.
    pub photos_library: Tally,
    /// A folder that couldn't be listed. Its files aren't counted.
    pub unlisted: Vec<PathBuf>,
}

pub struct Plan {
    pub actions: Vec<Action>,
    pub summary: Summary,
}

fn kind_key(k: Kind) -> &'static str {
    match k {
        Kind::Media(m) => m,
        Kind::Sidecar => "sidecar",
        Kind::Junk => "junk",
        Kind::Link => "link",
        Kind::Other => "other",
    }
}

pub fn after_key(a: &Action) -> &'static str {
    match a {
        Action::Write { bucket, .. } => match bucket {
            Bucket::Dated => "dated",
            Bucket::Undated => "undated",
            Bucket::Unsupported => "unsupported",
            Bucket::Duplicates => "duplicates",
            Bucket::Companion => "companion",
        },
        Action::Leave(w) => match w {
            Why::AlreadyThere { .. } => "alreadyThere",
            Why::CopyOf { .. } => "copyOf",
            Why::Excluded => "excluded",
            Why::PhotosLibrary => "photosLibrary",
            Why::Cloud => "cloud",
            Why::SidecarOff => "sidecarOff",
            Why::Unreadable => "unreadable",
            Why::Junk => "junk",
            Why::Link => "link",
        },
    }
}

fn source_name(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "Source".into())
}

fn lower(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

pub fn plan(scan: &mut Scan, o: &Options) -> Plan {
    let n = scan.files.len();
    let mut actions: Vec<Option<Action>> = vec![None; n];
    let dest = scan.dest.clone();
    let layout = &o.layout;

    // 1. What stays, by the settings alone.
    for (i, f) in scan.files.iter().enumerate() {
        let leave = |w| Some(Action::Leave(w));
        actions[i] = match f.kind {
            Kind::Junk => leave(Why::Junk),
            Kind::Link => leave(Why::Link),
            _ if f.photos_lib == Some(false) => leave(Why::PhotosLibrary),
            _ if f.photos_lib == Some(true) && !o.photos_originals => leave(Why::PhotosLibrary),
            _ if f.cloud && !o.download_cloud => leave(Why::Cloud),
            Kind::Media(k) if !o.include.iter().any(|x| x == k) => leave(Why::Excluded),
            Kind::Sidecar if !o.sidecars => leave(Why::SidecarOff),
            Kind::Other if !o.unsupported_folder => leave(Why::Excluded),
            _ => None,
        };
    }

    // 2. Same bytes: already in the destination, or another copy among the
    // sources. Size, then a sampled fingerprint, then every byte.
    let mut by_size: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, f) in scan.files.iter().enumerate() {
        // Sidecars follow their photo; undownloaded files would download.
        if actions[i].is_none() && f.kind != Kind::Sidecar && !f.cloud {
            by_size.entry(f.size).or_default().push(i);
        }
    }
    let mut sizes: Vec<u64> = by_size.keys().copied().collect();
    sizes.sort();
    for size in sizes {
        let cands = &by_size[&size];
        let there: Vec<PathBuf> = scan.dest_index.by_size.get(&size).cloned().unwrap_or_default();
        if cands.len() < 2 && there.is_empty() {
            continue;
        }
        let print = |p: &Path, prints: &mut HashMap<PathBuf, Option<u64>>| -> Option<u64> {
            *prints.entry(p.to_path_buf()).or_insert_with(|| fsx::fingerprint(p, size).ok())
        };
        let there_prints: Vec<(PathBuf, Option<u64>)> =
            there.iter().map(|p| (p.clone(), print(p, &mut scan.prints))).collect();
        let mut kept: Vec<(usize, u64)> = Vec::new();
        for &i in cands {
            let path = scan.files[i].path.clone();
            let Some(fp) = print(&path, &mut scan.prints) else {
                actions[i] = Some(Action::Leave(Why::Unreadable));
                continue;
            };
            let at = there_prints
                .iter()
                .filter(|(_, p)| *p == Some(fp))
                .find(|(d, _)| fsx::same_bytes(&path, d, false).unwrap_or(false));
            if let Some((d, _)) = at {
                actions[i] = Some(Action::Leave(Why::AlreadyThere { at: d.clone() }));
                continue;
            }
            let twin = kept
                .iter()
                .filter(|(_, p)| *p == fp)
                .find(|(k, _)| fsx::same_bytes(&path, &scan.files[*k].path, false).unwrap_or(false));
            match twin {
                Some(&(k, _)) => actions[i] = Some(Action::Leave(Why::CopyOf { of: k })),
                None => kept.push((i, fp)),
            }
        }
    }

    // 3. Copies the settings still want written.
    for i in 0..n {
        if let Some(Action::Leave(Why::CopyOf { of })) = actions[i] {
            let f = &scan.files[i];
            match o.copies {
                Copies::KeepOne => {}
                Copies::KeepAll => actions[i] = None,
                Copies::SetAside => {
                    let mut to = dest.join(&layout.duplicates).join(source_name(&scan.sources[f.source]));
                    to.push(&f.rel);
                    let _ = of;
                    actions[i] = Some(Action::Write { to, bucket: Bucket::Duplicates });
                }
            }
        }
    }

    // 4. Dated, undated and unsupported files. Live Photo videos and sidecars
    // wait for the file they belong to.
    let key = |i: usize, stem: &str| {
        let f = &scan.files[i];
        (f.source, lower(f.rel.parent().unwrap_or(Path::new(""))), stem.to_lowercase())
    };
    let stem_of = |name: &str| -> String {
        Path::new(name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
    };
    let mut photos: HashMap<(usize, String, String), usize> = HashMap::new();
    let mut by_name: HashMap<(usize, String, String), usize> = HashMap::new();
    let mut by_stem: HashMap<(usize, String, String), usize> = HashMap::new();
    for (i, f) in scan.files.iter().enumerate() {
        if let Kind::Media("image") = f.kind {
            photos.entry(key(i, &stem_of(&f.name))).or_insert(i);
        }
        if let Kind::Media(_) = f.kind {
            by_name.entry(key(i, &f.name)).or_insert(i);
            by_stem.entry(key(i, &stem_of(&f.name))).or_insert(i);
        }
    }
    let live_partner = |i: usize| -> Option<usize> {
        let f = &scan.files[i];
        (o.live_photos && matches!(f.kind, Kind::Media("video")) && matches!(f.ext.as_str(), "mov" | "mp4"))
            .then(|| photos.get(&key(i, &stem_of(&f.name))).copied())
            .flatten()
    };
    let day = |i: usize| -> Option<NaiveDate> {
        let f = &scan.files[i];
        f.date.map(|(d, _)| d).or_else(|| {
            o.use_modified
                .then(|| Local.timestamp_opt(f.mtime, 0).single())
                .flatten()
                .map(|t| t.naive_local())
                .filter(|t| super::dates::believable(*t))
                .map(|t| t.date())
        })
    };
    // Camera folders. A file that names only its brand (an Insta360 video whose
    // model wasn't found) joins that day's model when the day has just one, so
    // one camera's day doesn't split across "Insta360" and "Insta360 X4".
    let mut models: HashMap<(NaiveDate, &'static str), HashSet<String>> = HashMap::new();
    for (i, f) in scan.files.iter().enumerate() {
        if let (Some(c), Some(d)) = (&f.camera, day(i)) {
            if let Some(m) = &c.model {
                models.entry((d, c.brand)).or_default().insert(m.clone());
            }
        }
    }
    let camera: Vec<Option<String>> = (0..n)
        .map(|i| {
            let c = scan.files[i].camera.as_ref()?;
            if c.model.is_some() {
                return Some(c.folder());
            }
            let only = day(i)
                .and_then(|d| models.get(&(d, c.brand)))
                .filter(|m| m.len() == 1)
                .and_then(|m| m.iter().next().cloned());
            Some(super::camera::Camera { brand: c.brand, model: only }.folder())
        })
        .collect();

    let mut companions: Vec<usize> = Vec::new();
    for i in 0..n {
        if actions[i].is_some() {
            continue;
        }
        let f = &scan.files[i];
        if f.kind == Kind::Sidecar || live_partner(i).is_some() {
            companions.push(i);
            continue;
        }
        let src = source_name(&scan.sources[f.source]);
        let parent = f.rel.parent().unwrap_or(Path::new(""));
        actions[i] = Some(match f.kind {
            Kind::Media(k) => match day(i) {
                Some(d) => Action::Write {
                    to: dest.join(layout.dated_dir(d, k, camera[i].as_deref())).join(&f.name),
                    bucket: Bucket::Dated,
                },
                None => Action::Write {
                    to: dest.join(&layout.undated).join(&src).join(parent).join(&f.name),
                    bucket: Bucket::Undated,
                },
            },
            _ => Action::Write {
                to: dest.join(&layout.unsupported).join(&src).join(parent).join(&f.name),
                bucket: Bucket::Unsupported,
            },
        });
    }

    // 5. Unique names. A different file with a taken name gets "name (2)".
    let mut taken: HashSet<String> = HashSet::new();
    let mut renamed = 0u64;
    let mut settle = |i: usize, actions: &mut Vec<Option<Action>>, scan: &Scan| {
        let Some(Action::Write { to, bucket }) = actions[i].clone() else { return };
        let mut target = to.clone();
        let mut k = 1;
        loop {
            let on_disk = target.symlink_metadata().is_ok();
            if !taken.contains(&lower(&target)) && !on_disk {
                break;
            }
            if on_disk && fsx::same_bytes(&scan.files[i].path, &target, false).unwrap_or(false) {
                actions[i] = Some(Action::Leave(Why::AlreadyThere { at: target }));
                return;
            }
            k += 1;
            target = fsx::numbered(&to, k);
        }
        if k > 1 {
            renamed += 1;
        }
        taken.insert(lower(&target));
        actions[i] = Some(Action::Write { to: target, bucket });
    };
    let is_companion: HashSet<usize> = companions.iter().copied().collect();
    for i in 0..n {
        if !is_companion.contains(&i) {
            settle(i, &mut actions, scan);
        }
    }

    // 6. Companions go to the folder their file went to (or is already in),
    // under the same name if their file was renamed.
    let where_is = |j: usize, actions: &Vec<Option<Action>>| -> Option<PathBuf> {
        match actions[j].as_ref()? {
            Action::Write { to, .. } => Some(to.clone()),
            Action::Leave(Why::AlreadyThere { at }) => Some(at.clone()),
            Action::Leave(Why::CopyOf { of }) => match actions[*of].as_ref()? {
                Action::Write { to, .. } => Some(to.clone()),
                Action::Leave(Why::AlreadyThere { at }) => Some(at.clone()),
                _ => None,
            },
            _ => None,
        }
    };
    // Live Photo videos first: a sidecar may belong to one.
    companions.sort_by_key(|&i| scan.files[i].kind == Kind::Sidecar);
    for &i in &companions {
        let f = &scan.files[i];
        let partner = live_partner(i).or_else(|| {
            let full = f.name.strip_suffix(&format!(".{}", Path::new(&f.name).extension()?.to_str()?))?;
            // IMG_1234.JPG.xmp names its file; IMG_1234.AAE belongs to
            // IMG_1234.HEIC, else whatever media is called IMG_1234.
            by_name
                .get(&key(i, full))
                .or_else(|| photos.get(&key(i, full)))
                .or_else(|| by_stem.get(&key(i, full)))
                .copied()
                // GoPro and Insta360 name their proxies differently from the clip.
                .or_else(|| super::camera::proxy_partners(full).iter().find_map(|s| by_stem.get(&key(i, s)).copied()))
        });
        let placed = partner.and_then(|j| where_is(j, &actions).map(|p| (j, p)));
        actions[i] = Some(match placed {
            Some((j, p)) => {
                let partner_stem = stem_of(&scan.files[j].name);
                let new_stem = stem_of(&p.file_name().unwrap_or_default().to_string_lossy());
                let name = match f.name.strip_prefix(&partner_stem) {
                    Some(rest) if new_stem != partner_stem => format!("{new_stem}{rest}"),
                    _ => f.name.clone(),
                };
                Action::Write { to: p.with_file_name(name), bucket: Bucket::Companion }
            }
            None if f.kind == Kind::Sidecar && !o.unsupported_folder => Action::Leave(Why::Excluded),
            None => {
                // On its own: a lone sidecar is unsupported; a video whose
                // photo stays goes by its own date.
                let src = source_name(&scan.sources[f.source]);
                let parent = f.rel.parent().unwrap_or(Path::new(""));
                match (f.kind, day(i)) {
                    (Kind::Media(k), Some(d)) => Action::Write {
                        to: dest.join(layout.dated_dir(d, k, camera[i].as_deref())).join(&f.name),
                        bucket: Bucket::Dated,
                    },
                    (Kind::Media(_), None) => Action::Write {
                        to: dest.join(&layout.undated).join(&src).join(parent).join(&f.name),
                        bucket: Bucket::Undated,
                    },
                    _ => Action::Write {
                        to: dest.join(&layout.unsupported).join(&src).join(parent).join(&f.name),
                        bucket: Bucket::Unsupported,
                    },
                }
            }
        });
        settle(i, &mut actions, scan);
    }

    let actions: Vec<Action> = actions.into_iter().map(|a| a.unwrap_or(Action::Leave(Why::Excluded))).collect();
    let summary = summarize(scan, &actions, renamed);
    Plan { actions, summary }
}

fn summarize(scan: &Scan, actions: &[Action], renamed: u64) -> Summary {
    let mut s = Summary { renamed, unlisted: scan.unlisted.clone(), ..Default::default() };
    let mut dirs: HashSet<PathBuf> = HashSet::new();
    let mut years: BTreeMap<i32, YearRow> = BTreeMap::new();
    for (f, a) in scan.files.iter().zip(actions) {
        s.files.add(f.size);
        s.before.entry(kind_key(f.kind).into()).or_default().add(f.size);
        s.after.entry(after_key(a).into()).or_default().add(f.size);
        if f.cloud {
            s.cloud.add(f.size);
        }
        if f.photos_lib == Some(true) {
            s.photos_library.add(f.size);
        }
        if let Action::Write { to, bucket } = a {
            s.write.add(f.size);
            let mut d = to.parent().map(Path::to_path_buf);
            while let Some(p) = d {
                if p == scan.dest || !p.starts_with(&scan.dest) || !dirs.insert(p.clone()) {
                    break;
                }
                d = p.parent().map(Path::to_path_buf);
            }
            if matches!(bucket, Bucket::Dated | Bucket::Companion) {
                if let Some(y) = year_in(&scan.dest, to) {
                    years.entry(y).or_insert(YearRow { year: y, ..Default::default() }).adding += 1;
                }
            }
        }
    }
    s.new_folders = dirs.iter().filter(|d| !d.exists()).count() as u64;
    for paths in scan.dest_index.by_size.values() {
        for p in paths {
            if let Some(y) = year_in(&scan.dest, p) {
                years.entry(y).or_insert(YearRow { year: y, ..Default::default() }).there += 1;
            }
        }
    }
    s.years = years.into_values().collect();
    s
}

fn year_in(dest: &Path, p: &Path) -> Option<i32> {
    let first = p.strip_prefix(dest).ok()?.components().next()?;
    let s = first.as_os_str().to_str()?;
    (s.len() == 4).then(|| s.parse().ok()).flatten().filter(|y: &i32| (1900..=2100).contains(y))
}
