//! Organize: sort folders and drives into one dated library, never losing a
//! file. See docs/organize.md for what was decided and why.
//!
//! The steps, each a command the UI calls in turn:
//! detect (what's in the destination) → scan (list sources, read dates) →
//! plan (decide every file; redone whenever a setting changes) → run (copy or
//! move, checking each copy) → check originals (safe to delete?) → trash.

pub mod camera;
pub mod dates;
pub mod fsx;
pub mod layout;
pub mod originals;
pub mod plan;
pub mod run;
pub mod scan;
pub mod view;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod e2e;

use plan::{Action, Options, Plan, Summary, Why};
use run::RunResult;
use scan::Scan;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};

#[derive(Default)]
struct Session {
    scan: Option<Scan>,
    plan: Option<Plan>,
    options: Option<Options>,
    run: Option<RunResult>,
}

#[derive(Default)]
pub struct OrganizeState {
    session: Arc<Mutex<Session>>,
    cancel: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
}

/// Clears the busy flag however the work ends.
struct Busy(Arc<AtomicBool>);

impl Busy {
    fn take(flag: &Arc<AtomicBool>) -> Result<Busy, String> {
        if flag.swap(true, Ordering::SeqCst) {
            return Err("Organize is still working. Stop it first.".into());
        }
        Ok(Busy(flag.clone()))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn organize_detect(dest: String) -> layout::Detected {
    layout::detect(Path::new(&dest))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanInfo {
    pub sources: Vec<view::SourceInfo>,
    pub files: u64,
    pub bytes: u64,
    pub dest_files: u64,
    pub dest_bytes: u64,
    pub unlisted: Vec<PathBuf>,
}

#[tauri::command]
pub async fn organize_scan(
    app: AppHandle,
    state: State<'_, OrganizeState>,
    sources: Vec<String>,
    dest: String,
) -> Result<ScanInfo, String> {
    let busy = Busy::take(&state.busy)?;
    state.cancel.store(false, Ordering::SeqCst);
    let (session, cancel) = (state.session.clone(), state.cancel.clone());
    blocking(move || {
        let _busy = busy;
        let sources: Vec<PathBuf> = sources.iter().map(PathBuf::from).collect();
        let progress = |p: scan::ScanProgress| {
            let _ = app.emit("organize-scan", p);
        };
        let s = scan::scan(&sources, Path::new(&dest), &cancel, &progress);
        if cancel.load(Ordering::SeqCst) {
            return Err("Stopped.".into());
        }
        let info = scan_info(&s);
        let mut g = session.lock().map_err(|e| e.to_string())?;
        *g = Session { scan: Some(s), ..Default::default() };
        Ok(info)
    })
    .await
}

fn scan_info(s: &Scan) -> ScanInfo {
    ScanInfo {
        sources: view::sources(s),
        files: s.files.len() as u64,
        bytes: s.files.iter().map(|f| f.size).sum(),
        dest_files: s.dest_index.files,
        dest_bytes: s.dest_index.bytes,
        unlisted: s.unlisted.clone(),
    }
}

/// Choose (or change) the destination of the scanned folders. Reads what's
/// already in it; the sources aren't read again.
#[tauri::command]
pub async fn organize_set_dest(state: State<'_, OrganizeState>, dest: String) -> Result<ScanInfo, String> {
    let busy = Busy::take(&state.busy)?;
    state.cancel.store(false, Ordering::SeqCst);
    let (session, cancel) = (state.session.clone(), state.cancel.clone());
    blocking(move || {
        let _busy = busy;
        let mut g = session.lock().map_err(|e| e.to_string())?;
        let s = g.scan.as_mut().ok_or("Scan the folders first.")?;
        scan::set_dest(s, Path::new(&dest), &cancel);
        let info = scan_info(s);
        g.plan = None;
        g.run = None;
        Ok(info)
    })
    .await
}

#[tauri::command]
pub async fn organize_plan(state: State<'_, OrganizeState>, options: Options) -> Result<Summary, String> {
    let busy = Busy::take(&state.busy)?;
    let session = state.session.clone();
    blocking(move || {
        let _busy = busy;
        let mut g = session.lock().map_err(|e| e.to_string())?;
        let scan = g.scan.as_mut().ok_or("Scan the folders first.")?;
        let p = plan::plan(scan, &options);
        let summary = p.summary.clone();
        g.plan = Some(p);
        g.options = Some(options);
        g.run = None;
        Ok(summary)
    })
    .await
}

#[tauri::command]
pub async fn organize_run(app: AppHandle, state: State<'_, OrganizeState>) -> Result<RunResult, String> {
    let busy = Busy::take(&state.busy)?;
    state.cancel.store(false, Ordering::SeqCst);
    let (session, cancel) = (state.session.clone(), state.cancel.clone());
    blocking(move || {
        let _busy = busy;
        let mut g = session.lock().map_err(|e| e.to_string())?;
        let Session { scan: Some(scan), plan: Some(plan), options: Some(o), .. } = &*g else {
            return Err("Plan the run first.".into());
        };
        let mut progress = |p: &run::Progress| {
            let _ = app.emit("organize-run", p);
        };
        let r = run::execute(scan, plan, o.mode, &o.layout, &cancel, &mut progress)?;
        g.run = Some(r.clone());
        Ok(r)
    })
    .await
}

/// The folders the current plan writes into.
#[tauri::command]
pub async fn organize_folders(state: State<'_, OrganizeState>) -> Result<Vec<view::FolderRow>, String> {
    let session = state.session.clone();
    blocking(move || {
        let g = session.lock().map_err(|e| e.to_string())?;
        let (Some(scan), Some(plan), Some(o)) = (&g.scan, &g.plan, &g.options) else {
            return Err("Plan the run first.".into());
        };
        Ok(view::folders(scan, plan, &o.layout))
    })
    .await
}

/// A page of the files in one group of the current plan.
#[tauri::command]
pub async fn organize_files(
    state: State<'_, OrganizeState>,
    group: String,
    offset: usize,
    limit: usize,
) -> Result<view::FilePage, String> {
    let session = state.session.clone();
    blocking(move || {
        let g = session.lock().map_err(|e| e.to_string())?;
        let (Some(scan), Some(plan)) = (&g.scan, &g.plan) else {
            return Err("Plan the run first.".into());
        };
        Ok(view::files(scan, plan, &group, offset, limit.min(1000)))
    })
    .await
}

#[tauri::command]
pub fn organize_disk(path: String) -> view::DiskInfo {
    view::disk(Path::new(&path))
}

/// Source folders this destination's organizes put in the Trash.
#[tauri::command]
pub fn organize_trashed(dest: String) -> Vec<originals::Trashed> {
    originals::in_trash(Path::new(&dest))
}

#[tauri::command]
pub fn organize_cancel(state: State<'_, OrganizeState>) {
    state.cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub async fn organize_undo(dest: String, id: String) -> Result<run::UndoResult, String> {
    blocking(move || {
        let dest = PathBuf::from(dest);
        if !originals::in_trash(&dest).is_empty() {
            return Err("Some originals are in the Trash. Put them back before undoing, or the only copies would go.".into());
        }
        run::undo(&dest, &id)
    })
    .await
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CheckProgress {
    source: usize,
    done: u64,
    total: u64,
}

fn reason_key(w: &Why) -> Option<&'static str> {
    Some(match w {
        Why::Excluded => "excluded",
        Why::PhotosLibrary => "photosLibrary",
        Why::Cloud => "cloud",
        Why::SidecarOff => "sidecarOff",
        Why::Unreadable => "unreadable",
        _ => return None,
    })
}

#[tauri::command]
pub async fn organize_check_originals(
    app: AppHandle,
    state: State<'_, OrganizeState>,
) -> Result<Vec<originals::Original>, String> {
    let busy = Busy::take(&state.busy)?;
    state.cancel.store(false, Ordering::SeqCst);
    let (session, cancel) = (state.session.clone(), state.cancel.clone());
    blocking(move || {
        let _busy = busy;
        let mut g = session.lock().map_err(|e| e.to_string())?;
        let Session { scan: Some(scan), plan, run, .. } = &mut *g else {
            return Err("Scan the folders first.".into());
        };
        Ok(check_all(scan, plan.as_ref(), run.as_ref(), &cancel, &mut |source, done, total| {
            let _ = app.emit("organize-check", CheckProgress { source, done, total });
        }))
    })
    .await
}

/// Check every source folder against the destination as it is now.
pub fn check_all(
    scan: &mut Scan,
    plan: Option<&Plan>,
    run: Option<&RunResult>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(usize, u64, u64),
) -> Vec<originals::Original> {
    let mut hints: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut reasons: HashMap<PathBuf, &'static str> = HashMap::new();
    for (i, f) in scan.files.iter().enumerate() {
        if let Some(Some(at)) = run.map(|r| r.placed.get(i).cloned().flatten()) {
            hints.insert(f.path.clone(), at);
        }
        match plan.map(|p| &p.actions[i]) {
            Some(Action::Leave(Why::AlreadyThere { at })) => {
                hints.entry(f.path.clone()).or_insert_with(|| at.clone());
            }
            Some(Action::Leave(w)) => {
                if let Some(k) = reason_key(w) {
                    reasons.insert(f.path.clone(), k);
                }
            }
            _ => {}
        }
    }
    let idx = scan::index_dest(&scan.dest, &scan.sources, cancel);
    let dest = scan.dest.clone();
    scan.sources
        .clone()
        .iter()
        .enumerate()
        .map(|(si, s)| {
            originals::check(s, &dest, &idx, &hints, &reasons, &mut scan.prints, cancel, &mut |d, t| progress(si, d, t))
        })
        .collect()
}

#[tauri::command]
pub async fn organize_trash(source: String, dest: String) -> Result<Vec<originals::Trashed>, String> {
    blocking(move || originals::to_trash(Path::new(&source), Path::new(&dest))).await
}

#[tauri::command]
pub async fn organize_put_back(source: String, dest: String) -> Result<u64, String> {
    blocking(move || originals::put_back(Path::new(&source), Path::new(&dest))).await
}
