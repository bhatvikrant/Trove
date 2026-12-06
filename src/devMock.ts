/**
 * Browser-only stand-in for the Rust core, for visual QA in a normal browser.
 * Loaded only when the app is built with VITE_MOCK=1 (see main.tsx), so it is
 * dead code in every real build. All data is synthetic: generated pictures,
 * made-up names, no files read.
 */
import { mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import type { Asset, AssetFilter, DeletedItem, Kind } from "./types";

const ROOT = "/Users/demo/Pictures/Family";
const DAY = 86400;
const now = Math.floor(Date.now() / 1000);

// Deterministic pseudo-random numbers, so every reload shows the same library.
let seed = 7;
const rnd = () => {
  seed = (seed * 16807) % 2147483647;
  return (seed - 1) / 2147483646;
};

function picture(id: number, w = 400, h = 300): string {
  const r = (n: number) => ((id * 9301 + n * 49297) % 233280) / 233280;
  const hue = Math.floor(r(1) * 360);
  const sky = `hsl(${hue} 60% ${55 + r(2) * 25}%)`;
  const sky2 = `hsl(${(hue + 40) % 360} 55% ${35 + r(3) * 20}%)`;
  const ground = `hsl(${(hue + 120) % 360} 35% ${20 + r(4) * 25}%)`;
  const horizon = h * (0.5 + r(5) * 0.25);
  const sun = `<circle cx="${w * (0.2 + r(6) * 0.6)}" cy="${horizon - h * 0.18}" r="${h * (0.06 + r(7) * 0.08)}" fill="hsl(${(hue + 200) % 360} 90% 85%)" opacity="0.9"/>`;
  const hill = `<path d="M0 ${horizon} Q ${w * 0.3} ${horizon - h * 0.2 * r(8)} ${w * 0.55} ${horizon} T ${w} ${horizon - h * 0.08} V ${h} H 0 Z" fill="${ground}"/>`;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}"><defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${sky}"/><stop offset="1" stop-color="${sky2}"/></linearGradient></defs><rect width="${w}" height="${h}" fill="url(#g)"/>${sun}${hill}</svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

function face(id: number): string {
  const hue = (id * 67) % 360;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200"><rect width="200" height="200" fill="hsl(${hue} 30% 80%)"/><circle cx="100" cy="82" r="42" fill="hsl(${(hue + 20) % 360} 35% 62%)"/><path d="M30 200c8-48 40-72 70-72s62 24 70 72z" fill="hsl(${(hue + 200) % 360} 30% 45%)"/></svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

// ---- The library ----
const assets: Asset[] = [];
const kindFor = (i: number): Kind =>
  i % 23 === 0 ? "video" : i % 97 === 0 ? "pdf" : i % 131 === 0 ? "audio" : "image";
const EXT: Record<Kind, string> = { image: "jpg", video: "mov", audio: "m4a", pdf: "pdf", other: "bin" };
for (let i = 1; i <= 640; i++) {
  // Denser recently, sparser further back, over roughly four years.
  const back = Math.floor(Math.pow(rnd(), 1.6) * 1400) * DAY + Math.floor(rnd() * DAY);
  const ts = now - back;
  const d = new Date(ts * 1000);
  const kind = kindFor(i);
  const shot = kind === "image" && i % 17 === 0;
  const name = shot
    ? `Screenshot ${d.toISOString().slice(0, 10)} at ${10 + (i % 12)}.${String(i % 60).padStart(2, "0")}.png`
    : `${kind === "image" ? "IMG" : kind === "video" ? "MOV" : kind === "pdf" ? "Document" : "Voice Memo"}_${String(1000 + i)}.${shot ? "png" : EXT[kind]}`;
  assets.push({
    id: i,
    path: `${ROOT}/${d.getFullYear()}/${name}`,
    name,
    ext: shot ? "png" : EXT[kind],
    kind,
    size: Math.floor(800_000 + rnd() * 6_000_000),
    mtime: ts,
    captureTs: ts,
    year: d.getFullYear(),
    month: d.getMonth() + 1,
    day: d.getDate(),
    favorite: i % 11 === 0,
  });
}
assets.sort((a, b) => b.captureTs - a.captureTs);
const byPath = new Map(assets.map((a) => [a.path, a]));
const isShot = (a: Asset) => a.name.startsWith("Screenshot");
const isPet = (a: Asset) => a.kind === "image" && a.id % 29 === 0;
const deleted: DeletedItem[] = assets.slice(40, 43).map((a, k) => ({
  id: 900 + k,
  origPath: a.path,
  binPath: a.path,
  name: a.name,
  kind: a.kind,
  size: a.size,
  captureTs: a.captureTs,
  deletedAt: now - (k + 2) * DAY,
  daysLeft: 28 - k * 3,
}));
const live = () => assets.filter((a) => !deleted.some((d) => d.origPath === a.path));

function applyFilter(list: Asset[], f: AssetFilter | null): Asset[] {
  if (!f) return list;
  return list.filter((a) => {
    if (f.kinds?.length && !f.kinds.includes(a.kind)) return false;
    if (f.favorite && !a.favorite) return false;
    const iso = new Date(a.captureTs * 1000).toISOString().slice(0, 10);
    if (f.start && iso < f.start) return false;
    if (f.end && iso > f.end) return false;
    switch (f.collection) {
      case "screenshots":
        return isShot(a);
      case "recent":
        return a.captureTs > now - 30 * DAY;
      case "pets":
      case "pets:cats":
      case "pets:dogs":
        return isPet(a) && (f.collection === "pets" || (f.collection === "pets:cats") === (a.id % 2 === 0));
      default:
        return true;
    }
  });
}

const people = [
  { clusterId: 1, name: "Asha", count: 86 },
  { clusterId: 2, name: "Rohan", count: 54 },
  { clusterId: 3, name: null, count: 21 },
  { clusterId: 4, name: "Meera", count: 17 },
  { clusterId: 5, name: null, count: 9 },
].map((p, k) => ({ ...p, path: assets[k * 7].path, x: 0.3, y: 0.2, w: 0.3, h: 0.3 }));

const places = {
  total: 214,
  noLocation: assets.length - 214,
  countries: [
    { country: "India", code: "IN", count: 150, cities: [
      { city: "Bengaluru", count: 92, lat: 12.97, lon: 77.59 },
      { city: "Goa", count: 58, lat: 15.49, lon: 73.82 },
    ] },
    { country: "Japan", code: "JP", count: 40, cities: [{ city: "Kyoto", count: 40, lat: 35.01, lon: 135.77 }] },
    { country: "Iceland", code: "IS", count: 24, cities: [{ city: "Reykjavík", count: 24, lat: 64.15, lon: -21.94 }] },
  ],
};

function summary() {
  const l = live();
  const c = (p: (a: Asset) => boolean) => l.filter(p).length;
  return {
    total: l.length,
    photos: c((a) => a.kind === "image"),
    videos: c((a) => a.kind === "video"),
    audio: c((a) => a.kind === "audio"),
    pdfs: c((a) => a.kind === "pdf"),
    favorites: c((a) => a.favorite),
    recent: c((a) => a.captureTs > now - 30 * DAY),
    screenshots: c(isShot),
    pets: c(isPet),
    located: 214,
    deleted: deleted.length,
  };
}

const recents = [
  { path: ROOT, name: "Family", lastOpened: now - 3600, count: assets.length, exists: true },
  { path: "/Users/demo/Pictures/Trips", name: "Trips", lastOpened: now - 9 * DAY, count: 1204, exists: true },
  { path: "/Volumes/Backup/Old Phone", name: "Old Phone", lastOpened: now - 90 * DAY, count: 3310, exists: false },
];

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Args = any;
const handlers: Record<string, (a: Args) => unknown> = {
  get_recent_folders: () => recents,
  remove_recent: () => null,
  get_quick_locations: () => ({
    standard: [
      { label: "Pictures", path: "/Users/demo/Pictures", kind: "pictures" },
      { label: "Desktop", path: "/Users/demo/Desktop", kind: "desktop" },
      { label: "Downloads", path: "/Users/demo/Downloads", kind: "downloads" },
    ],
    drives: [{ label: "Backup", path: "/Volumes/Backup", kind: "drive" }],
  }),
  set_root: ({ path }) => {
    setTimeout(async () => {
      const base = { runId: 1, root: path, elapsedMs: 900 };
      await emit("index-progress", { ...base, scanned: assets.length, indexed: assets.length, total: assets.length, done: true });
      await emit("vision-progress", { ...base, processed: 600, total: 600, done: true });
      await emit("analysis-done", { ...base, durationMs: 1800, finishedAt: now });
    }, 300);
    return path;
  },
  get_settings: () => ({ visionQuality: "accurate", storeInFolder: false }),
  get_data_locations: () => ({
    folder: { path: `${ROOT}/.trove`, display: "~/Pictures/Family/.trove", exists: false },
    app: { path: "/Users/demo/Library/Application Support/com.trove.app", display: "~/Library/Application Support/com.trove.app", exists: true },
  }),
  get_index_status: () => null,
  get_last_analysis: () => ({ durationMs: 1800, finishedAt: now - 3600 }),
  list_library: ({ filter }) => applyFilter(live(), filter),
  list_assets: ({ filter }) => applyFilter(live(), filter),
  get_library_summary: summary,
  get_facets: () => ({
    cameras: [{ value: "iPhone 14", count: 410 }, { value: "Pixel 7", count: 120 }],
    formats: [{ value: "jpg", count: 520 }, { value: "png", count: 40 }, { value: "mov", count: 28 }],
    scenes: [{ value: "beach", count: 44 }, { value: "mountain", count: 30 }, { value: "food", count: 22 }],
  }),
  set_favorite: ({ id, favorite }) => {
    const a = assets.find((x) => x.id === id);
    if (a) a.favorite = favorite;
    return null;
  },
  get_places: () => places,
  list_place_assets: () => live().slice(0, 60),
  get_people: () => people,
  list_person_assets: ({ clusterId }) => live().filter((a) => a.id % 5 === clusterId % 5 && a.kind === "image"),
  get_face_thumb: ({ path }) => face(byPath.get(path)?.id ?? 1),
  get_pets: () => [
    { key: "pets:cats", label: "Cats", count: live().filter((a) => isPet(a) && a.id % 2 === 0).length, path: live().find((a) => isPet(a) && a.id % 2 === 0)!.path },
    { key: "pets:dogs", label: "Dogs", count: live().filter((a) => isPet(a) && a.id % 2 === 1).length, path: live().find((a) => isPet(a) && a.id % 2 === 1)!.path },
  ],
  search_assets: ({ query }) =>
    live()
      .filter((a) => a.kind === "image")
      .filter((_, k) => k % (3 + (String(query).length % 4)) === 0)
      .slice(0, 80)
      .map((a, k) => ({ ...a, snippet: k % 4 === 0 ? `…the \u0001${query}\u0002 sign by the road…` : null })),
  get_thumb: ({ path, size }) => {
    const a = byPath.get(path);
    if (a && a.kind !== "image" && a.kind !== "video") return null;
    const id = a?.id ?? path.length;
    return size >= 512 ? picture(id, 800, 600) : picture(id);
  },
  get_preview: ({ path }) => picture(byPath.get(path)?.id ?? 1, 1600, 1200),
  rename_asset: ({ path, name }) => ({ ...byPath.get(path)!, name }),
  delete_asset: ({ path }) => {
    const a = byPath.get(path)!;
    const id = 1000 + deleted.length;
    deleted.unshift({ id, origPath: a.path, binPath: a.path, name: a.name, kind: a.kind, size: a.size, captureTs: a.captureTs, deletedAt: now, daysLeft: 30 });
    return { deletedId: id };
  },
  list_deleted: () => deleted,
  recover_deleted: ({ ids }) => {
    for (const id of ids) {
      const i = deleted.findIndex((d) => d.id === id);
      if (i >= 0) deleted.splice(i, 1);
    }
    return ids.length;
  },
  purge_deleted: ({ ids }) => handlers.recover_deleted({ ids }),
  find_duplicates: () =>
    new Promise((res) =>
      setTimeout(
        () =>
          res([
            { kind: "exact", assets: [assets[3], { ...assets[3], id: 5001, name: "IMG_1004 copy.jpg", path: assets[3].path + ".copy" }] },
            { kind: "similar", assets: [assets[10], assets[11], assets[12]] },
          ]),
        600
      )
    ),
  list_special_dates: () => [
    { id: 1, month: 3, day: 14, label: "Asha’s birthday", count: 32 },
    { id: 2, month: 11, day: 2, label: null, count: 0 },
  ],
  add_special_date: () => 3,
  delete_special_date: () => null,
  list_slideshow_presets: () => [],
  count_slideshow_assets: () => 120,
  list_slideshow_assets: () => live().filter((a) => a.kind === "image").slice(0, 30).map((a) => ({ ...a, people: [], place: null })),
  open_in_finder: () => null,
  reveal_in_finder: () => null,
  rescan: () => null,
  cancel_indexing: () => null,
};

mockIPC(
  (cmd, args) => {
    const h = handlers[cmd];
    if (h) return h(args);
    if (cmd.startsWith("plugin:dialog|")) return true;
    if (cmd.startsWith("plugin:window|") || cmd.startsWith("plugin:webview|")) return false;
    console.warn("[mock] unhandled", cmd, args);
    return null;
  },
  { shouldMockEvents: true }
);

// Paths the mock returns are data: URLs already; hand them straight through.
// eslint-disable-next-line @typescript-eslint/no-explicit-any
(window as any).__TAURI_INTERNALS__.convertFileSrc = (p: string) =>
  p.startsWith("data:") ? p : picture(byPath.get(p)?.id ?? 1, 1600, 1200);
