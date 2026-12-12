//! Organize against real folders on disk. Every test checks the one rule that
//! matters most: no file is lost, and none is overwritten.

use super::layout::{self, Detected, MonthStyle, MANIFEST};
use super::originals::{self, Verdict};
use super::plan::{self, Action, Copies, Mode, Options, Why};
use super::run;
use super::scan::{self, Scan};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("trove_org_{}_{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

pub(super) fn put(p: &Path, bytes: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
}

/// A JPEG that's only an EXIF block: enough for the date reader.
fn jpeg_taken(at: &str) -> Vec<u8> {
    use exif::{Field, In, Tag, Value};
    let f = Field { tag: Tag::DateTimeOriginal, ifd_num: In::PRIMARY, value: Value::Ascii(vec![at.as_bytes().to_vec()]) };
    let mut w = exif::experimental::Writer::new();
    w.push_field(&f);
    let mut tiff = std::io::Cursor::new(Vec::new());
    w.write(&mut tiff, false).unwrap();
    let tiff = tiff.into_inner();
    let mut j = vec![0xFF, 0xD8, 0xFF, 0xE1];
    j.extend_from_slice(&((2 + 6 + tiff.len()) as u16).to_be_bytes());
    j.extend_from_slice(b"Exif\0\0");
    j.extend_from_slice(&tiff);
    j.extend_from_slice(&[0xFF, 0xD9]);
    j
}

/// A JPEG with a capture time and the camera's EXIF Make and Model.
fn jpeg_from(at: &str, make: &str, model: &str) -> Vec<u8> {
    use exif::{Field, In, Tag, Value};
    let ascii = |t, v: &str| Field { tag: t, ifd_num: In::PRIMARY, value: Value::Ascii(vec![v.as_bytes().to_vec()]) };
    let fields = [ascii(Tag::Make, make), ascii(Tag::Model, model), ascii(Tag::DateTimeOriginal, at)];
    let mut w = exif::experimental::Writer::new();
    for f in &fields {
        w.push_field(f);
    }
    let mut tiff = std::io::Cursor::new(Vec::new());
    w.write(&mut tiff, false).unwrap();
    let tiff = tiff.into_inner();
    let mut j = vec![0xFF, 0xD8, 0xFF, 0xE1];
    j.extend_from_slice(&((2 + 6 + tiff.len()) as u16).to_be_bytes());
    j.extend_from_slice(b"Exif\0\0");
    j.extend_from_slice(&tiff);
    j.extend_from_slice(&[0xFF, 0xD9]);
    j
}

/// An MP4 that's only `ftyp` and a `moov` holding a creation time and `extra`.
fn mp4_with(unix: i64, extra: &[u8]) -> Vec<u8> {
    let bx = |t: &[u8], body: &[u8]| {
        let mut b = ((8 + body.len()) as u32).to_be_bytes().to_vec();
        b.extend_from_slice(t);
        b.extend_from_slice(body);
        b
    };
    let mut mvhd = vec![0u8; 4];
    let t = (unix + 2_082_844_800) as u32;
    mvhd.extend_from_slice(&t.to_be_bytes());
    mvhd.extend_from_slice(&t.to_be_bytes());
    mvhd.extend_from_slice(&1000u32.to_be_bytes());
    mvhd.extend_from_slice(&1000u32.to_be_bytes());
    mvhd.resize(100, 0);
    let mut moov = bx(b"mvhd", &mvhd);
    moov.extend_from_slice(&bx(b"udta", extra));
    let mut f = bx(b"ftyp", b"mp42\0\0\0\0mp42isom");
    f.extend_from_slice(&bx(b"moov", &moov));
    f
}

pub(super) fn no_progress(_: scan::ScanProgress) {}

pub(super) fn scan_of(sources: &[&Path], dest: &Path) -> Scan {
    let srcs: Vec<PathBuf> = sources.iter().map(|p| p.to_path_buf()).collect();
    scan::scan(&srcs, dest, &AtomicBool::new(false), &no_progress)
}

pub(super) fn organize(sources: &[&Path], dest: &Path, o: &Options) -> (Scan, plan::Plan, run::RunResult) {
    let mut s = scan_of(sources, dest);
    let p = plan::plan(&mut s, o);
    let r = run::execute(&s, &p, o.mode, &o.layout, &AtomicBool::new(false), &mut |_| {}).unwrap();
    (s, p, r)
}

pub(super) fn files_under(root: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    scan::walk(root, &[], &AtomicBool::new(false), |w| {
        if let scan::Walked::File { path, .. } = w {
            v.push(path);
        }
    });
    v
}

/// Before and after must account for the same files and bytes.
pub(super) fn assert_balanced(s: &plan::Summary) {
    let before: u64 = s.before.values().map(|t| t.files).sum();
    let after: u64 = s.after.values().map(|t| t.files).sum();
    assert_eq!(before, after, "before {:?} after {:?}", s.before, s.after);
    assert_eq!(before, s.files.files);
    let bb: u64 = s.before.values().map(|t| t.bytes).sum();
    let ab: u64 = s.after.values().map(|t| t.bytes).sum();
    assert_eq!(bb, ab);
}

fn messy_folder(root: &Path) {
    put(&root.join("IMG_20161016_1.jpg"), b"photo one");
    put(&root.join("trip/VID_20161016_2.mp4"), b"video two, not a real mp4");
    put(&root.join("trip/scan.pdf"), b"%PDF undated");
    put(&root.join("old/archive.zip"), b"PK zip");
    put(&root.join(".DS_Store"), b"junk");
    put(&root.join("live/IMG_20161016_3.HEIC"), b"live photo");
    put(&root.join("live/IMG_20161016_3.MOV"), b"live video, no date of its own");
    put(&root.join("live/IMG_20161016_3.AAE"), b"edits");
}

#[test]
fn sorts_a_messy_folder_into_dated_folders() {
    let t = tmp("messy");
    let (src, dest) = (t.join("Phone Dump"), t.join("Library"));
    messy_folder(&src);
    let (_, p, r) = organize(&[&src], &dest, &Options::default());
    assert_balanced(&p.summary);
    assert!(r.failures.is_empty(), "{:?}", r.failures);
    assert_eq!(r.stopped, None);

    let day = dest.join("2016/10.october/16");
    for f in ["Images/IMG_20161016_1.jpg", "Videos/VID_20161016_2.mp4", "Images/IMG_20161016_3.HEIC",
              "Images/IMG_20161016_3.MOV", "Images/IMG_20161016_3.AAE"] {
        assert!(day.join(f).is_file(), "missing {f}");
    }
    assert!(dest.join("Undated/Phone Dump/trip/scan.pdf").is_file());
    assert!(dest.join("Unsupported/Phone Dump/old/archive.zip").is_file());
    assert!(!dest.join(".DS_Store").exists());
    assert_eq!(fs::read(day.join("Images/IMG_20161016_1.jpg")).unwrap(), b"photo one");
    // Copy mode: the originals are untouched.
    assert_eq!(files_under(&src).len(), 8);
    // Nothing half-written left behind.
    assert!(files_under(&dest).iter().all(|f| !f.to_string_lossy().ends_with(".trove-part")));

    match layout::detect(&dest) {
        Detected::Trove { manifest } => {
            assert_eq!(manifest.runs.len(), 1);
            assert_eq!(manifest.runs[0].added, 7);
            assert_eq!(manifest.format, layout::FORMAT);
        }
        d => panic!("expected a Trove library, got {d:?}"),
    }
}

#[test]
fn running_twice_adds_nothing() {
    let t = tmp("twice");
    let (src, dest) = (t.join("src"), t.join("dest"));
    messy_folder(&src);
    organize(&[&src], &dest, &Options::default());
    let before = files_under(&dest).len();
    let (_, p, r) = organize(&[&src], &dest, &Options::default());
    assert_eq!(p.summary.write.files, 0, "{:?}", p.summary.after);
    assert_eq!(p.summary.after["alreadyThere"].files, 7);
    assert_balanced(&p.summary);
    assert_eq!(r.written.files, 0);
    assert_eq!(files_under(&dest).len(), before);
}

#[test]
fn photo_date_comes_from_exif_before_the_name() {
    let t = tmp("exif");
    let (src, dest) = (t.join("src"), t.join("dest"));
    put(&src.join("IMG_20161016_7.jpg"), &jpeg_taken("2015:06:01 23:40:00"));
    organize(&[&src], &dest, &Options::default());
    assert!(dest.join("2015/06.june/01/Images/IMG_20161016_7.jpg").is_file());
}

#[test]
fn month_styles_round_trip() {
    for style in MonthStyle::ALL {
        for m in 1..=12 {
            assert_eq!(MonthStyle::parse(&style.folder(m)), Some((m, style)));
        }
    }
    assert_eq!(MonthStyle::NumDotName.folder(10), "10. October");
    assert_eq!(MonthStyle::parse("3 March"), Some((3, MonthStyle::NumName)));
}

#[test]
fn reads_a_hand_made_layout_and_adds_to_it() {
    let t = tmp("handmade");
    let (src, dest) = (t.join("src"), t.join("dest"));
    put(&dest.join("2017/03 March/a.jpg"), b"a");
    put(&dest.join("2018/11 November/b.jpg"), b"b");
    put(&dest.join("2018/12 December/c.jpg"), b"c");
    let Detected::Inferred { layout, years, .. } = layout::detect(&dest) else { panic!() };
    assert_eq!(layout.month_style, MonthStyle::NumName);
    assert!(!layout.day_folders && !layout.type_folders);
    assert_eq!(years, vec![2017, 2018]);

    put(&src.join("IMG_20170305_1.jpg"), b"new");
    put(&src.join("copy of b.jpg"), b"b");
    let o = Options { layout, ..Options::default() };
    let (_, p, _) = organize(&[&src], &dest, &o);
    assert!(dest.join("2017/03 March/IMG_20170305_1.jpg").is_file());
    assert_eq!(p.summary.after["alreadyThere"].files, 1);
    assert_eq!(p.summary.new_folders, 0);
}

#[test]
fn a_newer_library_file_is_not_written_to() {
    let t = tmp("newer");
    let (src, dest) = (t.join("src"), t.join("dest"));
    put(&src.join("IMG_20161016_1.jpg"), b"x");
    put(&dest.join(MANIFEST), br#"{"app":"Trove","appVersion":"9.0.0","format":99}"#);
    assert!(matches!(layout::detect(&dest), Detected::Newer { format: 99, .. }));
    let mut s = scan_of(&[&src], &dest);
    let o = Options::default();
    let p = plan::plan(&mut s, &o);
    let r = run::execute(&s, &p, o.mode, &o.layout, &AtomicBool::new(false), &mut |_| {});
    assert!(r.is_err());
    assert!(!dest.join("2016").exists());
}

#[test]
fn copies_among_sources_are_copied_once() {
    let t = tmp("copies");
    let (a, b, dest) = (t.join("a"), t.join("b"), t.join("dest"));
    put(&a.join("IMG_20161016_1.jpg"), b"same bytes");
    put(&b.join("backup/IMG_20161016_1 copy.jpg"), b"same bytes");
    let (_, p, _) = organize(&[&a, &b], &dest, &Options::default());
    assert_eq!(p.summary.after["copyOf"].files, 1);
    assert_eq!(files_under(&dest.join("2016")).len(), 1);

    let dest2 = t.join("dest2");
    let o = Options { copies: Copies::SetAside, ..Options::default() };
    organize(&[&a, &b], &dest2, &o);
    assert!(dest2.join("Duplicates/b/backup/IMG_20161016_1 copy.jpg").is_file());
}

#[test]
fn different_files_with_one_name_both_survive() {
    let t = tmp("clash");
    let (src, dest) = (t.join("src"), t.join("dest"));
    put(&src.join("cam1/IMG_20161016_1.jpg"), b"first camera");
    put(&src.join("cam2/IMG_20161016_1.jpg"), b"second camera");
    put(&dest.join("2016/10.october/16/Images/IMG_20161016_1.jpg"), b"already there, different");
    let (_, p, _) = organize(&[&src], &dest, &Options::default());
    assert_eq!(p.summary.renamed, 2);
    let dir = dest.join("2016/10.october/16/Images");
    assert_eq!(fs::read(dir.join("IMG_20161016_1.jpg")).unwrap(), b"already there, different");
    assert_eq!(fs::read(dir.join("IMG_20161016_1 (2).jpg")).unwrap(), b"first camera");
    assert_eq!(fs::read(dir.join("IMG_20161016_1 (3).jpg")).unwrap(), b"second camera");
}

#[test]
fn a_move_on_one_disk_renames_and_undo_puts_it_back() {
    let t = tmp("move");
    let (src, dest) = (t.join("src"), t.join("dest"));
    messy_folder(&src);
    let o = Options { mode: Mode::Move, ..Options::default() };
    let (_, _, r) = organize(&[&src], &dest, &o);
    assert!(r.failures.is_empty(), "{:?}", r.failures);
    // Only the junk is left behind.
    assert_eq!(files_under(&src), vec![src.join(".DS_Store")]);

    let u = run::undo(&dest, &r.id).unwrap();
    assert_eq!(u.put_back, 7);
    assert_eq!(files_under(&src).len(), 8);
    assert_eq!(fs::read(src.join("IMG_20161016_1.jpg")).unwrap(), b"photo one");
    assert!(!dest.join("2016").exists(), "folders the run made are gone");
    assert!(!dest.join(MANIFEST).exists(), "the run made the library file, so undo removes it");
}

#[test]
fn undo_keeps_a_copy_that_changed_since() {
    let t = tmp("undo");
    let (src, dest) = (t.join("src"), t.join("dest"));
    messy_folder(&src);
    put(&dest.join("2016/keep.jpg"), b"was here before");
    let (_, _, r) = organize(&[&src], &dest, &Options::default());
    let edited = dest.join("2016/10.october/16/Images/IMG_20161016_1.jpg");
    fs::write(&edited, b"edited after the run").unwrap();
    let u = run::undo(&dest, &r.id).unwrap();
    assert_eq!(u.removed, 6);
    assert_eq!(u.kept, vec![edited.clone()]);
    assert!(edited.is_file());
    assert!(dest.join("2016/keep.jpg").is_file());
    assert!(!dest.join("Unsupported").exists());
}

#[test]
fn a_stopped_run_finishes_by_running_again() {
    let t = tmp("resume");
    let (src, dest) = (t.join("src"), t.join("dest"));
    for i in 0..30 {
        put(&src.join(format!("IMG_20161016_{i:03}.jpg")), format!("photo {i}").as_bytes());
    }
    let o = Options::default();
    let mut s = scan_of(&[&src], &dest);
    let p = plan::plan(&mut s, &o);
    let cancel = AtomicBool::new(false);
    let r = run::execute(&s, &p, o.mode, &o.layout, &cancel, &mut |pr| {
        if pr.done_files >= 10 {
            cancel.store(true, Ordering::SeqCst);
        }
    })
    .unwrap();
    assert_eq!(r.stopped.as_deref(), Some("cancelled"));
    assert!(r.written.files >= 10 && r.written.files < 30);

    let (_, p2, r2) = organize(&[&src], &dest, &o);
    assert_eq!(p2.summary.after["alreadyThere"].files, r.written.files);
    assert_eq!(r.written.files + r2.written.files, 30);
    assert_eq!(files_under(&dest.join("2016")).len(), 30);
}

#[test]
fn originals_are_safe_only_when_every_file_has_a_copy() {
    let t = tmp("safe");
    let (src, dest) = (t.join("Old Phone (DO NOT DELETE)"), t.join("dest"));
    messy_folder(&src);
    let o = Options::default();
    let (mut s, p, r) = organize(&[&src], &dest, &o);
    let checks = super::check_all(&mut s, Some(&p), Some(&r), &AtomicBool::new(false), &mut |_, _, _| {});
    assert_eq!(checks[0].verdict, Verdict::Safe, "{:?}", checks[0].blockers);
    assert_eq!(checks[0].matched, 7);
    assert!(checks[0].name_says_keep);

    // A file that turned up after the scan has no copy.
    put(&src.join("later.jpg"), b"new since");
    let checks = super::check_all(&mut s, Some(&p), Some(&r), &AtomicBool::new(false), &mut |_, _, _| {});
    assert_eq!(checks[0].verdict, Verdict::NotYet);
    assert_eq!(checks[0].blockers[0].why, "notCopied");
    assert_eq!(checks[0].blockers[0].examples, vec![src.join("later.jpg")]);
}

#[test]
fn left_out_files_block_and_say_why() {
    let t = tmp("leftout");
    let (src, dest) = (t.join("src"), t.join("dest"));
    put(&src.join("song.mp3"), b"music");
    put(&src.join("IMG_20161016_1.jpg"), b"photo");
    put(&src.join("Photos Library.photoslibrary/originals/A/IMG_20161016_9.jpg"), b"in a library");
    put(&src.join("Photos Library.photoslibrary/database/Photos.sqlite"), b"albums and edits");
    let mut o = Options::default();
    o.include.retain(|k| k != "audio");
    let (mut s, p, r) = organize(&[&src], &dest, &o);
    assert_balanced(&p.summary);
    assert_eq!(p.summary.after["photosLibrary"].files, 2);
    let c = super::check_all(&mut s, Some(&p), Some(&r), &AtomicBool::new(false), &mut |_, _, _| {});
    let whys: Vec<&str> = c[0].blockers.iter().map(|b| b.why.as_str()).collect();
    assert_eq!(whys, vec!["excluded", "photosLibrary"]);

    // Copying the originals still leaves the library's own data: albums and
    // edits that aren't anywhere else.
    o.photos_originals = true;
    let (mut s, p, r) = organize(&[&src], &dest, &o);
    assert!(dest.join("2016/10.october/16/Images/IMG_20161016_9.jpg").is_file());
    let c = super::check_all(&mut s, Some(&p), Some(&r), &AtomicBool::new(false), &mut |_, _, _| {});
    let lib = c[0].blockers.iter().find(|b| b.why == "photosLibrary").unwrap();
    assert_eq!(lib.files, 1);
}

#[test]
fn an_unreadable_file_is_reported_not_lost() {
    use std::os::unix::fs::PermissionsExt;
    let t = tmp("unreadable");
    let (src, dest) = (t.join("src"), t.join("dest"));
    put(&src.join("IMG_20161016_1.jpg"), b"fine");
    let locked = src.join("IMG_20161016_2.jpg");
    put(&locked, b"locked file");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let (mut s, p, r) = organize(&[&src], &dest, &Options::default());
    assert_eq!(r.failures.len(), 1);
    assert_eq!(r.after["unreadable"].files, 1);
    let c = super::check_all(&mut s, Some(&p), Some(&r), &AtomicBool::new(false), &mut |_, _, _| {});
    assert_eq!(c[0].verdict, Verdict::NotYet);
    assert_eq!(c[0].blockers[0].why, "unreadable");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
}

#[test]
fn a_destination_inside_a_source_is_never_sorted_or_deleted() {
    let t = tmp("inside");
    let src = t.join("Drive");
    let dest = src.join("Organized");
    put(&src.join("IMG_20161016_1.jpg"), b"photo");
    let (mut s, p, r) = organize(&[&src], &dest, &Options::default());
    assert_eq!(p.summary.files.files, 1, "the destination isn't read as a source");
    let (_, p2, _) = organize(&[&src], &dest, &Options::default());
    assert_eq!(p2.summary.write.files, 0);
    let c = super::check_all(&mut s, Some(&p), Some(&r), &AtomicBool::new(false), &mut |_, _, _| {});
    assert_eq!(c[0].verdict, Verdict::DestInside);
}

#[test]
fn a_source_inside_the_destination_is_sorted_out_of_it() {
    let t = tmp("inbox");
    let dest = t.join("Library");
    let inbox = dest.join("Inbox");
    put(&inbox.join("IMG_20161016_1.jpg"), b"to sort");
    let o = Options { mode: Mode::Move, ..Options::default() };
    let (_, p, _) = organize(&[&inbox], &dest, &o);
    assert_eq!(p.summary.write.files, 1, "not 'already there' as itself");
    assert!(dest.join("2016/10.october/16/Images/IMG_20161016_1.jpg").is_file());
    assert!(!inbox.join("IMG_20161016_1.jpg").exists());
}

#[test]
fn plan_actions_cover_every_file() {
    let t = tmp("cover");
    let (src, dest) = (t.join("src"), t.join("dest"));
    messy_folder(&src);
    let mut s = scan_of(&[&src], &dest);
    let p = plan::plan(&mut s, &Options::default());
    assert_eq!(p.actions.len(), s.files.len());
    assert!(p.actions.iter().any(|a| matches!(a, Action::Leave(Why::Junk))));
}

/// Uses the real Trash, so it only runs when asked:
/// cargo test organize::tests::trash -- --ignored
#[test]
#[ignore]
fn trash_and_put_back() {
    let t = tmp("trash");
    let (src, dest) = (t.join("Trove trash test"), t.join("dest"));
    put(&src.join("IMG_20161016_1.jpg"), b"photo");
    fs::create_dir_all(&dest).unwrap();
    let recs = originals::to_trash(&src, &dest).unwrap();
    assert!(!src.exists());
    assert!(recs[0].in_trash.to_string_lossy().contains(".Trash"), "{:?}", recs[0].in_trash);
    assert_eq!(originals::in_trash(&dest).len(), 1);
    assert_eq!(originals::put_back(&src, &dest).unwrap(), 1);
    assert_eq!(fs::read(src.join("IMG_20161016_1.jpg")).unwrap(), b"photo");
    assert!(originals::in_trash(&dest).is_empty());
}

/// Scan and plan only, nothing written. `TROVE_DRY_RUN=/path` for a real
/// folder; else 5,000 generated files.
/// cargo test --release organize::tests::dry_run -- --ignored --nocapture
#[test]
#[ignore]
fn dry_run() {
    let t = tmp("dry");
    let src = match std::env::var("TROVE_DRY_RUN") {
        Ok(p) => PathBuf::from(p),
        Err(_) => {
            let s = t.join("gen");
            for i in 0..5000 {
                let day = 1 + i % 28;
                put(&s.join(format!("d{}/IMG_201610{day:02}_{i:05}.jpg", i % 50)), format!("photo {i}").as_bytes());
                if i % 10 == 0 {
                    put(&s.join(format!("d{}/IMG_201610{day:02}_{i:05}.AAE", i % 50)), b"edit");
                }
            }
            s
        }
    };
    let dest = t.join("dest");
    let started = std::time::Instant::now();
    let mut s = scan_of(&[&src], &dest);
    let scanned = started.elapsed();
    let p = plan::plan(&mut s, &Options::default());
    assert_balanced(&p.summary);
    let dated = s.files.iter().filter(|f| f.date.is_some()).count();
    let media = s.files.iter().filter(|f| matches!(f.kind, scan::Kind::Media(_))).count();
    let by_source = |src: super::dates::DateSource| s.files.iter().filter(|f| f.date.map(|d| d.1) == Some(src)).count();
    println!(
        "{} files, {} media, {} dated ({} metadata, {} name) · scan {:.2?} · plan {:.2?}",
        s.files.len(), media, dated,
        by_source(super::dates::DateSource::Metadata), by_source(super::dates::DateSource::FileName),
        scanned, started.elapsed() - scanned
    );
    println!("before {:?}", p.summary.before.iter().map(|(k, t)| (k, t.files)).collect::<Vec<_>>());
    println!("after  {:?}", p.summary.after.iter().map(|(k, t)| (k, t.files)).collect::<Vec<_>>());
    println!("new folders {} · renamed {} · unlisted {}", p.summary.new_folders, p.summary.renamed, p.summary.unlisted.len());
    for f in super::view::folders(&s, &p, &Options::default().layout).iter().take(40) {
        println!("  {} ({} files)", f.dir, f.files);
    }
}

#[test]
fn the_screen_sees_each_folder_and_file_group() {
    let t = tmp("view");
    let (src, dest) = (t.join("Phone Dump"), t.join("Library"));
    messy_folder(&src);
    put(&src.join("again/IMG_20161016_1.jpg"), b"photo one");
    let mut s = scan_of(&[&src], &dest);
    let o = Options::default();
    let p = plan::plan(&mut s, &o);

    let folders = super::view::folders(&s, &p, &o.layout);
    let day = folders.iter().find(|f| f.dir == "2016/10.october/16/Images").expect("the day's Images folder");
    assert_eq!((day.year, day.month, day.day, day.files, day.exists), (Some(2016), Some(10), Some(16), 4, false));
    let undated = folders.iter().find(|f| f.bucket == "undated").unwrap();
    assert_eq!((undated.dir.as_str(), undated.year), ("Undated/Phone Dump/trip", None));
    // Every file written is in exactly one folder.
    assert_eq!(folders.iter().map(|f| f.files).sum::<u64>(), p.summary.write.files);

    let page = |g: &str| super::view::files(&s, &p, g, 0, 100);
    assert_eq!(page("undated").total, 1);
    assert_eq!(page("unsupported").total, 1);
    let copies = page("copies");
    assert_eq!(copies.total, 1);
    assert!(copies.rows[0].of.as_ref().unwrap().ends_with("IMG_20161016_1.jpg"));
    assert_eq!(page("left").rows.iter().map(|r| r.why).collect::<Vec<_>>(), ["junk"]);
    // Paging.
    assert_eq!(super::view::files(&s, &p, "undated", 1, 100).rows.len(), 0);

    let d = super::view::disk(&dest.join("not/yet"));
    assert!(!d.exists && d.free.is_some() && d.device.is_some());
}

#[test]
fn the_destination_can_be_chosen_after_the_scan() {
    let t = tmp("setdest");
    let src = t.join("Pictures");
    messy_folder(&src);
    // An earlier library inside the folder being sorted.
    put(&src.join("Sorted/2016/10.october/16/Images/IMG_20161016_1.jpg"), b"photo one");
    let mut s = scan_of(&[&src], Path::new(""));
    assert_eq!(s.files.len(), 9);
    scan::set_dest(&mut s, &src.join("Sorted"), &AtomicBool::new(false));
    assert_eq!(s.files.len(), 8, "the library's own files aren't sources");
    let p = plan::plan(&mut s, &Options::default());
    assert_eq!(p.summary.after["alreadyThere"].files, 1);
}

/// GoPro and Insta360 footage gets a folder per camera inside the day, with
/// its thumbnails and proxies; a phone's photo from that day stays in Images.
#[test]
fn camera_folders_in_the_day() {
    let root = tmp("cameras");
    let src = root.join("card");
    let dest = root.join("Library");
    // 12 May 2024, 10:30 UTC: the same day in any zone a test runs in.
    let noon = 1_715_509_800;
    let gopro = b"hdlr....vide....GoPro H.265\0\x84\xedC3534250599797\0HERO13 Black\0\0";
    put(&src.join("DCIM/100GOPRO/GX010001.MP4"), &mp4_with(noon, gopro));
    put(&src.join("DCIM/100GOPRO/GL010001.LRV"), b"low-res proxy");
    put(&src.join("DCIM/100GOPRO/GX010001.THM"), b"thumbnail");
    put(&src.join("DCIM/100GOPRO/GP010002.JPG"), &jpeg_from("2024:05:12 10:31:00", "GoPro", "HERO13 Black"));
    // An Insta360 video that doesn't name its model, and a photo that does.
    put(&src.join("DCIM/Camera01/VID_20240512_103000_00_001.insv"), &mp4_with(noon, b"nothing to say"));
    put(&src.join("DCIM/Camera01/LRV_20240512_103000_01_001.lrv"), b"insta proxy");
    put(&src.join("DCIM/Camera01/IMG_20240512_103500_00_002.insp"), &jpeg_from("2024:05:12 10:35:00", "Arashi Vision", "Insta360 X4"));
    put(&src.join("phone/IMG_0001.jpg"), &jpeg_from("2024:05:12 11:00:00", "Apple", "iPhone 15 Pro"));

    let day = dest.join("2024/05.may/12");
    let mut s = scan_of(&[&src], &dest);
    let o = Options::default();
    assert!(o.layout.camera_folders, "on for a new library");
    let p = plan::plan(&mut s, &o);
    assert_balanced(&p.summary);
    let to = |name: &str| -> PathBuf {
        let i = s.files.iter().position(|f| f.name == name).unwrap_or_else(|| panic!("{name} not scanned"));
        match &p.actions[i] {
            Action::Write { to, .. } => to.strip_prefix(&day).unwrap_or(to).to_path_buf(),
            a => panic!("{name}: {a:?}"),
        }
    };
    let go = Path::new("GoPro HERO13 Black");
    assert_eq!(to("GX010001.MP4"), go.join("GX010001.MP4"));
    assert_eq!(to("GL010001.LRV"), go.join("GL010001.LRV"), "proxy follows its clip");
    assert_eq!(to("GX010001.THM"), go.join("GX010001.THM"));
    assert_eq!(to("GP010002.JPG"), go.join("GP010002.JPG"), "photos and videos together");
    let insta = Path::new("Insta360 X4");
    assert_eq!(to("VID_20240512_103000_00_001.insv"), insta.join("VID_20240512_103000_00_001.insv"), "model borrowed from the day's photo");
    assert_eq!(to("LRV_20240512_103000_01_001.lrv"), insta.join("LRV_20240512_103000_01_001.lrv"));
    assert_eq!(to("IMG_20240512_103500_00_002.insp"), insta.join("IMG_20240512_103500_00_002.insp"));
    assert_eq!(to("IMG_0001.jpg"), Path::new("Images/IMG_0001.jpg"));

    // Run it, and the library reads back as having camera folders even
    // without its library file.
    let r = run::execute(&s, &p, o.mode, &o.layout, &AtomicBool::new(false), &mut |_| {}).unwrap();
    assert!(r.failures.is_empty() && r.stopped.is_none());
    assert!(day.join("GoPro HERO13 Black/GL010001.LRV").is_file());
    fs::remove_file(dest.join(MANIFEST)).unwrap();
    match layout::detect(&dest) {
        Detected::Inferred { layout, .. } => assert!(layout.camera_folders),
        d => panic!("{d:?}"),
    }

    // Off: back to type folders, proxies still with their clips.
    let mut o = Options::default();
    o.layout.camera_folders = false;
    let mut s = scan_of(&[&src], &root.join("Other"));
    let p = plan::plan(&mut s, &o);
    let i = s.files.iter().position(|f| f.name == "GL010001.LRV").unwrap();
    let Action::Write { to, .. } = &p.actions[i] else { panic!() };
    assert!(to.ends_with("2024/05.may/12/Videos/GL010001.LRV"), "{}", to.display());
    let _ = fs::remove_dir_all(&root);
}
