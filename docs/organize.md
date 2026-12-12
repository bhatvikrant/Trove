# Organize

Organize sorts messy folders and drives into one dated library:

```
<destination>/2016/10.october/16/Images/IMG_1234.HEIC
```

It works on an empty folder and on a folder it, or you, organized before. It never
loses a file: every file in the sources is accounted for at the end, and a source folder
is only called safe to delete once every file in it has a checked copy in the destination.

This page records what was decided from the `/proto/organize` prototype (December 2026)
and why. The engine lives in `src-tauri/src/organize/`.

## The flow

The screen combines three prototype directions:

- **Getting started is guided**, in three steps: Folders, Destination, Layout. A
  destination Trove already knows skips the layout step: it shows the layout it found.
- **Then a workbench.** Settings on the left; the result on the right with totals (files
  to add, size, already there, new folders, time) and four tabs:
  - **Overview**: a year chart (what's there in grey, what this run adds on top), then
    month, calendar and day card. Below it, *Needs your call* and *Handled for you*.
  - **Folders**: the folder tree, each folder marked *new* or *N there*.
  - **Files**: Undated, Copies, Already There, Unsupported and Left Out, 200 at a time,
    each with where it goes or why it stays, and Show in Finder.
  - **Library File**: the `.trove-organize.json` that will be written.
- **While a run goes, a Before & After tab** takes over: every file counted once on the
  left by type, once on the right by where it landed. The totals have to meet.
- **When a run ends**, each source folder is checked again and marked safe to delete or
  not, with Move to Trash and Show in Finder.

Rejected: the Guided flow on its own (no room for the stats and the edge cases), the
Workbench on its own (too much at once for a first run), the Timeline on its own (its
settings were hidden in a modal). Showing Before & After on the Overview before a run was
also rejected: it only means something while files are moving.

## Layout

| Setting | Options | Default |
| --- | --- | --- |
| Month folder | `10.october`, `10. October`, `10 October`, `10`, `October` | `10.october` |
| Day folders | on, off | on |
| Type folders | on, off. Only created when that day has that type. | on |
| Type folder names | Images, Videos, Audio, PDFs (an existing library's own names are kept) | |
| Camera folders | on, off. Footage from an action, 360° or drone camera goes in a folder named after the camera, in place of its type folder. | on |

Days are zero-padded (`01`–`31`) so they sort. Files that can't be dated go to `Undated/`,
unsupported files to `Unsupported/`, extra copies (when kept aside) to `Duplicates/`. All
three keep the file's old folder path inside them, because that path is often the only
clue to what the file is.

## Camera folders

A day with GoPro or Insta360 footage looks like this:

```
2025/07.july/25/
  Images/                 photos from the phone
  Videos/
  GoPro HERO13 Black/     GX010001.MP4, its GL010001.LRV and GX010001.THM, GP010002.JPG
  Insta360 X4/            VID_…_00_001.insv, LRV_…_01_001.lrv, IMG_…insp
```

Photos and videos from the camera share its folder. Phones and ordinary cameras keep
using the type folders.

| Camera | How Trove knows | Folder |
| --- | --- | --- |
| GoPro | Photos: EXIF `Make` GoPro, `Model` HERO13 Black. Videos: track names `GoPro H.265`, `GoPro AAC`, `GoPro MET`; the model from the GPMF block in `moov/udta`. | `GoPro HERO13 Black`, or `GoPro` |
| Insta360 | `.insp` photos: EXIF `Make` Arashi Vision, `Model` Insta360 X4. `.insv` videos: `Insta360 X4` in `moov` or the trailer at the end of the file. | `Insta360 X4`, or `Insta360` |
| DJI | Photos: EXIF `Make` DJI. Videos: the `DJI_0001.MP4` name. | `DJI` (DJI writes model codes like FC3582, not names) |

When a file gives only the brand (an Insta360 video without the model), it joins that
day's model folder if the day has exactly one, so one camera's day isn't split in two.

The proxies and thumbnails go with their clip even though their names differ: GoPro's
`GL010001.LRV` belongs to `GX010001.MP4` or `GH010001.MP4`, Insta360's
`LRV_20240512_103000_01_001.lrv` to `VID_20240512_103000_00_001.insv`. A proxy whose clip
was deleted on the card goes to `Unsupported/` with its old path.

`.insv` and `.insp` are read as video and photo. A hand-made library counts as having
camera folders when a day folder holds one named GoPro…, Insta360… or DJI…. A library file
written before this setting existed reads it as off, so its layout doesn't change.

## Dates

In order, the first that gives a believable date wins:

1. Photos: EXIF `DateTimeOriginal`, read as the wall-clock time the camera recorded. A
   photo taken at 11:40 PM stays on its own day wherever you later open it.
2. Videos (including Insta360 `.insv`): the `mvhd` creation time (UTC), turned into local time with the offset from the
   video's location when it has one.
3. The file name: `IMG_20161016_…`, `VID_…`, `PXL_…`, `IMG-20161016-WA…`,
   `Screenshot 2016-10-16 at …`, `WhatsApp Image 2016-10-16 at …`, `2016-10-16 …`.
4. Otherwise the file is **undated** and goes to `Undated/`. Most PDFs land here: they
   have no capture date. Its modified time is not
   used by default, because copying between drives resets it. *Use modified date* is an
   option.

Not believable: before 1990, after tomorrow, or exactly 1 January 2000 or 1970 at midnight
(a camera whose clock reset). Those are treated as undated.

## Adding to an existing folder

The destination may already hold organized files.

- **A Trove library** has `.trove-organize.json` at its top. Its layout is used.
- **Folders you made by hand** have no file, so Trove reads the folder names: year folders,
  then which month style the month folders use, whether there are day folders and type
  folders. If most folders match one layout, that layout is used and shown to you.
  Loose files at the top are left alone.
- **If your settings differ from the destination's layout**, Trove asks: *Match it* or
  *Keep mine*. It never renames folders that already exist.
- **A file already in the destination** is skipped. Same size, then a sample fingerprint,
  then a byte-for-byte compare: a name alone never counts.
- **New folders are made only where needed.** An old photo from a new phone lands in the
  2012 folder that already exists, and gets a new month, day, type or camera folder only
  if one is missing. Files are added beside what's in a folder; nothing in it is moved.
- **Running twice adds nothing.**

## The library file

`<destination>/.trove-organize.json`:

```json
{
  "app": "Trove",
  "appVersion": "1.1.0",
  "format": 1,
  "created": "2025-03-08T18:22:10+05:30",
  "layout": { "monthStyle": "num-dot-lower", "dayFolders": true, "typeFolders": true,
              "typeNames": { "image": "Images", "video": "Videos", "audio": "Audio", "pdf": "PDFs" },
              "undated": "Undated", "unsupported": "Unsupported", "duplicates": "Duplicates" },
  "runs": [{ "id": "…", "date": "…", "appVersion": "1.1.0", "mode": "copy",
             "sources": ["/Volumes/Seagate"], "added": 7355, "skipped": 812, "undated": 140 }]
}
```

- A newer Trove reads an older `format`. An older Trove that finds a newer `format` stops
  and asks you to update, rather than guess.
- Deleting the file is safe: Trove reads the layout from the folder names instead.
- Each run also writes `.trove/runs/<id>.jsonl`, one line per file, which makes a run
  resumable and undoable, and `.trove/organize.lock` while it runs, so two Macs can't
  organize into the same folder at once.

## Every file is accounted for

| What | Where it goes |
| --- | --- |
| Images, videos, audio, PDFs with a date | Dated folders |
| Same, without a believable date | `Undated/` (or by modified date, if chosen) |
| Anything else (.zip, .psd, .dmg, .sketch…) | `Unsupported/`, or left in place if chosen |
| Live Photo videos | Next to their photo |
| Sidecars (.AAE, .XMP, .THM, .LRV, .LRF) | Next to the file they belong to |
| Already in the destination | Not copied again |
| Extra copies among the sources | One kept (default), set aside in `Duplicates/`, or all kept |
| Inside a Photos library | Left out by default; *Copy originals* reads its `originals/` |
| Only in iCloud (not downloaded) | Downloaded (default) or left out |
| Couldn't be read | Listed, left in place, retried next time |
| `.DS_Store`, `Thumbs.db`, `._*` | Skipped; Finder makes them again |
| The destination itself, if inside a source | Never scanned |

Different files with the same name on the same day: the second becomes `name (2).ext`.
Nothing is ever overwritten.

## Copy, move and checking

- **Copy is the default.** Originals stay exactly where they are.
- **Move on the same disk is a rename.** Instant, and needs no space.
- **Move across disks** copies, reads the copy back and compares it, and deletes the
  original only once the copy is saved to the disk.
- Copies are saved to the disk in batches, every few seconds: the OS writes everything,
  each copy is fsynced and the drive is asked to empty its cache. Doing that per file
  costs about 10 ms each, which is 17 minutes over 100,000 photos. A copy that can't be
  saved (the disk filled, or went) is removed and counts as not copied.
- Every copy is written to a temporary name and renamed into place once it's checked, so a
  half-copied file never appears in the library.
- Free space is checked before starting, with 512 MB to spare.
- A run that stops (Stop, a full disk, an unplugged drive) continues by running it again:
  every file already copied is found "already there", so nothing is copied twice.
- **Undo** reads the run log backwards: copies are removed (only if unchanged), moved files
  go back, and folders Trove made are removed if empty.

## Safe to delete the originals

After a run, each source folder is checked again: everything in it is counted, and every
file has to have a checked copy in the destination (copied this run, already there, or an
identical copy that was).

A folder is **not safe** while it holds the only copy of anything: a type you left out, a
Photos library (copying its originals still leaves its albums and edits, so the library
itself stays not safe), iCloud files you didn't download, unreadable files,
sidecars you turned off, or files that appeared after the scan. Each reason comes with the
fix, which sets up a run for just those files.

It is **never safe** when the destination is inside it.

**Move to Trash** asks first (Cancel is the default) and uses the macOS Trash. Trove
records where each item went, so its **Put Back** button moves it back; Finder's Trash
works too. A whole drive's contents go to that drive's Trash. A folder that syncs with
iCloud Drive leaves your other devices too, and the dialog says so. While originals are in
the Trash, Undo for the run is off.

## Time estimates

Shown wherever there's a wait: scanning (per folder and in total, with a finish time),
reading the destination, copy against move, each decision that changes the time, the run
itself, and the safety check. The estimate comes from the disks: hard disks are slow per
file, SSDs are fast; a move on one disk is a rename; a move across disks reads every file
twice; iCloud downloads are counted. During a run, the estimate is replaced by the
measured speed.

## The engine

`src-tauri/src/organize/`, one step per file:

| File | Does |
| --- | --- |
| `layout.rs` | Month styles, where a dated file goes, reading a layout from folder names, the library file |
| `dates.rs` | Capture day from EXIF, video atoms, or the file name |
| `camera.rs` | Which GoPro, Insta360 or DJI made a file; their proxies' clip names |
| `scan.rs` | Lists every source file (and the destination), reads dates and cameras in parallel |
| `plan.rs` | Decides every file: where it goes or why it stays; finds copies and clashes |
| `run.rs` | Copies or moves with checks, the run log, the lock, undo |
| `originals.rs` | Safe-to-delete check, Trash, Put Back |
| `fsx.rs` | Compare, fingerprint, rename without overwriting, uncached reads, free space |
| `view.rs` | What the screen lists: folders to write, files by group, free space on a disk |

The UI calls them in order as Tauri commands: `organize_scan` (as soon as a folder is
added, before a destination is chosen), `organize_detect` and `organize_disk` for the
destination, `organize_set_dest` (points the scan at it without reading the sources
again), `organize_plan` (again on every settings change) with `organize_folders` and
`organize_files` for the tabs, `organize_run`, `organize_check_originals`, `organize_trash`,
`organize_put_back` and `organize_trashed`, with `organize_cancel` and `organize_undo`.
Progress arrives as `organize-scan`, `organize-run` and `organize-check` events.

The engine holds one session and runs one call at a time, so the screen queues its calls
(`src/components/organize/useOrganize.ts`) and drops answers that a newer call has made
stale. During a run it asks for nothing but progress. The screen stays mounted when you
switch to another view, so a run carries on behind the library.

The screen is `src/components/organize/`: `OrganizeView.tsx` (setup, workbench, bottom
bar), `Overview.tsx`, `Tabs.tsx` (Folders, Files, Library File) and `Ledger.tsx` (Before &
After, originals). With `VITE_MOCK=1`, `src/devMockOrganize.ts` stands in for the engine
with made-up folders, so the whole flow runs in a browser.

`src/organize/tests.rs` runs each rule against real folders in a temp directory.

`src/organize/e2e.rs` makes real media with ffmpeg and sips (JPEGs with EXIF, HEICs, MOVs
with creation times and locations, PNGs, MP3s) in messy folders, and runs whole
scenarios on real disk images: a hand-made library, a move across disks then Trash and
undo, exFAT, case-sensitive APFS, a disk that fills mid-run, a destination and a source
unplugged mid-run, a held lock, every layout, and 11,000 files with copies. Each checks
byte for byte that nothing was lost or overwritten. They take about 30 seconds:

```bash
cargo test organize::e2e -- --ignored --test-threads=1
```

Two more only run when asked: `trash_and_put_back` uses the real Trash, and `dry_run` scans and
plans a folder you name, writing nothing:

```bash
TROVE_DRY_RUN=~/Downloads cargo test --release organize::tests::dry_run -- --ignored --nocapture
```
