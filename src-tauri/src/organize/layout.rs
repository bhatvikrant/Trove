//! Where a dated file goes, how to recognise a layout that is already on disk,
//! and the `.trove-organize.json` library file that records it.

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const MANIFEST: &str = ".trove-organize.json";
/// Bump when the library file changes in a way an older Trove can't read.
pub const FORMAT: u32 = 1;

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September",
    "October", "November", "December",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MonthStyle {
    /// `10.october`
    NumDotLower,
    /// `10. October`
    NumDotName,
    /// `10 October`
    NumName,
    /// `10`
    Num,
    /// `October`
    Name,
}

impl MonthStyle {
    pub const ALL: [MonthStyle; 5] = [
        MonthStyle::NumDotLower,
        MonthStyle::NumDotName,
        MonthStyle::NumName,
        MonthStyle::Num,
        MonthStyle::Name,
    ];

    pub fn folder(self, month: u32) -> String {
        let name = MONTHS[(month as usize - 1).min(11)];
        match self {
            MonthStyle::NumDotLower => format!("{month:02}.{}", name.to_lowercase()),
            MonthStyle::NumDotName => format!("{month:02}. {name}"),
            MonthStyle::NumName => format!("{month:02} {name}"),
            MonthStyle::Num => format!("{month:02}"),
            MonthStyle::Name => name.to_string(),
        }
    }

    /// The month and style a folder name was written in. Exact match first;
    /// then the same names unpadded (`3 March`) or in another case, which
    /// count for the style without being one of Trove's spellings.
    pub fn parse(name: &str) -> Option<(u32, MonthStyle)> {
        for style in MonthStyle::ALL {
            for m in 1..=12 {
                if style.folder(m) == name {
                    return Some((m, style));
                }
            }
        }
        let lower = name.to_lowercase();
        for style in MonthStyle::ALL {
            for m in 1..=12 {
                let padded = style.folder(m).to_lowercase();
                let unpadded = padded.strip_prefix('0').unwrap_or(&padded).to_string();
                if lower == padded || lower == unpadded {
                    return Some((m, style));
                }
            }
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeNames {
    pub image: String,
    pub video: String,
    pub audio: String,
    pub pdf: String,
}

impl Default for TypeNames {
    fn default() -> Self {
        TypeNames {
            image: "Images".into(),
            video: "Videos".into(),
            audio: "Audio".into(),
            pdf: "PDFs".into(),
        }
    }
}

impl TypeNames {
    pub fn for_kind(&self, kind: &str) -> &str {
        match kind {
            "video" => &self.video,
            "audio" => &self.audio,
            "pdf" => &self.pdf,
            _ => &self.image,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub month_style: MonthStyle,
    pub day_folders: bool,
    pub type_folders: bool,
    #[serde(default)]
    pub type_names: TypeNames,
    /// Footage from an action, 360° or drone camera gets a folder of its own
    /// in place of its type folder: `16/GoPro HERO13 Black`. Off for a library
    /// file written before this existed, so its layout doesn't change.
    #[serde(default)]
    pub camera_folders: bool,
    pub undated: String,
    pub unsupported: String,
    pub duplicates: String,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            month_style: MonthStyle::NumDotLower,
            day_folders: true,
            type_folders: true,
            type_names: TypeNames::default(),
            camera_folders: true,
            undated: "Undated".into(),
            unsupported: "Unsupported".into(),
            duplicates: "Duplicates".into(),
        }
    }
}

impl Layout {
    /// `2016/10.october/16/Images`, relative to the destination, or
    /// `2016/10.october/16/GoPro HERO13 Black` for a camera with its own folder.
    pub fn dated_dir(&self, date: NaiveDate, kind: &str, camera: Option<&str>) -> PathBuf {
        let mut p = PathBuf::from(format!("{:04}", date.year()));
        p.push(self.month_style.folder(date.month()));
        if self.day_folders {
            p.push(format!("{:02}", date.day()));
        }
        match camera.filter(|_| self.camera_folders) {
            Some(c) => p.push(c),
            None if self.type_folders => p.push(self.type_names.for_kind(kind)),
            None => {}
        }
        p
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRecord {
    pub id: String,
    pub date: String,
    pub app_version: String,
    pub mode: String,
    pub sources: Vec<String>,
    pub added: u64,
    pub skipped: u64,
    pub undated: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub app: String,
    pub app_version: String,
    pub format: u32,
    pub created: String,
    pub layout: Layout,
    #[serde(default)]
    pub runs: Vec<RunRecord>,
}

impl Manifest {
    pub fn new(layout: Layout) -> Self {
        Manifest {
            app: "Trove".into(),
            app_version: env!("CARGO_PKG_VERSION").into(),
            format: FORMAT,
            created: chrono::Local::now().to_rfc3339(),
            layout,
            runs: Vec::new(),
        }
    }

    pub fn write(&self, dest: &Path) -> std::io::Result<()> {
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Written beside, then renamed over, so a crash never leaves half a file.
        let tmp = dest.join(format!("{MANIFEST}.tmp"));
        fs::write(&tmp, json)?;
        fs::rename(tmp, dest.join(MANIFEST))
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "kind")]
pub enum Detected {
    /// Nothing there yet, or only hidden files.
    Empty,
    /// Organized by Trove: the layout comes from the library file.
    Trove { manifest: Manifest },
    /// The library file is from a newer Trove. Nothing is written until the
    /// app is updated.
    Newer { format: u32, app_version: String },
    /// Year folders made by hand or another app; the layout was read from
    /// their names. `share` is how many of the month folders looked at agree.
    Inferred { layout: Layout, share: f32, years: Vec<i32> },
    /// Files and folders, but no year folders. New folders go next to them.
    Other { items: usize },
}

fn dirs(p: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = fs::read_dir(p) else { return Vec::new() };
    let mut v: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| {
            let n = e.file_name().to_str()?.to_string();
            (!n.starts_with('.')).then(|| (n, e.path()))
        })
        .collect();
    v.sort();
    v
}

fn year_of(name: &str) -> Option<i32> {
    (name.len() == 4 && name.bytes().all(|b| b.is_ascii_digit()))
        .then(|| name.parse().ok())
        .flatten()
        .filter(|y| (1900..=2100).contains(y))
}

fn is_day(name: &str) -> bool {
    name.len() <= 2
        && name.bytes().all(|b| b.is_ascii_digit())
        && name.parse::<u32>().map(|d| (1..=31).contains(&d)).unwrap_or(false)
}

const TYPE_WORDS: [(&str, &[&str]); 4] = [
    ("image", &["images", "image", "photos", "photo", "pictures", "pics"]),
    ("video", &["videos", "video", "movies", "clips"]),
    ("audio", &["audio", "music", "sounds", "voice memos"]),
    ("pdf", &["pdfs", "pdf", "documents", "docs"]),
];

/// Folder names that start like this, inside a day, are camera folders.
const CAMERA_BRANDS: [&str; 3] = ["gopro", "insta360", "dji"];

/// Read what's already in a destination folder.
pub fn detect(dest: &Path) -> Detected {
    if let Ok(text) = fs::read_to_string(dest.join(MANIFEST)) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            let format = v.get("format").and_then(|f| f.as_u64()).unwrap_or(0) as u32;
            if format > FORMAT {
                return Detected::Newer {
                    format,
                    app_version: v
                        .get("appVersion")
                        .and_then(|s| s.as_str())
                        .unwrap_or("")
                        .to_string(),
                };
            }
            if let Ok(manifest) = serde_json::from_value::<Manifest>(v) {
                return Detected::Trove { manifest };
            }
        }
        // An unreadable library file: fall through and read the folder names.
    }

    let top = dirs(dest);
    let years: Vec<(i32, PathBuf)> =
        top.iter().filter_map(|(n, p)| year_of(n).map(|y| (y, p.clone()))).collect();
    if years.is_empty() {
        let items = fs::read_dir(dest)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
                    .count()
            })
            .unwrap_or(0);
        return if items == 0 { Detected::Empty } else { Detected::Other { items } };
    }

    // Month folders, from the most recent years first, up to a sample.
    let mut votes = [0usize; 5];
    let mut months: Vec<PathBuf> = Vec::new();
    for (_, yp) in years.iter().rev() {
        for (n, mp) in dirs(yp) {
            if let Some((_, style)) = MonthStyle::parse(&n) {
                votes[MonthStyle::ALL.iter().position(|s| *s == style).unwrap()] += 1;
                months.push(mp);
            }
        }
        if months.len() >= 60 {
            break;
        }
    }
    let total: usize = votes.iter().sum();
    let (best, n) = votes.iter().enumerate().max_by_key(|(_, n)| **n).unwrap();
    let mut layout = Layout {
        month_style: MonthStyle::ALL[best],
        ..Layout::default()
    };
    let share = if total == 0 { 0.0 } else { *n as f32 / total as f32 };

    // Day folders: most month folders hold day-number folders.
    let with_days = months.iter().filter(|m| dirs(m).iter().any(|(n, _)| is_day(n))).count();
    layout.day_folders = with_days * 2 > months.len();

    // Type folders, one level below the deepest dated folder.
    let leaves: Vec<PathBuf> = if layout.day_folders {
        months
            .iter()
            .flat_map(|m| dirs(m).into_iter().filter(|(n, _)| is_day(n)).map(|(_, p)| p))
            .take(120)
            .collect()
    } else {
        months.clone()
    };
    let mut with_types = 0;
    let mut with_cameras = false;
    let mut seen: [Vec<String>; 4] = Default::default();
    for leaf in &leaves {
        let mut any = false;
        for (n, _) in dirs(leaf) {
            let lower = n.to_lowercase();
            with_cameras |= CAMERA_BRANDS.iter().any(|b| lower.starts_with(b));
            for (i, (_, words)) in TYPE_WORDS.iter().enumerate() {
                if words.contains(&lower.as_str()) {
                    seen[i].push(n.clone());
                    any = true;
                }
            }
        }
        if any {
            with_types += 1;
        }
    }
    layout.type_folders = !leaves.is_empty() && with_types * 2 > leaves.len();
    // Camera folders only where some are already there: most days have none.
    layout.camera_folders = with_cameras;
    if layout.type_folders {
        let pick = |i: usize, dflt: &str| -> String {
            let mut names = seen[i].clone();
            names.sort();
            let mut best = (0, dflt.to_string());
            let mut j = 0;
            while j < names.len() {
                let k = names[j..].iter().take_while(|n| **n == names[j]).count();
                if k > best.0 {
                    best = (k, names[j].clone());
                }
                j += k;
            }
            best.1
        };
        let d = TypeNames::default();
        layout.type_names = TypeNames {
            image: pick(0, &d.image),
            video: pick(1, &d.video),
            audio: pick(2, &d.audio),
            pdf: pick(3, &d.pdf),
        };
    }

    // Keep the spelling of special folders that are already there.
    for (n, _) in &top {
        let lower = n.to_lowercase();
        if lower == "undated" || lower == "no date" || lower == "unknown date" {
            layout.undated = n.clone();
        } else if lower == "unsupported" || lower == "other files" {
            layout.unsupported = n.clone();
        } else if lower == "duplicates" {
            layout.duplicates = n.clone();
        }
    }

    Detected::Inferred {
        layout,
        share,
        years: years.iter().map(|(y, _)| *y).collect(),
    }
}
