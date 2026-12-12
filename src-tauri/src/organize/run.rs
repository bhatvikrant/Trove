//! Carry out a plan: copy (or move) each file, check every copy against its
//! original, and log each step so the run can be undone.
//!
//! A copy is written to a hidden `.name.trove-part` file, read back from the
//! disk and compared, and only then renamed into place without overwriting.
//! So the library never holds half a file, and never loses one to a name clash.
//! A stopped run is resumed by planning again: whatever was copied is found
//! "already there".

use super::fsx;
use super::layout::{self, Manifest, RunRecord, MANIFEST};
use super::plan::{after_key, Action, Mode, Plan, Tally, Why};
use super::scan::Scan;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum LogLine {
    Start { id: String, date: String, mode: Mode, dest: PathBuf, sources: Vec<PathBuf>, new_manifest: bool },
    Mkdir { path: PathBuf },
    Copy { src: PathBuf, dst: PathBuf, size: u64, mtime: i64 },
    /// `across`: copied to another disk, then the original deleted.
    Move { src: PathBuf, dst: PathBuf, size: u64, mtime: i64, across: bool },
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub done_files: u64,
    pub total_files: u64,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub current: String,
    pub bytes_per_sec: f64,
    /// Where each file has ended up so far, as in the plan summary's `after`.
    pub after: BTreeMap<String, Tally>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub path: PathBuf,
    pub error: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    pub id: String,
    pub after: BTreeMap<String, Tally>,
    pub written: Tally,
    pub failures: Vec<Failure>,
    /// Why the run stopped early: "cancelled", "full" or "gone". None when it
    /// finished. A stopped run continues from where it was by running again.
    pub stopped: Option<String>,
    pub secs: f64,
    /// Where each source file is in the destination now (by index), for
    /// checking the originals.
    #[serde(skip)]
    pub placed: Vec<Option<PathBuf>>,
}

/// How often progress goes to the UI. Tests hear about every file.
const EMIT_EVERY: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 150 });

pub fn trove_dir(dest: &Path) -> PathBuf {
    dest.join(".trove")
}

fn mtime_of(md: &fs::Metadata) -> i64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Held while a run writes into a destination, so two Macs (or two windows)
/// can't organize into one folder at once.
pub struct Lock(PathBuf);

impl Lock {
    pub fn take(dest: &Path) -> Result<Lock, String> {
        let dir = trove_dir(dest);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("organize.lock");
        let host = hostname();
        let me = format!("{}\n{}", std::process::id(), host);
        for _ in 0..2 {
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut f) => {
                    f.write_all(me.as_bytes()).map_err(|e| e.to_string())?;
                    return Ok(Lock(path));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    let held = fs::read_to_string(&path).unwrap_or_default();
                    let mut lines = held.lines();
                    let pid: i32 = lines.next().and_then(|p| p.parse().ok()).unwrap_or(0);
                    let their_host = lines.next().unwrap_or("");
                    // kill(pid, 0) checks a process exists. EPERM means it does
                    // but isn't ours to signal. Our own pid is a lock this
                    // process left behind: one Trove runs one organize at a time.
                    let alive = pid > 0
                        && pid != std::process::id() as i32
                        && (unsafe { libc::kill(pid, 0) } == 0
                            || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM));
                    if their_host != host || alive {
                        let who = if their_host == host { "this Mac".to_string() } else { format!("“{their_host}”") };
                        return Err(format!("Trove on {who} is organizing into this folder right now."));
                    }
                    // Left by a run that crashed on this Mac.
                    let _ = fs::remove_file(&path);
                }
                Err(e) => return Err(e.to_string()),
            }
        }
        Err("Couldn't take the organize lock.".into())
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn hostname() -> String {
    let mut buf = [0u8; 256];
    let r = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
    if r != 0 {
        return String::new();
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).to_string()
}

struct Log(File);

impl Log {
    fn line(&mut self, l: &LogLine) -> io::Result<()> {
        let mut s = serde_json::to_string(l).map_err(io::Error::other)?;
        s.push('\n');
        // Into the OS straight away, so a crash of Trove loses nothing; onto
        // the disk with each batch of copies (see `Batch`).
        self.0.write_all(s.as_bytes())
    }
}

/// Copies waiting to be made durable. Syncing each file as it's written
/// costs about 5 ms a file (two fsyncs, 10 ms), most of a small photo's copy
/// time. So copies are synced in batches: every few seconds, the OS is told
/// to write everything, each file in the batch is fsynced (quick once the
/// writes are under way), and the drive is asked to empty its own cache.
/// Only then are originals of a move across disks deleted.
struct Batch {
    /// File index, the copy, and the original to delete (moves across disks).
    files: Vec<(usize, PathBuf, Option<PathBuf>)>,
    since: Instant,
}

impl Batch {
    fn new() -> Batch {
        Batch { files: Vec::new(), since: Instant::now() }
    }

    fn due(&self) -> bool {
        self.files.len() >= 500 || (!self.files.is_empty() && self.since.elapsed() > Duration::from_secs(3))
    }

    /// Make the batch durable, then delete the originals it was holding.
    /// Returns the copies that couldn't be saved (a disk that filled or went
    /// away while the OS was still writing): those are removed and count as
    /// not copied, and their originals stay.
    fn settle(&mut self, log: &mut Log, failures: &mut Vec<Failure>, srcs: &[PathBuf]) -> Vec<(usize, io::Error)> {
        unsafe { libc::sync() };
        let mut ok = Vec::with_capacity(self.files.len());
        let mut bad = Vec::new();
        for (i, dst, src) in self.files.drain(..) {
            match File::open(&dst).and_then(|f| f.sync_all()) {
                Ok(()) => ok.push(src),
                Err(e) => {
                    let _ = fs::remove_file(&dst);
                    failures.push(Failure {
                        path: srcs[i].clone(),
                        error: format!("The copy couldn't be saved to the disk, so it was removed and the original stays: {e}"),
                    });
                    bad.push((i, e));
                }
            }
        }
        let _ = log.0.sync_data();
        full_fsync(&log.0);
        for src in ok.into_iter().flatten() {
            if let Err(e) = fs::remove_file(&src) {
                failures.push(Failure { path: src, error: format!("Copied, but the original couldn't be removed: {e}") });
            }
        }
        self.since = Instant::now();
        bad
    }
}

/// Ask the drive itself to write out its cache. fsync alone stops at the
/// drive, which may still lose its cache in a power cut.
fn full_fsync(f: &File) {
    #[cfg(target_os = "macos")]
    unsafe {
        use std::os::fd::AsRawFd;
        libc::fcntl(f.as_raw_fd(), libc::F_FULLFSYNC);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = f.sync_all();
}

/// Make `dir` and any missing parents, logging each one made.
fn make_dirs(dir: &Path, log: &mut Log) -> io::Result<()> {
    let mut missing = Vec::new();
    let mut d = Some(dir);
    while let Some(p) = d {
        if p.exists() {
            break;
        }
        missing.push(p.to_path_buf());
        d = p.parent();
    }
    for p in missing.into_iter().rev() {
        match fs::create_dir(&p) {
            Ok(()) => log.line(&LogLine::Mkdir { path: p })?,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

enum Step {
    /// Where the file is now.
    Done(PathBuf),
    /// Identical bytes turned up at the target while running.
    AlreadyThere(PathBuf),
}

enum Fail {
    /// The original couldn't be read.
    Source(io::Error),
    /// Writing failed for this file only.
    Target(io::Error),
    /// Writing can't go on: the disk is full or gone.
    Stop(&'static str),
    Cancelled,
}

fn target_err(e: io::Error, dest: &Path) -> Fail {
    if e.kind() == io::ErrorKind::StorageFull || e.raw_os_error() == Some(libc::EDQUOT) {
        Fail::Stop("full")
    } else if !dest.exists() {
        Fail::Stop("gone")
    } else {
        Fail::Target(e)
    }
}

/// Copy `src` to a part file next to `to`, check it, rename it in. Returns the
/// final path, which is `to` or a numbered name if `to` appeared meanwhile.
fn copy_checked(
    src: &Path,
    to: &Path,
    dest: &Path,
    cancel: &AtomicBool,
    durable: bool,
    buf: &mut Vec<u8>,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<Step, Fail> {
    let parent = to.parent().unwrap_or(dest);
    let part = parent.join(format!(".{}.trove-part", to.file_name().unwrap_or_default().to_string_lossy()));
    let _ = fs::remove_file(&part);
    let mut input = File::open(src).map_err(Fail::Source)?;
    let md = input.metadata().map_err(Fail::Source)?;
    let mut out = OpenOptions::new().write(true).create_new(true).open(&part).map_err(|e| target_err(e, dest))?;
    let clean = |f: Fail| {
        let _ = fs::remove_file(&part);
        f
    };
    if buf.len() < 4 << 20 {
        buf.resize(4 << 20, 0);
    }
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(clean(Fail::Cancelled));
        }
        let n = match input.read(buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(clean(Fail::Source(e))),
        };
        out.write_all(&buf[..n]).map_err(|e| clean(target_err(e, dest)))?;
        on_bytes(n as u64);
    }
    let mut times = FileTimes::new();
    if let Ok(m) = md.modified() {
        times = times.set_modified(m);
    }
    #[cfg(target_os = "macos")]
    if let Ok(c) = md.created() {
        use std::os::macos::fs::FileTimesExt;
        times = times.set_created(c);
    }
    let _ = out.set_times(times);
    if durable {
        out.sync_all().map_err(|e| clean(target_err(e, dest)))?;
    }
    drop(out);

    match fsx::same_bytes(src, &part, true) {
        Ok(true) => {}
        Ok(false) => return Err(clean(Fail::Target(io::Error::other("the copy didn't match the original")))),
        Err(e) => return Err(clean(target_err(e, dest))),
    }

    let mut target = to.to_path_buf();
    for k in 2.. {
        match fsx::rename_new(&part, &target) {
            Ok(()) => return Ok(Step::Done(target)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if fsx::same_bytes(src, &target, false).unwrap_or(false) {
                    let _ = fs::remove_file(&part);
                    return Ok(Step::AlreadyThere(target));
                }
                target = fsx::numbered(to, k);
            }
            Err(e) => return Err(clean(target_err(e, dest))),
        }
    }
    unreachable!()
}

pub fn new_id() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S-%3f").to_string()
}

pub fn execute(
    scan: &Scan,
    plan: &Plan,
    mode: Mode,
    layout: &layout::Layout,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&Progress),
) -> Result<RunResult, String> {
    let dest = &scan.dest;
    fs::create_dir_all(dest).map_err(|e| format!("Couldn't make the destination folder: {e}"))?;
    if let layout::Detected::Newer { app_version, .. } = layout::detect(dest) {
        return Err(format!("This library was organized by a newer Trove ({app_version}). Update Trove to add to it."));
    }
    // Everything that lands as a new copy needs room; a move on the same disk
    // doesn't. A little headroom, because a full disk is miserable to be on.
    let dest_dev = fsx::device(dest);
    let need: u64 = scan
        .files
        .iter()
        .zip(&plan.actions)
        .filter(|(f, a)| {
            matches!(a, Action::Write { .. }) && !(mode == Mode::Move && fsx::device(&f.path) == dest_dev)
        })
        .map(|(f, _)| f.size)
        .sum();
    if let Some(free) = fsx::free_space(dest) {
        let spare = (512u64 << 20).min(free / 10);
        if need > 0 && need + spare > free {
            return Err(format!(
                "Not enough space: this needs {} and {} is free on the destination.",
                bytes_text(need + spare),
                bytes_text(free)
            ));
        }
    }
    let _lock = Lock::take(dest)?;
    let id = new_id();
    let runs = trove_dir(dest).join("runs");
    fs::create_dir_all(&runs).map_err(|e| e.to_string())?;
    let log_path = runs.join(format!("{id}.jsonl"));
    let mut log = Log(OpenOptions::new().create(true).append(true).open(&log_path).map_err(|e| e.to_string())?);
    let new_manifest = !dest.join(MANIFEST).exists();
    log.line(&LogLine::Start {
        id: id.clone(),
        date: chrono::Local::now().to_rfc3339(),
        mode,
        dest: dest.clone(),
        sources: scan.sources.clone(),
        new_manifest,
    })
    .map_err(|e| e.to_string())?;

    let started = Instant::now();
    let mut p = Progress::default();
    let mut placed: Vec<Option<PathBuf>> = vec![None; scan.files.len()];
    let mut after: BTreeMap<String, Tally> = BTreeMap::new();
    let mut written = Tally::default();
    let mut failures = Vec::new();
    let mut stopped = None;
    for (f, a) in scan.files.iter().zip(&plan.actions) {
        match a {
            Action::Write { .. } => {
                p.total_files += 1;
                p.total_bytes += f.size;
            }
            Action::Leave(_) => {
                let t = after.entry(after_key(a).into()).or_default();
                t.files += 1;
                t.bytes += f.size;
            }
        }
    }
    for (i, a) in plan.actions.iter().enumerate() {
        placed[i] = match a {
            Action::Leave(Why::AlreadyThere { at }) => Some(at.clone()),
            _ => None,
        };
    }
    p.after = after.clone();
    progress(&p);

    let mut last_emit = Instant::now();
    let mut batch = Batch::new();
    let src_paths: Vec<PathBuf> = scan.files.iter().map(|f| f.path.clone()).collect();
    let mut buf = Vec::new();
    for (i, (f, a)) in scan.files.iter().zip(&plan.actions).enumerate() {
        let Action::Write { to, .. } = a else { continue };
        if cancel.load(Ordering::Relaxed) {
            stopped = Some("cancelled".to_string());
            break;
        }
        p.current = f.name.clone();
        let parent = to.parent().unwrap_or(dest);
        if let Err(e) = make_dirs(parent, &mut log) {
            match target_err(e, dest) {
                Fail::Stop(why) => {
                    stopped = Some(why.into());
                    break;
                }
                Fail::Target(e) => {
                    failures.push(Failure { path: f.path.clone(), error: e.to_string() });
                    continue;
                }
                _ => continue,
            }
        }
        let same_disk = mode == Mode::Move && fsx::device(&f.path).is_some() && fsx::device(&f.path) == fsx::device(parent);
        let base = p.done_bytes;
        let step: Result<Step, Fail> = if same_disk {
            // A move on one disk is a rename: nothing is copied, nothing to check.
            let mut target = to.clone();
            let mut k = 1;
            loop {
                match fsx::rename_new(&f.path, &target) {
                    Ok(()) => break Ok(Step::Done(target)),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                        if fsx::same_bytes(&f.path, &target, false).unwrap_or(false) {
                            break Ok(Step::AlreadyThere(target));
                        }
                        k += 1;
                        target = fsx::numbered(to, k);
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound && !f.path.exists() => break Err(Fail::Source(e)),
                    Err(e) => break Err(target_err(e, dest)),
                }
            }
        } else {
            let mut on_bytes = |n: u64| {
                p.done_bytes += n;
                if last_emit.elapsed() > EMIT_EVERY {
                    last_emit = Instant::now();
                    p.bytes_per_sec = p.done_bytes as f64 / started.elapsed().as_secs_f64().max(0.001);
                    progress(&p);
                }
            };
            copy_checked(&f.path, to, dest, cancel, false, &mut buf, &mut on_bytes)
        };
        p.done_bytes = base + f.size;
        p.done_files += 1;
        let key: String = match step {
            Ok(Step::Done(at)) => {
                let md = fs::metadata(&at).ok();
                let mtime = md.as_ref().map(mtime_of).unwrap_or(0);
                let line = match mode {
                    Mode::Copy => LogLine::Copy { src: f.path.clone(), dst: at.clone(), size: f.size, mtime },
                    Mode::Move => LogLine::Move { src: f.path.clone(), dst: at.clone(), size: f.size, mtime, across: !same_disk },
                };
                if let Err(e) = log.line(&line) {
                    failures.push(Failure { path: f.path.clone(), error: format!("Couldn't write the run log: {e}") });
                    stopped = Some("gone".into());
                    break;
                }
                // A move across disks deletes the original once its batch is
                // safely on the disk.
                let original = (mode == Mode::Move && !same_disk).then(|| f.path.clone());
                batch.files.push((i, at.clone(), original));
                written.add_file(f.size);
                placed[i] = Some(at);
                after_key(a).into()
            }
            Ok(Step::AlreadyThere(at)) => {
                placed[i] = Some(at);
                "alreadyThere".into()
            }
            Err(Fail::Source(_)) if !scan.sources[f.source].exists() => {
                // The source drive went: stop, rather than call every file
                // left on it unreadable.
                stopped = Some("sourceGone".into());
                p.done_files -= 1;
                break;
            }
            Err(Fail::Source(e)) => {
                failures.push(Failure { path: f.path.clone(), error: e.to_string() });
                "unreadable".into()
            }
            Err(Fail::Target(e)) => {
                failures.push(Failure { path: f.path.clone(), error: e.to_string() });
                "failed".into()
            }
            Err(Fail::Stop(why)) => {
                stopped = Some(why.into());
                p.done_files -= 1;
                break;
            }
            Err(Fail::Cancelled) => {
                stopped = Some("cancelled".into());
                p.done_files -= 1;
                break;
            }
        };
        let t = after.entry(key).or_default();
        t.files += 1;
        t.bytes += f.size;
        if batch.due() {
            let bad = batch.settle(&mut log, &mut failures, &src_paths);
            if unsave(&bad, scan, plan, &mut placed, &mut after, &mut written, dest) {
                stopped = Some("full".into());
                break;
            }
        }
        p.after = after.clone();
        if last_emit.elapsed() > EMIT_EVERY {
            last_emit = Instant::now();
            p.bytes_per_sec = p.done_bytes as f64 / started.elapsed().as_secs_f64().max(0.001);
            progress(&p);
        }
    }
    // However the run ended, what was copied is made durable (if the disk is
    // gone this fails, and no original is deleted).
    let bad = batch.settle(&mut log, &mut failures, &src_paths);
    if unsave(&bad, scan, plan, &mut placed, &mut after, &mut written, dest) && stopped.is_none() {
        stopped = Some("full".into());
    }
    if stopped.as_deref() == Some("full") && !dest.exists() {
        stopped = Some("gone".into());
    }
    p.after = after.clone();
    progress(&p);

    // The library file: layout and a line for this run.
    let mut manifest = match layout::detect(dest) {
        layout::Detected::Trove { manifest } => manifest,
        _ => Manifest::new(layout.clone()),
    };
    let undated = after.get("undated").map(|t| t.files).unwrap_or(0);
    manifest.runs.push(RunRecord {
        id: id.clone(),
        date: chrono::Local::now().to_rfc3339(),
        app_version: env!("CARGO_PKG_VERSION").into(),
        mode: match mode { Mode::Copy => "copy", Mode::Move => "move" }.into(),
        sources: scan.sources.iter().map(|s| s.to_string_lossy().to_string()).collect(),
        added: written.files,
        skipped: after.get("alreadyThere").map(|t| t.files).unwrap_or(0),
        undated,
    });
    manifest.app_version = env!("CARGO_PKG_VERSION").into();
    if let Err(e) = manifest.write(dest) {
        failures.push(Failure { path: dest.join(MANIFEST), error: e.to_string() });
    }

    Ok(RunResult { id, after, written, failures, stopped, secs: started.elapsed().as_secs_f64(), placed })
}

/// Take copies that couldn't be saved back out of the tallies. True if the
/// disk is full (or gone), so the run should stop.
fn unsave(
    bad: &[(usize, io::Error)],
    scan: &Scan,
    plan: &Plan,
    placed: &mut [Option<PathBuf>],
    after: &mut BTreeMap<String, Tally>,
    written: &mut Tally,
    dest: &Path,
) -> bool {
    let mut stop = false;
    for (i, e) in bad {
        let size = scan.files[*i].size;
        placed[*i] = None;
        written.files -= 1;
        written.bytes -= size;
        if let Some(t) = after.get_mut(after_key(&plan.actions[*i])) {
            t.files -= 1;
            t.bytes -= size;
        }
        after.entry("failed".into()).or_default().add_file(size);
        stop |= matches!(target_err(io::Error::new(e.kind(), e.to_string()), dest), Fail::Stop(_))
            || e.raw_os_error() == Some(libc::ENOSPC);
    }
    stop
}

impl Tally {
    pub fn add_file(&mut self, bytes: u64) {
        self.files += 1;
        self.bytes += bytes;
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoResult {
    pub removed: u64,
    pub put_back: u64,
    /// Files changed since the run, so left alone.
    pub kept: Vec<PathBuf>,
    pub failures: Vec<Failure>,
}

pub fn read_log(dest: &Path, id: &str) -> Result<Vec<LogLine>, String> {
    let path = trove_dir(dest).join("runs").join(format!("{id}.jsonl"));
    let f = File::open(&path).map_err(|_| "There's no record of that run.".to_string())?;
    // A crash can leave a torn last line; everything before it stands.
    Ok(BufReader::new(f).lines().map_while(Result::ok).filter_map(|l| serde_json::from_str(&l).ok()).collect())
}

/// Reverse a run, newest step first. Copies are removed only if unchanged;
/// moved files go back where they were; folders the run made are removed if
/// they're empty.
pub fn undo(dest: &Path, id: &str) -> Result<UndoResult, String> {
    let _lock = Lock::take(dest)?;
    let lines = read_log(dest, id)?;
    let mut r = UndoResult::default();
    let unchanged = |dst: &Path, size: u64, mtime: i64| {
        fs::metadata(dst).map(|m| m.len() == size && mtime_of(&m) == mtime).unwrap_or(false)
    };
    let never = AtomicBool::new(false);
    for l in lines.iter().rev() {
        match l {
            LogLine::Copy { dst, size, mtime, .. } => {
                if !dst.exists() {
                    continue;
                }
                if unchanged(dst, *size, *mtime) {
                    match fs::remove_file(dst) {
                        Ok(()) => r.removed += 1,
                        Err(e) => r.failures.push(Failure { path: dst.clone(), error: e.to_string() }),
                    }
                } else {
                    r.kept.push(dst.clone());
                }
            }
            LogLine::Move { src, dst, across, .. } => {
                if !dst.exists() {
                    continue;
                }
                if src.exists() {
                    r.kept.push(dst.clone());
                    continue;
                }
                if let Some(p) = src.parent() {
                    let _ = fs::create_dir_all(p);
                }
                let res = if *across {
                    let src_root = src.parent().unwrap_or(Path::new("/"));
                    match copy_checked(dst, src, src_root, &never, true, &mut Vec::new(), &mut |_| {}) {
                        Ok(_) => fs::remove_file(dst).map_err(|e| e.to_string()),
                        Err(Fail::Source(e) | Fail::Target(e)) => Err(e.to_string()),
                        Err(Fail::Stop(w)) => Err(if w == "full" { "The disk is full.".into() } else { "The disk is gone.".into() }),
                        Err(Fail::Cancelled) => Err("Stopped.".into()),
                    }
                } else {
                    fsx::rename_new(dst, src).map_err(|e| e.to_string())
                };
                match res {
                    Ok(()) => r.put_back += 1,
                    Err(e) => r.failures.push(Failure { path: dst.clone(), error: e }),
                }
            }
            LogLine::Mkdir { path } => {
                let _ = fs::remove_file(path.join(".DS_Store"));
                let _ = fs::remove_dir(path);
            }
            LogLine::Start { .. } => {}
        }
    }
    // Take the run out of the library file; remove the file if the run made it.
    if let layout::Detected::Trove { mut manifest } = layout::detect(dest) {
        manifest.runs.retain(|run| run.id != id);
        let made_it = lines.iter().any(|l| matches!(l, LogLine::Start { new_manifest: true, .. }));
        if manifest.runs.is_empty() && made_it {
            let _ = fs::remove_file(dest.join(MANIFEST));
        } else {
            let _ = manifest.write(dest);
        }
    }
    let runs = trove_dir(dest).join("runs");
    let _ = fs::rename(runs.join(format!("{id}.jsonl")), runs.join(format!("{id}.undone.jsonl")));
    Ok(r)
}

fn bytes_text(b: u64) -> String {
    let gb = b as f64 / 1e9;
    if gb >= 1.0 { format!("{gb:.1} GB") } else { format!("{:.0} MB", b as f64 / 1e6) }
}
