<div align="center">

<img src="app-icon.png" width="112" alt="Trove app icon" />

# Trove

**A fast, native macOS app for browsing your local photos, videos, audio & PDFs — organized by the date they were captured.**

Point it at any folder or SSD. It indexes everything recursively into a Photos-style library, understands your photos with on-device AI, and does it all **100% offline**.

<p>
  <img alt="Platform: macOS" src="https://img.shields.io/badge/platform-macOS-000000?logo=apple&logoColor=white" />
  <img alt="Tauri v2" src="https://img.shields.io/badge/Tauri-v2-24C8DB?logo=tauri&logoColor=white" />
  <img alt="Rust" src="https://img.shields.io/badge/Rust-stable-CE422B?logo=rust&logoColor=white" />
  <img alt="React" src="https://img.shields.io/badge/React-18-61DAFB?logo=react&logoColor=black" />
  <img alt="TypeScript" src="https://img.shields.io/badge/TypeScript-5-3178C6?logo=typescript&logoColor=white" />
  <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-green" />
  <img alt="Offline & private" src="https://img.shields.io/badge/100%25-offline%20%26%20private-1A3453" />
</p>

<p>
  <a href="https://github.com/bhatvikrant/Trove/releases/latest/download/Trove_aarch64.dmg"><strong>⬇️ Download for macOS (Apple Silicon)</strong></a>
  &nbsp;·&nbsp;
  <a href="#-install">Install notes</a>
  &nbsp;·&nbsp;
  <a href="https://github.com/bhatvikrant/Trove/releases">All releases</a>
</p>

</div>

---

Trove is built with **Tauri v2** (Rust core) + **React/TypeScript**, rendering in macOS's
native WebKit — so **HEIC photos and HEVC/`.mov` videos display without conversion**. Your
originals are never copied or modified; Trove only reads them and stores small derived data
(an index, thumbnails, embeddings).

> **Why it's different**
> - 🔒 **Private by design** — every feature, including scene/text/face analysis, runs on
>   your Mac. Nothing is uploaded, ever.
> - ⚡ **Built for scale** — a virtualized photo grid and a SQLite index handle tens of thousands
>   of files smoothly.
> - 🧳 **Portable libraries** — a folder can carry its own favorites, people names, and
>   analysis cache, so it opens instantly on another Mac with no re-analysis.
> - 🍎 **Actually native** — real macOS rendering, menus, and Vision — not a browser tab in
>   a window.

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/library-dark.jpg" />
    <img src="docs/screenshots/library-light.jpg" width="860" alt="Trove's library in Years view: a sidebar of collections beside a grid of year cards, each with a cover photo" />
  </picture>
  <br /><br />
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/map-dark.jpg" />
    <img src="docs/screenshots/map-light.jpg" width="860" alt="Trove's Map: pins for every geotagged photo on an offline world map" />
  </picture>
  <br />
  <sub>Trove follows your Mac's light or dark appearance. Demo photos are CC0 from Wikimedia Commons (<a href="docs/screenshots/CREDITS.md">credits</a>).</sub>
</div>

## ✨ Features

**Browse**
- 🖼️ **A Photos-style library** — a sidebar of collections and a grid of square thumbnails
  grouped by month, with **Years / Months / All Photos** and a zoom slider (`⌘−` / `⌘+`).
- 📌 **Smart collections** — Favourites, Recently Saved (the last 30 days), Map, Videos,
  **Screenshots** (found by file name, iPhone-style PNGs with no camera, and Vision's own "screenshot" label), People &
  Pets, Photos, Audio, PDFs, Occasions and On This Day.
- 🎯 **Capture-accurate dates** — EXIF `DateTimeOriginal` for photos, `moov/mvhd` time for
  `.mp4`/`.mov`, with a modified-time fallback.
- 🗓️ **Date range picker** with smart presets (Today, Last 7/30 days, This/Last month
  or year, All time) plus a two-month range calendar.
- 🔍 **Full-window viewer** that zooms out of the photo you clicked, with `←`/`→` to step,
  pinch/scroll zoom, video and audio playback, PDFs, and an info panel (`⌘I`).

**Understand** *(on-device, offline)*
- 🏷️ **Scenes & text (OCR)** — Apple Vision tags each photo (beach, food, document, …) for
  a Scene filter and recognizes text, so **search finds words inside screenshots and
  photos**.
- 🧑‍🤝‍🧑 **People & Pets** — faces are detected, quality-filtered, and clustered into people
  you can **name** and **merge** (drag one face onto another). Pets are grouped by kind
  (cats, dogs, other animals) from Vision's labels.
- 🌍 **Places** — photos are geolocated from EXIF GPS and reverse-geocoded **offline** into
  Country → City, shown on an offline world map with clustered pins.

**Filter & find**
- 💬 **Search in plain words** — *"photos in Goa last summer"*, *"videos with Asha"*,
  *"favourite screenshots from December"*. Places, people, dates, cameras and media types
  are read out of the sentence and become filters; the rest is matched against the text in
  your photos and, with the visual model installed, against what they look like. Chips
  under the toolbar show exactly how your query was read.
- 🔎 **Combinable filters** — media type, favorites, camera, format, orientation, and scene
  labels all combine with the date range across every collection and search.
- ❤️ **Favourites** — heart assets (`.`) and find them in their own collection.

**Manage**
- ✏️ **Rename** from the viewer's info panel or the right-click menu, and **Show in Finder**.
- 🗑️ **Recently Deleted** — deleting moves files into a hidden `.trove-deleted/` folder
  inside your library for 30 days (with Undo), where you can recover them. After that, or
  when you delete them from there, they go to the macOS Trash.
- 👯 **Duplicates** — exact copies (same bytes) and near-identical shots taken the same day.
  Pick the one to keep; the rest go to Recently Deleted.
- 🧳 **Portable folder data** — favorites, names, and analysis live in a hidden `.trove/`
  folder inside your media folder (toggleable), so the library travels with the folder.
- ⌨️ **Full keyboard navigation** of the sidebar, grid, search, and viewer.

<details>
<summary><strong>⌨️ Keyboard shortcuts</strong></summary>

| Context | Keys |
| --- | --- |
| Sidebar | `↑`/`↓` move between collections · `⌃⌘S` show/hide the sidebar |
| Grid | arrows move · `⇧`-click / `⌘`-click extend the selection · `⌘A` select all · `Enter`/`Space` open · `.` favourite · `Delete` move to Recently Deleted · `⌘−`/`⌘+` zoom |
| Search | `/` or `⌘F` focus · `↓`/`Enter` dive into results · `Esc` clear |
| Viewer | `←`/`→` previous/next · `⌘I` info · `.` favourite · `Delete` delete · `Esc` back to the grid |
| App | `⌘O` open folder · `⌘,` settings |

Everything is reachable by `Tab` with visible focus rings.
</details>

## 📦 Install

1. Download **[Trove_aarch64.dmg](https://github.com/bhatvikrant/Trove/releases/latest/download/Trove_aarch64.dmg)**
   from the [latest release](https://github.com/bhatvikrant/Trove/releases/latest).
2. Open the DMG and drag **Trove** into **Applications**.
3. Open Trove. The build is ad-hoc signed but **not notarized by Apple** (no paid
   developer account), so the first launch is blocked:
   - **macOS 15 Sequoia and later:** you'll see *"Apple could not verify Trove…"*. Click
     **Done**, then go to **System Settings → Privacy & Security**, scroll down and click
     **Open Anyway** next to Trove, and confirm.
   - **macOS 14 and earlier:** right-click (or Control-click) Trove in Applications, choose
     **Open**, then **Open** again.
   - Or, from Terminal: `xattr -dr com.apple.quarantine /Applications/Trove.app`

   You only need to do this once.
4. **Optional:** `brew install ffmpeg` for video thumbnails and face crops. Everything else
   (photos, PDFs, audio, scene/text/face analysis) works without it.

After that, Trove offers each new version when it opens and installs it with one click,
so you only go through the steps above once.

**Requirements:** a Mac with Apple Silicon (M1 or later) running macOS 11 Big Sur or newer.
Intel Macs can [build from source](#-build-from-source).

## 🚀 Build from source

**Requirements:** macOS · [Node.js](https://nodejs.org/) 18+ · [Rust](https://rustup.rs/)
(stable) · Xcode Command Line Tools (for the Vision helper) · `ffmpeg` on `PATH`
(`brew install ffmpeg`). `sips` and `qlmanage` ship with macOS.

```bash
npm install
npm run app        # launch the app with hot reload (tauri dev)
```

Build a distributable:

```bash
npm run app:build  # .app + .dmg under src-tauri/target/release/bundle
```

## 🏗️ Architecture at a glance

A Rust core owns the filesystem, the SQLite index, and all heavy work; a React/TypeScript UI
renders in the native WebView and talks to it over Tauri IPC.

```mermaid
flowchart LR
    UI["React UI<br/>(src/)"] <-->|invoke / events| Core["Rust core<br/>(src-tauri/)"]
    Core <--> DB[("SQLite index")]
    Core --> Vision["Vision helper<br/>(Swift)"]
    Core --> Thumbs["sips · ffmpeg · qlmanage"]
    Core <-->|walk & sidecar| Media["Your media folder"]
```

Full write-up in [docs/architecture.md](docs/architecture.md).

## 📚 Documentation

Deep dives on each subsystem live in [`docs/`](docs/):

| Topic | What's inside |
| --- | --- |
| [Architecture](docs/architecture.md) | Process model, data flow, module map, full IPC command catalog |
| [Indexing & capture dates](docs/indexing.md) | Supported formats, EXIF/MP4 date extraction, incremental re-scans, generations |
| [The index database](docs/database.md) | SQLite schema reference, storage locations, migrations |
| [Photo analysis](docs/analysis.md) | The Swift Vision helper — scenes, OCR, faces & people clustering |
| [Portable `.trove` sidecar](docs/portable-data.md) | How favorites, names & analysis travel with a folder |
| [Collections, filters & places](docs/filters-and-lenses.md) | The sidebar collections, filter framework, Duplicates, Recently Deleted, and offline geocoding/map |
| [Thumbnails & previews](docs/thumbnails.md) | Thumbnail/preview/face-crop generation and caching |
| [Contributing](docs/contributing.md) | Setup, tests, project layout, and extension points |

## 🔐 Where your data lives

- **Index + thumbnail cache** — `~/Library/Application Support/com.trove.app/`
  (`index.sqlite` + `thumbnails/`). Deleting it is a safe reset; your media is untouched.
  Trove keeps `thumbnails/` under 1 GB on its own, trimming the least recently used
  entries at launch and after each folder scan. To check or reclaim it by hand — with
  Trove quit — run `./scripts/reclaim-thumbnail-cache.sh` (reports only; add `--prune`
  or `--all` to delete). It never touches `index.sqlite`, and every thumbnail it
  removes is regenerated on demand.
- **Portable per-folder data** — a hidden `.trove/` folder *inside* your media folder
  (favorites, people names, analysis cache). Toggle it in Settings. See
  [docs/portable-data.md](docs/portable-data.md).

No account, no telemetry. The one network request Trove makes is the update check when
it opens: it downloads `latest.json` from this repo's releases and sends nothing about your
library. Turn it off in **Settings → Updates**.

## 🤝 Contributing

Issues and PRs are welcome — see [docs/contributing.md](docs/contributing.md) for setup,
tests, and where to plug in new features. Please run `cargo test` and `npx tsc --noEmit`
before submitting.

## 📄 License

Released under the [MIT License](LICENSE).
