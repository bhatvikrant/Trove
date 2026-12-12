//! End to end: real media made with ffmpeg and sips, messy folders, and real
//! disk images (APFS, case-sensitive APFS, exFAT) that fill up and get
//! unplugged mid-run. Every scenario checks, byte for byte, that no file was
//! lost and none overwritten.
//!
//! They need ffmpeg, sips and hdiutil, and take a minute, so they only run
//! when asked:
//!
//! ```bash
//! cargo test organize::e2e -- --ignored --test-threads=1
//! ```

use super::layout::{self, Detected, Layout, MonthStyle, MANIFEST};
use super::originals::{self, Verdict};
use super::plan::{self, Action, Mode, Options, Why};
use super::run::{self, RunResult};
use super::scan::Scan;
use super::tests::{assert_balanced, files_under, put, scan_of, tmp};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::hash::Hasher;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

// ---- Synthetic media ---------------------------------------------------------

fn sh(cmd: &str, args: &[&str]) {
    let out = Command::new(cmd).args(args).output().unwrap_or_else(|e| panic!("{cmd}: {e}"));
    assert!(out.status.success(), "{cmd} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

struct Media {
    dir: PathBuf,
    base_jpeg: Vec<u8>,
    n: std::cell::Cell<u32>,
}

impl Media {
    fn new(dir: &Path) -> Media {
        fs::create_dir_all(dir).unwrap();
        let base = dir.join("base.jpg");
        sh("ffmpeg", &["-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=s=96x64", "-frames:v", "1", base.to_str().unwrap()]);
        Media { dir: dir.to_path_buf(), base_jpeg: fs::read(base).unwrap(), n: std::cell::Cell::new(0) }
    }

    fn unique(&self) -> u32 {
        self.n.set(self.n.get() + 1);
        self.n.get()
    }

    /// A real JPEG, with DateTimeOriginal if given, and a comment that makes
    /// its bytes unique.
    fn jpeg(&self, taken: Option<&str>) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8];
        if let Some(at) = taken {
            use exif::{Field, In, Tag, Value};
            let f = Field { tag: Tag::DateTimeOriginal, ifd_num: In::PRIMARY, value: Value::Ascii(vec![at.as_bytes().to_vec()]) };
            let mut w = exif::experimental::Writer::new();
            w.push_field(&f);
            let mut tiff = std::io::Cursor::new(Vec::new());
            w.write(&mut tiff, false).unwrap();
            let tiff = tiff.into_inner();
            out.extend_from_slice(&[0xFF, 0xE1]);
            out.extend_from_slice(&((2 + 6 + tiff.len()) as u16).to_be_bytes());
            out.extend_from_slice(b"Exif\0\0");
            out.extend_from_slice(&tiff);
        }
        let c = format!("synthetic {}", self.unique());
        out.extend_from_slice(&[0xFF, 0xFE]);
        out.extend_from_slice(&((2 + c.len()) as u16).to_be_bytes());
        out.extend_from_slice(c.as_bytes());
        out.extend_from_slice(&self.base_jpeg[2..]);
        out
    }

    /// A real HEIC, converted by sips from a JPEG with that EXIF date.
    fn heic(&self, taken: &str) -> Vec<u8> {
        let k = self.unique();
        let (j, h) = (self.dir.join(format!("h{k}.jpg")), self.dir.join(format!("h{k}.heic")));
        fs::write(&j, self.jpeg(Some(taken))).unwrap();
        sh("sips", &["-s", "format", "heic", j.to_str().unwrap(), "--out", h.to_str().unwrap()]);
        fs::read(h).unwrap()
    }

    /// A real QuickTime movie with an `mvhd` creation time (UTC) and, if
    /// given, where it was filmed.
    fn mov(&self, created_utc: Option<&str>, location: Option<&str>) -> Vec<u8> {
        let k = self.unique();
        let out = self.dir.join(format!("v{k}.mov"));
        let comment = format!("comment=clip {k}");
        let mut args = vec!["-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=s=64x48:d=0.2", "-c:v", "mpeg4", "-metadata", &comment];
        let ct;
        if let Some(c) = created_utc {
            ct = format!("creation_time={c}");
            args.extend(["-metadata", &ct]);
        }
        let loc;
        if let Some(l) = location {
            loc = format!("location={l}");
            args.extend(["-metadata", &loc]);
        }
        args.push(out.to_str().unwrap());
        sh("ffmpeg", &args);
        fs::read(out).unwrap()
    }

    fn png(&self) -> Vec<u8> {
        let k = self.unique();
        let out = self.dir.join(format!("p{k}.png"));
        let color = format!("color=c=0x{:06x}:s=32x32", k * 7919);
        sh("ffmpeg", &["-loglevel", "error", "-y", "-f", "lavfi", "-i", &color, "-frames:v", "1", out.to_str().unwrap()]);
        fs::read(out).unwrap()
    }

    fn mp3(&self) -> Vec<u8> {
        let k = self.unique();
        let out = self.dir.join(format!("a{k}.mp3"));
        let tone = format!("sine=frequency={}:duration=0.3", 200 + k);
        sh("ffmpeg", &["-loglevel", "error", "-y", "-f", "lavfi", "-i", &tone, out.to_str().unwrap()]);
        fs::read(out).unwrap()
    }
}

// ---- Disk images ------------------------------------------------------------

/// A disk image, attached under /Volumes, detached when dropped.
struct Disk {
    dmg: PathBuf,
    mount: PathBuf,
}

impl Disk {
    fn new(tag: &str, fs_name: &str, mb: u32) -> Disk {
        // exFAT names stop at 11 characters.
        let name = format!("T{tag}{}", std::process::id() % 10000);
        let dmg = std::env::temp_dir().join(format!("{name}.dmg"));
        let _ = fs::remove_file(&dmg);
        sh("hdiutil", &["create", "-quiet", "-size", &format!("{mb}m"), "-fs", fs_name, "-volname", &name, dmg.to_str().unwrap()]);
        let mount = Disk::attach_dmg(&dmg);
        Disk { dmg, mount }
    }

    fn attach_dmg(dmg: &Path) -> PathBuf {
        let out = Command::new("hdiutil").args(["attach", "-nobrowse", "-noverify", dmg.to_str().unwrap()]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        let at = text.find("/Volumes/").expect("mount point");
        PathBuf::from(text[at..].lines().next().unwrap().trim())
    }

    fn unplug(&self) {
        sh("hdiutil", &["detach", "-force", "-quiet", self.mount.to_str().unwrap()]);
    }

    fn plug_in(&mut self) {
        self.mount = Disk::attach_dmg(&self.dmg);
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = Command::new("hdiutil").args(["detach", "-force", "-quiet", self.mount.to_str().unwrap()]).output();
        let _ = fs::remove_file(&self.dmg);
    }
}

// ---- Checking for loss ------------------------------------------------------

fn hash(p: &Path) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(&fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display())));
    h.finish()
}

/// Every file under a folder (Trove's own `.trove` and library file aside),
/// by path, with a hash of its bytes.
fn tree(root: &Path) -> BTreeMap<PathBuf, u64> {
    let mut t = BTreeMap::new();
    super::scan::walk(root, &[], &AtomicBool::new(false), |w| {
        if let super::scan::Walked::File { path, .. } = w {
            // ._ files are how exFAT keeps a file's extra attributes.
            if path.file_name().is_some_and(|n| n == MANIFEST || super::scan::is_junk(&n.to_string_lossy())) {
                return;
            }
            let h = hash(&path);
            t.insert(path, h);
        }
    });
    t
}

fn parts_left(root: &Path) -> Vec<PathBuf> {
    files_under(root).into_iter().filter(|p| p.to_string_lossy().ends_with(".trove-part")).collect()
}

/// After a copy run: originals untouched, nothing in the destination
/// overwritten, every file the plan sent there is there byte for byte, and
/// nothing else was added.
fn assert_no_loss(scan: &Scan, p: &plan::Plan, r: &RunResult, src_before: &[BTreeMap<PathBuf, u64>], dest_before: &BTreeMap<PathBuf, u64>) {
    assert_balanced(&p.summary);
    for (i, root) in scan.sources.iter().enumerate() {
        assert_eq!(&tree(root), &src_before[i], "copy mode changed {}", root.display());
    }
    let dest_after = tree(&scan.dest);
    for (path, h) in dest_before {
        assert_eq!(dest_after.get(path), Some(h), "overwritten or lost: {}", path.display());
    }
    let there: HashSet<u64> = dest_after.values().copied().collect();
    let failed: HashSet<&PathBuf> = r.failures.iter().map(|f| &f.path).collect();
    for (i, (f, a)) in scan.files.iter().zip(&p.actions).enumerate() {
        if failed.contains(&f.path) {
            continue;
        }
        match a {
            Action::Write { .. } | Action::Leave(Why::AlreadyThere { .. } | Why::CopyOf { .. }) => {
                let at = r.placed[i].clone().or_else(|| match a {
                    Action::Leave(Why::CopyOf { of }) => r.placed[*of].clone(),
                    _ => None,
                });
                let at = at.unwrap_or_else(|| panic!("no place recorded for {}", f.path.display()));
                assert_eq!(hash(&at), hash(&f.path), "{} → {}", f.path.display(), at.display());
                assert!(there.contains(&hash(&f.path)));
            }
            _ => {}
        }
    }
    let added = dest_after.len() - dest_before.len();
    assert_eq!(added as u64, r.written.files, "files added besides the ones written");
    assert!(parts_left(&scan.dest).is_empty(), "{:?}", parts_left(&scan.dest));
}

fn run_with(scan: &Scan, p: &plan::Plan, o: &Options, mut each: impl FnMut(&run::Progress)) -> RunResult {
    let cancel = AtomicBool::new(false);
    run::execute(scan, p, o.mode, &o.layout, &cancel, &mut |pr| each(pr)).unwrap()
}

fn check(scan: &mut Scan, p: &plan::Plan, r: &RunResult) -> Vec<originals::Original> {
    super::check_all(scan, Some(p), Some(r), &AtomicBool::new(false), &mut |_, _, _| {})
}

/// Independently of the engine: does every non-junk file under `root` have
/// its bytes somewhere in `dest`?
fn really_safe(root: &Path, dest: &Path) -> bool {
    let there: HashSet<u64> = tree(dest).values().copied().collect();
    tree(root)
        .iter()
        .filter(|(p, _)| !super::scan::is_junk(p.file_name().unwrap().to_str().unwrap()))
        .all(|(_, h)| there.contains(h))
}

// ---- The messy sources --------------------------------------------------------

/// An iPhone export: EXIF-only names, HEICs, Live Photos (one across
/// midnight), sidecars, a Takeout pair, screenshots and WhatsApp names, a
/// camera with an unset clock, Unicode and clashing names, links, junk, a
/// Photos library, a locked folder, deep nesting and odd files.
fn phone_dump(m: &Media, root: &Path) {
    let p = |rel: &str, b: &[u8]| put(&root.join(rel), b);
    for (i, y) in (2014..=2024).enumerate() {
        p(&format!("DCIM/100APPLE/IMG_{:04}.JPG", 1000 + i), &m.jpeg(Some(&format!("{y}:0{}:1{} 12:00:00", 1 + i % 9, i % 9))));
    }
    p("DCIM/101APPLE/IMG_2001.HEIC", &m.heic("2018:12:31 23:59:58"));
    // The Live Photo's video says 18:30 UTC, already 1 January in India; it
    // still belongs with its photo on 31 December.
    p("DCIM/101APPLE/IMG_2001.MOV", &m.mov(Some("2018-12-31T18:30:00Z"), None));
    p("DCIM/101APPLE/IMG_2001.AAE", b"<plist>edits</plist>");
    p("DCIM/101APPLE/IMG_2002.HEIC", &m.heic("2020:02:29 09:00:00"));
    p("DCIM/101APPLE/IMG_2002.AAE", b"<plist>more edits</plist>");
    // Filmed in Tokyo at 05:30 on 1 August local time, 20:30 UTC on 31 July.
    p("Videos/tokyo night.mov", &m.mov(Some("2019-07-31T20:30:00Z"), Some("+35.6762+139.6503/")));
    p("Videos/no date.mov", &m.mov(None, None));
    p("Screenshots/Screenshot 2023-03-14 at 9.41.03 PM.png", &m.png());
    p("WhatsApp/IMG-20190704-WA0012.jpg", &m.jpeg(None));
    p("Takeout/IMG_3001.jpg", &m.jpeg(Some("2017:05:06 10:00:00")));
    p("Takeout/IMG_3001.jpg.json", br#"{"photoTakenTime":{"timestamp":"1494064800"}}"#);
    p("Old camera/IMG_5555.JPG", &m.jpeg(Some("2000:01:01 00:00:00")));
    p("Europe/IMG_4001.JPG", &m.jpeg(Some("2021:10:31 02:30:00")));
    // Same name and day, different pictures, different case.
    p("cam a/IMG_20161016_1.JPG", &m.jpeg(None));
    p("cam b/img_20161016_1.jpg", &m.jpeg(None));
    // One name in NFC and one in NFD: the same name to APFS.
    p("nfc/Caf\u{e9} 20150101.jpg", &m.jpeg(None));
    p("nfd/Cafe\u{301} 20150101.jpg", &m.jpeg(None));
    p("🎉 party 20221231.jpg", &m.jpeg(None));
    let long = format!("{} 20120101.jpg", "long".repeat(55));
    p(&long, &m.jpeg(None));
    p(&format!("deep/{}/IMG_20130303_1.jpg", vec!["d"; 25].join("/")), &m.jpeg(None));
    p("music/song.mp3", &m.mp3());
    p("music/Recording 20220101.m4a", b"not really audio");
    p("docs/scan.pdf", b"%PDF-1.4 undated");
    p("docs/empty.jpg", b"");
    p("other/archive.zip", b"PK\x03\x04 zip");
    p("other/design.sketch", b"sketch");
    p("other/.hidden note.txt", b"a dotfile that isn't junk");
    p(".DS_Store", b"junk");
    p("DCIM/._IMG_1000.JPG", b"apple double");
    p("Thumbs.db", b"windows junk");
    p("Photos Library.photoslibrary/originals/A/IMG_9001.heic", &m.heic("2016:06:06 06:06:06"));
    p("Photos Library.photoslibrary/database/Photos.sqlite", b"albums and edits");
    std::os::unix::fs::symlink(root.join("docs/scan.pdf"), root.join("docs/link to scan.pdf")).unwrap();
    std::os::unix::fs::symlink(root.join("deep"), root.join("deep/loop")).unwrap();
}

/// A backup with some of the same files under other names, a copy of a copy,
/// and files of its own.
fn backup(m: &Media, phone: &Path, root: &Path) {
    let p = |rel: &str, b: &[u8]| put(&root.join(rel), b);
    let same = fs::read(phone.join("DCIM/100APPLE/IMG_1003.JPG")).unwrap();
    p("2017 backup/IMG_1003 copy.JPG", &same);
    p("2017 backup/again/IMG_1003 copy 2.JPG", &same);
    p("2017 backup/IMG_2001.HEIC", &fs::read(phone.join("DCIM/101APPLE/IMG_2001.HEIC")).unwrap());
    for i in 0..20 {
        p(&format!("camera/DSC{:05}.JPG", i), &m.jpeg(Some(&format!("2012:0{}:15 15:00:00", 1 + i % 9))));
    }
    p("camera/VID_20150612_101500.mp4", &m.mov(None, None));
}

fn snapshot(roots: &[&Path]) -> Vec<BTreeMap<PathBuf, u64>> {
    roots.iter().map(|r| tree(r)).collect()
}

// ---- Scenarios ------------------------------------------------------------

#[test]
#[ignore]
fn copies_messy_sources_into_a_hand_made_library() {
    let t = tmp("e2e_copy");
    let m = Media::new(&t.join("media"));
    let (phone, back, dest) = (t.join("Old Phone Dump"), t.join("Backup"), t.join("Sorted"));
    phone_dump(&m, &phone);
    backup(&m, &phone, &back);
    let locked = back.join("locked");
    put(&locked.join("secret.jpg"), &m.jpeg(None));
    // The library, made by hand: 2019/07 July. One photo is already in it under
    // another name, and a different photo already has an incoming name.
    put(&dest.join("2019/07 July/holiday.jpg"), &m.jpeg(None));
    put(&dest.join("2014/01 January/from phone.JPG"), &fs::read(phone.join("DCIM/100APPLE/IMG_1000.JPG")).unwrap());
    put(&dest.join("2012/01 January/DSC00000.JPG"), &m.jpeg(None));
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

    let Detected::Inferred { layout, .. } = layout::detect(&dest) else { panic!("expected a hand-made layout") };
    assert_eq!(layout.month_style, MonthStyle::NumName);
    assert!(!layout.day_folders && !layout.type_folders);

    let before = snapshot(&[&phone, &back]);
    let dest_before = tree(&dest);
    let o = Options { layout, ..Options::default() };
    let mut s = scan_of(&[&phone, &back], &dest);
    let p = plan::plan(&mut s, &o);
    assert_eq!(p.summary.unlisted, vec![locked.clone()]);
    let r = run_with(&s, &p, &o, |_| {});
    assert_eq!(r.stopped, None);
    assert_no_loss(&s, &p, &r, &before, &dest_before);
    println!("after: {:?}", r.after.iter().map(|(k, t)| (k, t.files)).collect::<Vec<_>>());
    println!("failures: {:?}", r.failures);

    let at = |rel: &str| dest.join(rel);
    // Dates from EXIF, video atoms with their location, and file names.
    assert!(at("2018/12 December/IMG_2001.HEIC").is_file(), "HEIC dated by EXIF");
    assert!(at("2018/12 December/IMG_2001.MOV").is_file(), "Live video stays with its photo");
    assert!(at("2018/12 December/IMG_2001.AAE").is_file());
    assert!(at("2020/02 February/IMG_2002.AAE").is_file());
    assert!(at("2019/08 August/tokyo night.mov").is_file(), "Tokyo local date, not UTC");
    assert!(at("2023/03 March/Screenshot 2023-03-14 at 9.41.03 PM.png").is_file());
    assert!(at("2019/07 July/IMG-20190704-WA0012.jpg").is_file());
    assert!(at("2017/05 May/IMG_3001.jpg.json").is_file(), "Takeout sidecar beside its photo");
    assert!(at("2021/10 October/IMG_4001.JPG").is_file(), "time that happens twice in Europe");
    assert!(at("Undated/Old Phone Dump/Old camera/IMG_5555.JPG").is_file(), "unset camera clock");
    assert!(at("Undated/Old Phone Dump/Videos/no date.mov").is_file());
    assert!(at("2022/01 January/Recording 20220101.m4a").is_file());
    assert!(at("Unsupported/Old Phone Dump/other/.hidden note.txt").is_file());
    assert!(at("2013/03 March/IMG_20130303_1.jpg").is_file(), "25 folders deep");
    // Both clashing names kept, whatever the case or normalization.
    let oct16: Vec<_> = fs::read_dir(at("2016/10 October")).unwrap().flatten().collect();
    assert_eq!(oct16.len(), 2);
    let jan15: Vec<_> = fs::read_dir(at("2015/01 January")).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(jan15.len(), 2, "{jan15:?}");
    // An incoming file with a name already taken by a different photo.
    assert!(at("2012/01 January/DSC00000 (2).JPG").is_file());
    // Already there under another name: not copied again.
    assert!(!at("2014/01 January/IMG_1000.JPG").exists());

    // A second run adds nothing.
    let mut s2 = scan_of(&[&phone, &back], &dest);
    let p2 = plan::plan(&mut s2, &o);
    assert_eq!(p2.summary.write.files, 0, "{:?}", p2.summary.after);

    // Originals: the phone holds a Photos library and a link; the backup a
    // folder Trove couldn't open.
    let c = check(&mut s, &p, &r);
    assert_eq!(c[0].verdict, Verdict::NotYet);
    assert_eq!(c[0].blockers.iter().map(|b| b.why.as_str()).collect::<Vec<_>>(), vec!["photosLibrary"]);
    assert_eq!(c[1].verdict, Verdict::NotYet);
    assert_eq!(c[1].blockers.iter().map(|b| b.why.as_str()).collect::<Vec<_>>(), vec!["unlisted"]);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    fs::remove_dir_all(&locked).unwrap();
    let c = check(&mut s, &p, &r);
    assert_eq!(c[1].verdict, Verdict::Safe, "{:?}", c[1].blockers);
    assert!(really_safe(&back, &dest));

    // Undo leaves the library exactly as it was.
    let u = run::undo(&dest, &r.id).unwrap();
    assert!(u.failures.is_empty() && u.kept.is_empty(), "{u:?}");
    assert_eq!(tree(&dest), dest_before);
    assert!(!dest.join("2018").exists());
}

#[test]
#[ignore]
fn moves_a_drive_to_another_disk_then_trashes_and_undoes() {
    let t = tmp("e2e_move");
    let m = Media::new(&t.join("media"));
    let drive = Disk::new("Src", "APFS", 80);
    let dest = t.join("Library");
    let phone = t.join("phone");
    phone_dump(&m, &phone);
    backup(&m, &phone, &drive.mount);
    put(&drive.mount.join("notes/todo.txt"), b"keep me");
    let everything: Vec<u64> = {
        let mut v: Vec<u64> = tree(&drive.mount).values().copied().collect();
        v.sort();
        v
    };
    let o = Options { mode: Mode::Move, ..Options::default() };
    let mut s = scan_of(&[&drive.mount], &dest);
    let p = plan::plan(&mut s, &o);
    let r = run_with(&s, &p, &o, |_| {});
    assert!(r.failures.is_empty(), "{:?}", r.failures);
    assert_balanced(&p.summary);

    // Across disks a move is a checked copy, then the original goes. Every
    // byte is still somewhere: on the drive (copies left) or in the library.
    let mut now: Vec<u64> = tree(&drive.mount).values().chain(tree(&dest).values()).copied().collect();
    now.sort();
    let lost: Vec<_> = everything.iter().filter(|h| !now.contains(h)).collect();
    assert!(lost.is_empty(), "lost {} files", lost.len());
    assert!(dest.join("2012/03.march/15/Images").is_dir());
    assert!(dest.join("Unsupported").join(drive.mount.file_name().unwrap()).join("notes/todo.txt").is_file());

    let c = check(&mut s, &p, &r);
    assert!(c[0].is_volume);
    assert_eq!(c[0].verdict, Verdict::Safe, "{:?}", c[0].blockers);
    assert!(really_safe(&drive.mount, &dest));

    // The whole drive: its contents go to the drive's own Trash.
    let left = tree(&drive.mount);
    let recs = originals::to_trash(&drive.mount, &dest).unwrap();
    assert!(!recs.is_empty());
    assert!(recs.iter().all(|r| r.in_trash.starts_with(drive.mount.join(".Trashes"))), "{recs:?}");
    assert!(tree(&drive.mount).keys().all(|p| p.starts_with(drive.mount.join(".Trashes"))));
    // Undo is refused while originals are in the Trash.
    assert!(!originals::in_trash(&dest).is_empty());
    assert_eq!(originals::put_back(&drive.mount, &dest).unwrap() as usize, recs.len());
    assert_eq!(tree(&drive.mount), left);

    let u = run::undo(&dest, &r.id).unwrap();
    assert!(u.failures.is_empty(), "{:?}", u.failures);
    let mut back: Vec<u64> = tree(&drive.mount).values().copied().collect();
    back.sort();
    assert_eq!(back, everything, "everything back on the drive");
    assert!(tree(&dest).is_empty(), "{:?}", tree(&dest).keys().collect::<Vec<_>>());
}

#[test]
#[ignore]
fn an_exfat_destination() {
    let t = tmp("e2e_exfat");
    let m = Media::new(&t.join("media"));
    let disk = Disk::new("X", "ExFAT", 100);
    let src = t.join("Phone");
    phone_dump(&m, &src);
    // Names exFAT can't hold.
    put(&src.join("odd/IMG_20161016_2: colon.jpg"), &m.jpeg(None));
    put(&src.join("odd/IMG_20161016_3 ?.jpg"), &m.jpeg(None));
    let dest = disk.mount.join("Library");
    let before = snapshot(&[&src]);
    let o = Options::default();
    let mut s = scan_of(&[&src], &dest);
    let p = plan::plan(&mut s, &o);
    let r = run_with(&s, &p, &o, |_| {});
    println!("exFAT failures: {:?}", r.failures);
    assert_no_loss(&s, &p, &r, &before, &BTreeMap::new());
    assert!(r.failures.is_empty(), "{:?}", r.failures);
    assert!(dest.join("2016/10.october/16/Images").is_dir());
    // Running again on exFAT (2-second times, no case) still adds nothing.
    let mut s2 = scan_of(&[&src], &dest);
    assert_eq!(plan::plan(&mut s2, &o).summary.write.files, 0);
    let c = check(&mut s, &p, &r);
    assert_eq!(c[0].blockers.iter().map(|b| b.why.as_str()).collect::<Vec<_>>(), vec!["photosLibrary"]);
    let u = run::undo(&dest, &r.id).unwrap();
    assert!(u.kept.is_empty() && u.failures.is_empty(), "{u:?}");
    assert!(tree(&dest).is_empty());
}

#[test]
#[ignore]
fn a_case_sensitive_destination() {
    let t = tmp("e2e_cs");
    let m = Media::new(&t.join("media"));
    let disk = Disk::new("CS", "Case-sensitive APFS", 80);
    let src = t.join("Phone");
    phone_dump(&m, &src);
    let dest = disk.mount.join("Library");
    put(&dest.join("2016/10.october/16/images/IMG_20161016_1.JPG"), &m.jpeg(None));
    let before = snapshot(&[&src]);
    let dest_before = tree(&dest);
    let o = Options::default();
    let mut s = scan_of(&[&src], &dest);
    let p = plan::plan(&mut s, &o);
    let r = run_with(&s, &p, &o, |_| {});
    assert_no_loss(&s, &p, &r, &before, &dest_before);
    let mut s2 = scan_of(&[&src], &dest);
    assert_eq!(plan::plan(&mut s2, &o).summary.write.files, 0);
}

#[test]
#[ignore]
fn a_full_disk_stops_cleanly_and_resumes() {
    let t = tmp("e2e_full");
    let disk = Disk::new("Full", "APFS", 60);
    let src = t.join("Videos");
    for i in 0..10 {
        let mut b = vec![0u8; 4 << 20];
        b[..8].copy_from_slice(&(i as u64).to_le_bytes());
        put(&src.join(format!("VID_2020010{}_00000{i}.mp4", 1 + i % 9)), &b);
    }
    let dest = disk.mount.join("Library");
    let before = snapshot(&[&src]);
    let o = Options::default();

    // Too big from the start: refused before writing anything.
    let mut big = scan_of(&[&src], &dest);
    let mut huge = big.files[0].clone();
    huge.size = 10 << 30;
    big.files.push(huge);
    let bp = plan::plan(&mut big, &o);
    let e = run::execute(&big, &bp, o.mode, &o.layout, &AtomicBool::new(false), &mut |_| {}).unwrap_err();
    assert!(e.starts_with("Not enough space"), "{e}");

    // Fits at first, then something else fills the disk mid-run.
    let mut s = scan_of(&[&src], &dest);
    let p = plan::plan(&mut s, &o);
    let filler = disk.mount.join("filler");
    let r = run_with(&s, &p, &o, |pr| {
        if pr.done_files == 3 && !filler.exists() {
            // Something else fills the disk: write until it's full.
            use std::io::Write;
            let mut f = fs::File::create(&filler).unwrap();
            let chunk = vec![1u8; 1 << 20];
            while f.write_all(&chunk).and_then(|_| f.sync_all()).is_ok() {}
            println!("filled: {} bytes free", super::fsx::free_space(&disk.mount).unwrap());
        }
    });
    println!("full: stopped {:?} written {} failures {:?}", r.stopped, r.written.files, r.failures);
    assert_eq!(r.stopped.as_deref(), Some("full"), "{:?}", r.failures);
    assert!(parts_left(&dest).is_empty());
    fs::remove_file(&filler).unwrap();
    let mut s2 = scan_of(&[&src], &dest);
    let p2 = plan::plan(&mut s2, &o);
    let r2 = run_with(&s2, &p2, &o, |_| {});
    assert_eq!(r2.stopped, None);
    assert_eq!(r.written.files + r2.written.files, 10);
    assert_eq!(tree(&src), before[0]);
    assert_eq!(files_under(&dest.join("2020")).len(), 10);
}

#[test]
#[ignore]
fn an_unplugged_destination_and_an_unplugged_source() {
    let t = tmp("e2e_unplug");
    let m = Media::new(&t.join("media"));
    let src = t.join("Phone");
    for i in 0..30 {
        put(&src.join(format!("IMG_201610{:02}_{i}.jpg", 1 + i % 28)), &m.jpeg(None));
    }
    let mut disk = Disk::new("Dest", "APFS", 60);
    let dest = disk.mount.join("Library");
    let o = Options::default();
    let mut s = scan_of(&[&src], &dest);
    let p = plan::plan(&mut s, &o);
    let mut gone = false;
    let r = run_with(&s, &p, &o, |pr| {
        if pr.done_files == 8 && !gone {
            gone = true;
            disk.unplug();
        }
    });
    assert_eq!(r.stopped.as_deref(), Some("gone"), "{:?}", r.failures);
    disk.plug_in();
    let dest = disk.mount.join("Library");
    let mut s2 = scan_of(&[&src], &dest);
    let p2 = plan::plan(&mut s2, &o);
    assert!(p2.summary.after["alreadyThere"].files >= 8);
    let r2 = run_with(&s2, &p2, &o, |_| {});
    assert_eq!(r2.stopped, None, "{:?}", r2.failures);
    assert!(parts_left(&dest).is_empty());
    assert_eq!(files_under(&dest.join("2016")).len(), 30);

    // The source drive goes instead: the run stops rather than calling every
    // remaining file unreadable.
    let mut sdisk = Disk::new("SG", "APFS", 60);
    for i in 0..30 {
        put(&sdisk.mount.join(format!("IMG_201511{:02}_{i}.jpg", 1 + i % 28)), &m.jpeg(None));
    }
    let dest2 = t.join("Library2");
    let mut s3 = scan_of(&[&sdisk.mount], &dest2);
    let p3 = plan::plan(&mut s3, &o);
    let mut gone = false;
    let r3 = run_with(&s3, &p3, &o, |pr| {
        if pr.done_files == 5 && !gone {
            gone = true;
            sdisk.unplug();
        }
    });
    assert_eq!(r3.stopped.as_deref(), Some("sourceGone"), "{:?}", r3.failures);
    assert!(r3.failures.len() <= 1, "{:?}", r3.failures);
    sdisk.plug_in();
    assert!(parts_left(&dest2).is_empty());
}

#[test]
#[ignore]
fn another_organizer_holds_the_lock() {
    let t = tmp("e2e_lock");
    let dest = t.join("Library");
    let src = t.join("src");
    put(&src.join("IMG_20161016_1.jpg"), b"x");
    fs::create_dir_all(dest.join(".trove")).unwrap();
    // A live process on this Mac (launchd) holds it.
    let host = {
        let o = Command::new("hostname").output().unwrap();
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    };
    fs::write(dest.join(".trove/organize.lock"), format!("1\n{host}")).unwrap();
    let o = Options::default();
    let mut s = scan_of(&[&src], &dest);
    let p = plan::plan(&mut s, &o);
    let e = run::execute(&s, &p, o.mode, &o.layout, &AtomicBool::new(false), &mut |_| {}).unwrap_err();
    assert!(e.contains("organizing into this folder"), "{e}");
    // Another Mac's lock, too.
    fs::write(dest.join(".trove/organize.lock"), "4242\nsomeone-elses-mac").unwrap();
    assert!(run::execute(&s, &p, o.mode, &o.layout, &AtomicBool::new(false), &mut |_| {}).is_err());
    // A lock left by a crashed process on this Mac is taken over.
    fs::write(dest.join(".trove/organize.lock"), format!("999999\n{host}")).unwrap();
    let r = run::execute(&s, &p, o.mode, &o.layout, &AtomicBool::new(false), &mut |_| {}).unwrap();
    assert_eq!(r.written.files, 1);
    assert!(!dest.join(".trove/organize.lock").exists(), "released");
}

#[test]
#[ignore]
fn ten_thousand_files_with_copies_and_clashes() {
    let t = tmp("e2e_scale");
    let (a, b, dest) = (t.join("a"), t.join("b"), t.join("Library"));
    let mut n = 0;
    for i in 0..10_000u32 {
        let day = 1 + i % 28;
        let month = 1 + (i / 28) % 12;
        let body = format!("photo {i} {}", "x".repeat((i % 997) as usize));
        put(&a.join(format!("f{}/IMG_2019{month:02}{day:02}_{:05}.jpg", i % 40, i % 3000)), body.as_bytes());
        if i % 10 == 0 {
            put(&b.join(format!("copy/{i}.jpg")), body.as_bytes());
            n += 1;
        }
    }
    put(&b.join("big/VID_20200101_000001.mp4"), &vec![7u8; 300 << 20]);
    let before = snapshot(&[&a, &b]);
    let o = Options::default();
    let started = std::time::Instant::now();
    let mut s = scan_of(&[&a, &b], &dest);
    let scanned = started.elapsed();
    let p = plan::plan(&mut s, &o);
    let planned = started.elapsed() - scanned;
    let r = run_with(&s, &p, &o, |_| {});
    let ran = started.elapsed() - scanned - planned;
    assert_no_loss(&s, &p, &r, &before, &BTreeMap::new());
    assert_eq!(p.summary.after["copyOf"].files, n);
    let c = check(&mut s, &p, &r);
    let checked = started.elapsed() - scanned - planned - ran;
    assert!(c.iter().all(|o| o.verdict == Verdict::Safe));
    println!(
        "{} files, {} renamed · scan {scanned:.2?} · plan {planned:.2?} · run {ran:.2?} ({:.0} MB/s) · check {checked:.2?}",
        s.files.len(),
        p.summary.renamed,
        r.written.bytes as f64 / 1e6 / ran.as_secs_f64()
    );
}

#[test]
#[ignore]
fn every_month_style_and_layout_combination() {
    let t = tmp("e2e_layouts");
    let m = Media::new(&t.join("media"));
    let src = t.join("src");
    put(&src.join("a.jpg"), &m.jpeg(Some("2016:10:16 23:40:00")));
    put(&src.join("b.mov"), &m.mov(Some("2016-10-16T06:00:00Z"), None));
    for style in MonthStyle::ALL {
        for (day, types) in [(true, true), (true, false), (false, true), (false, false)] {
            let dest = t.join(format!("lib-{style:?}-{day}-{types}"));
            let layout = Layout { month_style: style, day_folders: day, type_folders: types, ..Layout::default() };
            let o = Options { layout: layout.clone(), ..Options::default() };
            let mut s = scan_of(&[&src], &dest);
            let p = plan::plan(&mut s, &o);
            run_with(&s, &p, &o, |_| {});
            let mut want = dest.join("2016").join(style.folder(10));
            if day {
                want.push("16");
            }
            let photo = if types { want.join("Images/a.jpg") } else { want.join("a.jpg") };
            assert!(photo.is_file(), "{}", photo.display());
            // What Trove wrote, Trove reads back the same.
            let Detected::Trove { manifest } = layout::detect(&dest) else { panic!() };
            assert_eq!(manifest.layout, layout);
            // And without the library file, the folder names say the same.
            fs::remove_file(dest.join(MANIFEST)).unwrap();
            let Detected::Inferred { layout: seen, .. } = layout::detect(&dest) else { panic!() };
            assert_eq!((seen.month_style, seen.day_folders, seen.type_folders), (style, day, types), "{}", dest.display());
        }
    }
    let _ = HashMap::<u8, u8>::new();
}

#[test]
#[ignore]
fn bench_small_files() {
    let t = tmp("bench");
    let src = t.join("src");
    for i in 0..2000u32 {
        put(&src.join(format!("IMG_201901{:02}_{i}.jpg", 1 + i % 28)), format!("photo {i} {}", "x".repeat(2000)).as_bytes());
    }
    let o = Options::default();
    let dest = t.join("dest");
    let mut s = scan_of(&[&src], &dest);
    let p = plan::plan(&mut s, &o);
    let at = std::time::Instant::now();
    run_with(&s, &p, &o, |_| {});
    println!("BENCH 2000 files: {:.2?}", at.elapsed());
}
