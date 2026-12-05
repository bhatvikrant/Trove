use std::collections::hash_map::DefaultHasher;
use std::fs::FileTimes;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

/// Path to ffmpeg. Apps launched from Finder get a bare PATH
/// (/usr/bin:/bin:/usr/sbin:/sbin), so a Homebrew install isn't found by name;
/// check the usual Homebrew/MacPorts locations before falling back to PATH.
fn ffmpeg_bin() -> &'static str {
    static BIN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    BIN.get_or_init(|| {
        ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg", "/opt/local/bin/ffmpeg"]
            .iter()
            .find(|p| Path::new(p).exists())
            .map(|p| p.to_string())
            .unwrap_or_else(|| "ffmpeg".to_string())
    })
}

/// Deterministic on-disk location for a thumbnail, keyed by source path + mtime
/// + size so that edited files refresh and different sizes (thumb vs. preview)
/// cache separately.
pub fn thumb_file(cache_dir: &Path, src: &str, mtime: i64, size: u32) -> PathBuf {
    let mut h = DefaultHasher::new();
    src.hash(&mut h);
    mtime.hash(&mut h);
    size.hash(&mut h);
    cache_dir.join(format!("{:016x}.jpg", h.finish()))
}

/// Ensure a JPEG thumbnail exists for `src`, generating it if needed.
/// Returns the thumbnail path, or None if none could be produced.
pub fn ensure(
    cache_dir: &Path,
    src: &str,
    kind: &str,
    mtime: i64,
    size: u32,
) -> Option<PathBuf> {
    let out = thumb_file(cache_dir, src, mtime, size);
    if out.exists() {
        touch(&out);
        return Some(out);
    }
    std::fs::create_dir_all(cache_dir).ok()?;

    let ok = match kind {
        "image" => gen_image(src, &out, size),
        "video" => gen_video(src, &out, size),
        "audio" => gen_video(src, &out, size) || gen_quicklook(cache_dir, src, &out),
        _ => gen_quicklook(cache_dir, src, &out),
    };

    if ok && out.exists() {
        Some(out)
    } else {
        None
    }
}

/// A square crop around a normalized face box (top-left origin), cut from the
/// cached JPEG preview (so HEIC/RAW work too). Cached by path+mtime+box+size.
pub fn face_thumb(
    cache_dir: &Path,
    src: &str,
    mtime: i64,
    (x, y, w, h): (f64, f64, f64, f64),
    size: u32,
) -> Option<PathBuf> {
    let mut hasher = DefaultHasher::new();
    format!("face|{src}|{mtime}|{x:.4},{y:.4},{w:.4},{h:.4}|{size}").hash(&mut hasher);
    let out = cache_dir.join(format!("{:016x}.jpg", hasher.finish()));
    if out.exists() {
        touch(&out);
        return Some(out);
    }
    let preview = ensure(cache_dir, src, "image", mtime, 2560)?;
    let m = 0.3;
    let cx = (x - w * m).max(0.0);
    let cy = (y - h * m).max(0.0);
    let cw = (w * (1.0 + 2.0 * m)).min(1.0 - cx).max(0.01);
    let ch = (h * (1.0 + 2.0 * m)).min(1.0 - cy).max(0.01);
    let vf = format!(
        "crop=iw*{cw}:ih*{ch}:iw*{cx}:ih*{cy},scale={size}:{size}",
        cw = cw,
        ch = ch,
        cx = cx,
        cy = cy,
        size = size
    );
    let ok = Command::new(ffmpeg_bin())
        .args([
            "-y",
            "-loglevel",
            "error",
            "-i",
            &preview.to_string_lossy(),
            "-vf",
            &vf,
            "-frames:v",
            "1",
            &out.to_string_lossy(),
        ])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if ok && out.exists() {
        Some(out)
    } else {
        None
    }
}

/// Downscale an image (incl. HEIC/RAW) with macOS `sips`.
fn gen_image(src: &str, out: &Path, size: u32) -> bool {
    Command::new("sips")
        .args([
            "-Z",
            &size.to_string(),
            "-s",
            "format",
            "jpeg",
            src,
            "--out",
            &out.to_string_lossy(),
        ])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Grab a representative frame (or embedded album art) with ffmpeg.
fn gen_video(src: &str, out: &Path, size: u32) -> bool {
    let scale = format!("scale={}:-2:force_original_aspect_ratio=decrease", size);
    let run = |args: &[&str]| {
        Command::new(ffmpeg_bin())
            .args(args)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    };
    let out_s = out.to_string_lossy().to_string();
    // Seek a little in to skip black intro frames; fall back to frame 0.
    run(&[
        "-y", "-loglevel", "error", "-ss", "1", "-i", src, "-frames:v", "1", "-vf", &scale,
        &out_s,
    ]) && out.exists()
        || run(&[
            "-y", "-loglevel", "error", "-i", src, "-frames:v", "1", "-vf", &scale, &out_s,
        ]) && out.exists()
}

/// Fall back to macOS QuickLook, which renders PDFs and many other types.
fn gen_quicklook(cache_dir: &Path, src: &str, out: &Path) -> bool {
    let tmpdir = cache_dir.join(".qltmp");
    let _ = std::fs::create_dir_all(&tmpdir);
    let ok = Command::new("qlmanage")
        .args(["-t", "-s", "512", "-o", &tmpdir.to_string_lossy(), src])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ok {
        return false;
    }
    // qlmanage writes "<filename-with-ext>.png" into the output directory.
    let base = Path::new(src)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let produced = tmpdir.join(format!("{}.png", base));
    if !produced.exists() {
        return false;
    }
    let converted = Command::new("sips")
        .args([
            "-s",
            "format",
            "jpeg",
            &produced.to_string_lossy(),
            "--out",
            &out.to_string_lossy(),
        ])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    let _ = std::fs::remove_file(&produced);
    converted && out.exists()
}

// ---------------------------------------------------------------------------
// Cache eviction
//
// Why a size cap and not "delete what the index doesn't reference":
//
// Cache keys are hashes of source path + mtime + size, and `assets` is replaced
// wholesale whenever a different folder is opened. So the obvious prune —
// "delete every file whose key isn't derivable from a live `assets` row" —
// has two problems, one fatal:
//
//  1. It can't be computed honestly. The key includes the pixel size, which the
//     *frontend* picks per call (get_thumb clamps to 48..=1024, get_face_thumb
//     to 48..=512, get_preview is a fixed 2560). Reconstructing the live key set
//     means hashing every asset at ~1000 sizes, plus every row of `faces` at
//     ~470 sizes, every run. Worse, it fails silently: widen a clamp or add a
//     caller with a new size, and that caller's fresh thumbnails become
//     "unreferenced" and get deleted as fast as they're made.
//
//  2. Pruning on a folder switch throws away work the user is about to want
//     again. Switch to a folder, switch back, and every thumbnail has to be
//     regenerated through sips/ffmpeg — the exact cost the cache exists to
//     avoid, and the thing that used to make opening a big folder crawl.
//
// The obvious repair for (2) is to reconcile against `recents` instead of
// `assets`, so thumbnails of other folders you still open are spared. That is
// at least *possible* — the key hashes the source path, not the file's
// contents, so a folder's keys can be recomputed by walking it. It still isn't
// worth doing. Recomputing a folder's key set means hashing every file in it at
// every size a caller might ask for (~1000 each), and `recents` here holds
// entries of 85k and 967k files; walking the latter alone didn't finish in two
// minutes. And it gets the answer wrong exactly where it matters: three of the
// six folders in `recents` on this machine live on an external drive that is
// currently unmounted, so a reconcile can't see their files and would classify
// every one of their thumbnails as garbage — purging the cache for the drive
// you're most likely to plug back in.
//
// A byte budget sidesteps both. It never has to know what references a file,
// so it cannot mistakenly decide a live thumbnail is garbage; thumbnails from
// folders you still switch between stay resident as long as they fit; and the
// cache is bounded no matter how many folders are opened over the app's life.
// The whole directory is derived data, so the worst case of evicting too
// eagerly is one `sips`/`ffmpeg` run the next time that image is on screen.
//
// Recency comes from mtime. A thumbnail's bytes are written once and never
// rewritten, so mtime starts as "when it was generated" and `touch` below
// advances it to "when it was last served" — atime would be the natural signal
// but it isn't reliable enough on macOS to delete files on.

/// How large the thumbnail cache may grow before the oldest entries are
/// dropped. Roughly 40k grid thumbnails, or a few thousand full previews.
pub const CACHE_BUDGET_BYTES: u64 = 1024 * 1024 * 1024;

/// Only re-stamp a cache hit once its mtime is this stale. Scrolling a grid
/// serves hundreds of thumbnails a second; without this, every one of them
/// would cost a write just to record that it was looked at.
const TOUCH_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// Mark a cache hit as recently used, cheaply (see `TOUCH_AFTER`).
fn touch(path: &Path) {
    let now = SystemTime::now();
    let stale = std::fs::metadata(path)
        .and_then(|md| md.modified())
        .map(|m| now.duration_since(m).map(|age| age >= TOUCH_AFTER).unwrap_or(false))
        .unwrap_or(false);
    if !stale {
        return;
    }
    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(path) {
        let _ = f.set_times(FileTimes::new().set_modified(now));
    }
}

/// What a sweep did, for logging.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Evicted {
    pub files: u64,
    pub bytes: u64,
    /// Cache size after the sweep.
    pub kept_bytes: u64,
}

/// Drop the least recently used thumbnails until the cache fits in `budget`.
///
/// Only touches `*.jpg` directly inside `cache_dir` — i.e. exactly the files
/// `thumb_file` and `face_thumb` create. The index database lives in the parent
/// directory and is never visited; `.qltmp` is a directory and so is skipped.
pub fn evict(cache_dir: &Path, budget: u64) -> Evicted {
    let entries = match std::fs::read_dir(cache_dir) {
        Ok(e) => e,
        Err(_) => return Evicted::default(),
    };

    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("jpg") {
            continue;
        }
        let md = match entry.metadata() {
            Ok(md) if md.is_file() => md,
            _ => continue,
        };
        let used = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        total += md.len();
        files.push((used, md.len(), path));
    }

    if total <= budget {
        return Evicted {
            kept_bytes: total,
            ..Default::default()
        };
    }

    // Oldest first, so the files we delete are the ones least recently served.
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut done = Evicted {
        kept_bytes: total,
        ..Default::default()
    };
    for (_, len, path) in files {
        if done.kept_bytes <= budget {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            done.files += 1;
            done.bytes += len;
            done.kept_bytes = done.kept_bytes.saturating_sub(len);
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, bytes: usize, age_secs: u64) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, vec![b'x'; bytes]).unwrap();
        let when = SystemTime::now() - Duration::from_secs(age_secs);
        let f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
        f.set_times(FileTimes::new().set_modified(when)).unwrap();
        p
    }

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("trove-thumbs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn under_budget_keeps_everything() {
        let dir = tmpdir("under");
        write(&dir, "a.jpg", 100, 0);
        write(&dir, "b.jpg", 100, 999);
        let got = evict(&dir, 1000);
        assert_eq!(got.files, 0);
        assert_eq!(got.kept_bytes, 200);
        assert!(dir.join("b.jpg").exists());
    }

    #[test]
    fn evicts_oldest_first_until_it_fits() {
        let dir = tmpdir("lru");
        write(&dir, "old.jpg", 100, 3000);
        write(&dir, "mid.jpg", 100, 2000);
        write(&dir, "new.jpg", 100, 10);
        let got = evict(&dir, 150);
        assert_eq!((got.files, got.bytes, got.kept_bytes), (2, 200, 100));
        assert!(!dir.join("old.jpg").exists());
        assert!(!dir.join("mid.jpg").exists());
        assert!(dir.join("new.jpg").exists(), "most recently used survives");
    }

    #[test]
    fn leaves_non_thumbnails_and_subdirs_alone() {
        let dir = tmpdir("safety");
        write(&dir, "thumb.jpg", 500, 3000);
        write(&dir, "index.sqlite", 500, 3000);
        std::fs::create_dir_all(dir.join(".qltmp")).unwrap();
        write(&dir.join(".qltmp"), "leftover.jpg", 500, 3000);
        let got = evict(&dir, 0);
        assert_eq!(got.files, 1, "only the top-level .jpg is a candidate");
        assert!(!dir.join("thumb.jpg").exists());
        assert!(dir.join("index.sqlite").exists(), "never touches the index");
        assert!(dir.join(".qltmp/leftover.jpg").exists());
    }

    #[test]
    fn touch_refreshes_only_stale_hits() {
        let dir = tmpdir("touch");
        let fresh = write(&dir, "fresh.jpg", 10, 60);
        let stale = write(&dir, "stale.jpg", 10, TOUCH_AFTER.as_secs() + 60);
        let fresh_before = std::fs::metadata(&fresh).unwrap().modified().unwrap();
        touch(&fresh);
        touch(&stale);
        assert_eq!(
            std::fs::metadata(&fresh).unwrap().modified().unwrap(),
            fresh_before,
            "a recent hit costs no write"
        );
        let stale_age = SystemTime::now()
            .duration_since(std::fs::metadata(&stale).unwrap().modified().unwrap())
            .unwrap();
        assert!(stale_age < Duration::from_secs(60), "stale hit was re-stamped");
    }

    #[test]
    fn missing_directory_is_not_an_error() {
        assert_eq!(evict(Path::new("/nonexistent/trove/thumbs"), 10), Evicted::default());
    }
}
