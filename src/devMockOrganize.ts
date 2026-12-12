/**
 * Browser-only stand-in for the Organize engine (src-tauri/src/organize), for
 * visual QA with `VITE_MOCK=1`. Made-up folders and files; nothing is read or
 * written. Timings are shortened so every state can be seen in a few seconds.
 */
import { emit } from "@tauri-apps/api/event";
import { monthFolder } from "./components/organize/model";
import type {
  OrgAfter,
  OrgDetected,
  OrgFileRow,
  OrgFolder,
  OrgLayout,
  OrgOptions,
  OrgOriginal,
  OrgScanInfo,
  OrgSummary,
  OrgTrashed,
  Tally,
} from "./types";

type Args = Record<string, unknown>;
/** One number per disk: each /Volumes/<name>, and the Mac's own. */
const deviceOf = (p: string) => (p.startsWith("/Volumes/") ? p.split("/")[2].length + 10 : 1);
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

// Deterministic pseudo-random numbers.
let seed = 11;
const rnd = () => {
  seed = (seed * 16807) % 2147483647;
  return (seed - 1) / 2147483646;
};

interface F {
  source: number;
  path: string;
  kind: "image" | "video" | "audio" | "pdf" | "sidecar" | "other" | "junk" | "link";
  size: number;
  date: [number, number, number] | null;
  copyOf: number | null;
  there: boolean;
  photosLib: boolean;
  cloud: boolean;
  unreadable: boolean;
  camera: string | null;
}

const SOURCE_SHAPES: Record<string, { n: number; years: [number, number] }> = {
  "Phone Dump": { n: 4200, years: [2016, 2024] },
  "Downloads": { n: 640, years: [2019, 2025] },
};

let sources: string[] = [];
let files: F[] = [];
let dest = "";
let options: OrgOptions | null = null;
let actions: { to: string | null; after: OrgAfter }[] = [];
let trashed: OrgTrashed[] = [];
let cancel = false;
let picks = 0;

function makeFiles(srcs: string[]): F[] {
  seed = 11;
  const out: F[] = [];
  srcs.forEach((src, si) => {
    const name = src.split("/").pop() ?? "";
    const shape = SOURCE_SHAPES[name] ?? { n: 1500, years: [2012, 2023] };
    for (let i = 0; i < shape.n; i++) {
      const r = rnd();
      const kind: F["kind"] = r < 0.62 ? "image" : r < 0.8 ? "video" : r < 0.83 ? "audio" : r < 0.86 ? "pdf" : r < 0.92 ? "sidecar" : r < 0.97 ? "other" : r < 0.995 ? "junk" : "link";
      const y = shape.years[0] + Math.floor(rnd() * (shape.years[1] - shape.years[0] + 1));
      const undated = kind === "pdf" ? rnd() < 0.7 : rnd() < 0.04;
      const date: F["date"] = undated || kind === "other" || kind === "junk" || kind === "link" ? null : [y, 1 + Math.floor(rnd() * 12), 1 + Math.floor(rnd() * 28)];
      const base =
        kind === "image" ? `IMG_${String(1000 + i).padStart(4, "0")}.HEIC` : kind === "video" ? `IMG_${1000 + i}.MOV` : kind === "audio" ? `Recording ${i}.m4a` : kind === "pdf" ? `Scan ${i}.pdf` : kind === "sidecar" ? `IMG_${1000 + i}.AAE` : kind === "junk" ? ".DS_Store" : kind === "link" ? `Alias ${i}` : `Project ${i}.psd`;
      const folder = i % 9 === 0 ? "DCIM/100APPLE" : i % 7 === 0 ? "WhatsApp Images/Sent/really long folder name from an old backup drive" : i % 5 === 0 ? "Photos Library.photoslibrary/originals/A" : "DCIM/101APPLE";
      out.push({
        source: si,
        path: `${src}/${folder}/${base}`,
        kind,
        size: kind === "video" ? 4e7 + rnd() * 3e8 : kind === "image" ? 1.5e6 + rnd() * 4e6 : kind === "junk" ? 6000 : 2e5 + rnd() * 4e6,
        date,
        copyOf: i > 50 && rnd() < 0.06 ? out.length - 40 : null,
        there: rnd() < 0.12,
        photosLib: folder.includes("photoslibrary") && kind === "image",
        cloud: rnd() < 0.015,
        unreadable: rnd() < 0.003,
        camera: kind !== "image" && kind !== "video" ? null : i % 11 === 0 ? "GoPro HERO13 Black" : i % 17 === 0 ? "Insta360 X4" : null,
      });
    }
  });
  return out;
}

function info(): OrgScanInfo {
  return {
    sources: sources.map((p, i) => {
      const fs = files.filter((f) => f.source === i);
      return { path: p, files: fs.length, bytes: fs.reduce((n, f) => n + f.size, 0), device: deviceOf(p), isVolume: p.split("/").length === 3 && p.startsWith("/Volumes/") };
    }),
    files: files.length,
    bytes: files.reduce((n, f) => n + f.size, 0),
    destFiles: dest.includes("Library") ? 38211 : 0,
    destBytes: dest.includes("Library") ? 412e9 : 0,
    unlisted: [],
  };
}

const LIBRARY_LAYOUT: OrgLayout = {
  monthStyle: "num-dot-lower",
  dayFolders: true,
  typeFolders: true,
  typeNames: { image: "Images", video: "Videos", audio: "Audio", pdf: "PDFs" },
  cameraFolders: true,
  undated: "Undated",
  unsupported: "Unsupported",
  duplicates: "Duplicates",
};

function detect(d: string): OrgDetected {
  if (d.includes("Library"))
    return {
      kind: "trove",
      manifest: {
        app: "Trove",
        appVersion: "1.0.0",
        format: 1,
        created: "2025-03-08T10:12:00Z",
        layout: LIBRARY_LAYOUT,
        runs: [{ id: "20250308-101200-114", date: "2025-03-08T10:12:00Z", appVersion: "1.0.0", mode: "copy", sources: ["/Volumes/Old Drive"], added: 38211, skipped: 120, undated: 340 }],
      },
    };
  if (d.includes("Pictures")) return { kind: "inferred", layout: { ...LIBRARY_LAYOUT, monthStyle: "num-name", dayFolders: false, typeFolders: false, cameraFolders: false }, share: 0.92, years: [2009, 2010, 2011, 2014, 2015] };
  return { kind: "empty" };
}

const add = (m: Partial<Record<string, Tally>>, k: string, b: number) => {
  const t = m[k] ?? { files: 0, bytes: 0 };
  t.files++;
  t.bytes += b;
  m[k] = t;
};

function plan(o: OrgOptions): OrgSummary {
  options = o;
  const l = o.layout;
  const hasLib = dest.includes("Library");
  const before: Record<string, Tally> = {};
  const after: Partial<Record<OrgAfter, Tally>> = {};
  const write: Tally = { files: 0, bytes: 0 };
  const years = new Map<number, { year: number; there: number; adding: number }>();
  const cloud: Tally = { files: 0, bytes: 0 };
  const photosLibrary: Tally = { files: 0, bytes: 0 };
  actions = files.map((f) => {
    add(before, f.kind, f.size);
    if (f.cloud) (cloud.files++, (cloud.bytes += f.size));
    if (f.photosLib) (photosLibrary.files++, (photosLibrary.bytes += f.size));
    const leave = (after: OrgAfter) => ({ to: null, after });
    let a: { to: string | null; after: OrgAfter };
    const media = f.kind === "image" || f.kind === "video" || f.kind === "audio" || f.kind === "pdf";
    if (f.kind === "junk") a = leave("junk");
    else if (f.kind === "link") a = leave("link");
    else if (f.unreadable) a = leave("unreadable");
    else if (f.cloud && !o.downloadCloud) a = leave("cloud");
    else if (f.photosLib && !o.photosOriginals) a = leave("photosLibrary");
    else if (media && !o.include.includes(f.kind as OrgOptions["include"][number])) a = leave("excluded");
    else if (f.kind === "sidecar") a = o.sidecars ? { to: "companion", after: "companion" } : leave("sidecarOff");
    else if (hasLib && f.there) a = leave("alreadyThere");
    else if (f.copyOf != null && o.copies !== "keepAll") a = o.copies === "keepOne" ? leave("copyOf") : { to: `${l.duplicates}`, after: "duplicates" };
    else if (f.kind === "other") a = o.unsupportedFolder ? { to: `${l.unsupported}/${sources[f.source].split("/").pop()}`, after: "unsupported" } : leave("excluded");
    else {
      const d = f.date ?? (o.useModified ? ([2021, 6, 12] as [number, number, number]) : null);
      if (!d) a = { to: `${l.undated}/${sources[f.source].split("/").pop()}`, after: "undated" };
      else {
        const type = l.typeNames[f.kind as keyof OrgLayout["typeNames"]];
        const leaf = l.cameraFolders && f.camera ? [f.camera] : l.typeFolders ? [type] : [];
        a = { to: [String(d[0]), monthFolder(d[1], l.monthStyle), ...(l.dayFolders ? [String(d[2]).padStart(2, "0")] : []), ...leaf].join("/"), after: "dated" };
      }
    }
    add(after, a.after, f.size);
    if (a.to) {
      write.files++;
      write.bytes += f.size;
      if (a.after === "dated") {
        const y = Number(a.to.slice(0, 4));
        const row = years.get(y) ?? { year: y, there: 0, adding: 0 };
        row.adding++;
        years.set(y, row);
      }
    }
    return a;
  });
  if (hasLib)
    for (let y = 2009; y <= 2023; y++) {
      const row = years.get(y) ?? { year: y, there: 0, adding: 0 };
      row.there = Math.round(1200 + 2600 * Math.abs(Math.sin(y)));
      years.set(y, row);
    }
  const folderCount = new Set(actions.filter((a) => a.to).map((a) => a.to)).size;
  return {
    files: { files: files.length, bytes: files.reduce((n, f) => n + f.size, 0) },
    write,
    before,
    after,
    newFolders: hasLib ? Math.round(folderCount * 0.4) : folderCount,
    renamed: 3,
    years: [...years.values()].sort((a, b) => a.year - b.year),
    cloud,
    photosLibrary,
    unlisted: [],
  };
}

function folders(): OrgFolder[] {
  const m = new Map<string, OrgFolder>();
  files.forEach((f, i) => {
    const a = actions[i];
    if (!a?.to) return;
    const dir = a.to === "companion" ? null : a.to;
    if (!dir) return;
    const row = m.get(dir) ?? {
      dir,
      bucket: a.after === "dated" ? "dated" : a.after === "undated" ? "undated" : a.after === "unsupported" ? "unsupported" : "duplicates",
      year: a.after === "dated" ? Number(dir.slice(0, 4)) : null,
      month: a.after === "dated" ? f.date?.[1] ?? 6 : null,
      day: a.after === "dated" && options?.layout.dayFolders ? (f.date?.[2] ?? 12) : null,
      files: 0,
      bytes: 0,
      exists: dest.includes("Library") && Number(dir.slice(0, 4)) < 2020,
    };
    row.files++;
    row.bytes += f.size;
    m.set(dir, row as OrgFolder);
  });
  return [...m.values()];
}

function fileRows(group: string, offset: number, limit: number) {
  const rows: OrgFileRow[] = [];
  let total = 0;
  files.forEach((f, i) => {
    const a = actions[i];
    const match =
      (group === "undated" && a.after === "undated") ||
      (group === "unsupported" && a.after === "unsupported") ||
      (group === "copies" && (a.after === "copyOf" || a.after === "duplicates")) ||
      (group === "there" && a.after === "alreadyThere") ||
      (group === "left" && ["excluded", "photosLibrary", "cloud", "sidecarOff", "unreadable", "junk", "link"].includes(a.after));
    if (!match) return;
    if (total >= offset && rows.length < limit)
      rows.push({
        from: f.path,
        to: a.to ? `${dest}/${a.to}/${f.path.split("/").pop()}` : a.after === "alreadyThere" ? `${dest}/2018/04.april/02/Images/${f.path.split("/").pop()}` : null,
        of: a.after === "copyOf" && f.copyOf != null ? files[f.copyOf].path : null,
        why: a.after,
        size: f.size,
      });
    total++;
  });
  return { total, rows };
}

export const organizeHandlers: Record<string, (a: Args) => unknown> = {
  organize_detect: (a) => detect(String(a.dest)),
  organize_disk: (a) => {
    const p = String(a.path);
    return { free: p.includes("Small") ? 3e9 : 412e9, device: deviceOf(p), isVolume: p.split("/").length === 3 && p.startsWith("/Volumes/"), exists: true };
  },
  organize_trashed: () => trashed,
  organize_scan: async (a) => {
    cancel = false;
    sources = a.sources as string[];
    dest = String(a.dest);
    const all = makeFiles(sources);
    for (let i = 1; i <= 6; i++) {
      await wait(160);
      if (cancel) throw "Stopped.";
      await emit("organize-scan", { phase: "listing", done: Math.round((all.length * i) / 6), total: 0, source: 0 });
    }
    for (let i = 1; i <= 8; i++) {
      await wait(140);
      if (cancel) throw "Stopped.";
      await emit("organize-scan", { phase: "dates", done: Math.round((all.length * 0.8 * i) / 8), total: Math.round(all.length * 0.8), source: 0 });
    }
    files = all;
    return info();
  },
  organize_set_dest: async (a) => {
    dest = String(a.dest);
    await wait(300);
    return info();
  },
  organize_plan: async (a) => {
    await wait(80);
    return plan(a.options as OrgOptions);
  },
  organize_folders: () => folders(),
  organize_files: (a) => fileRows(String(a.group), Number(a.offset), Number(a.limit)),
  organize_cancel: () => {
    cancel = true;
  },
  organize_run: async () => {
    cancel = false;
    const idx = actions.map((_, i) => i);
    const totalFiles = actions.filter((a) => a.to).length;
    const totalBytes = files.reduce((n, f, i) => n + (actions[i].to ? f.size : 0), 0);
    const after: Partial<Record<OrgAfter, Tally>> = {};
    let doneFiles = 0;
    let doneBytes = 0;
    const started = performance.now();
    const steps = 40;
    for (let s = 1; s <= steps; s++) {
      await wait(110);
      const upto = Math.round((idx.length * s) / steps);
      for (let i = Math.round((idx.length * (s - 1)) / steps); i < upto; i++) {
        add(after, actions[i].after, files[i].size);
        if (actions[i].to) {
          doneFiles++;
          doneBytes += files[i].size;
        }
      }
      await emit("organize-run", { doneFiles, totalFiles, doneBytes, totalBytes, current: files[upto - 1]?.path ?? "", bytesPerSec: doneBytes / ((performance.now() - started) / 1000), after: { ...after } });
      if (cancel) return { id: "mock-run", after, written: { files: doneFiles, bytes: doneBytes }, failures: [], stopped: "cancelled", secs: (performance.now() - started) / 1000 };
    }
    return { id: "mock-run", after, written: { files: doneFiles, bytes: doneBytes }, failures: [], stopped: null, secs: (performance.now() - started) / 1000 };
  },
  organize_undo: async () => {
    await wait(900);
    return { removed: 100, putBack: 0, kept: [], failures: [] };
  },
  organize_check_originals: async () => {
    for (let s = 0; s < sources.length; s++)
      for (let i = 1; i <= 5; i++) {
        await wait(150);
        await emit("organize-check", { source: s, done: i * 200, total: 1000 });
      }
    return sources.map((p, i): OrgOriginal => {
      const fs = files.filter((f) => f.source === i);
      const bytes = fs.reduce((n, f) => n + f.size, 0);
      const name = p.split("/").pop() ?? p;
      if (i === 0)
        return {
          path: p,
          name,
          verdict: "notYet",
          files: fs.length,
          bytes,
          matched: fs.length - 80,
          blockers: [
            { why: "photosLibrary", files: 61, bytes: 2e8, examples: [`${p}/Photos Library.photoslibrary/originals/A/IMG_1.HEIC`] },
            { why: "unreadable", files: 12, bytes: 3e7, examples: [`${p}/DCIM/100APPLE/IMG_9.HEIC`] },
            { why: "cloud", files: 7, bytes: 1e7, examples: [] },
          ],
          frees: bytes,
          isVolume: false,
          syncsIcloud: false,
          nameSaysKeep: false,
        };
      return { path: p, name, verdict: "safe", files: fs.length, bytes, matched: fs.length, blockers: [], frees: bytes, isVolume: p.split("/").length === 3, syncsIcloud: p.includes("Downloads"), nameSaysKeep: false };
    });
  },
  organize_trash: async (a) => {
    await wait(300);
    trashed = [...trashed, { original: String(a.source), inTrash: `/Users/demo/.Trash/${String(a.source).split("/").pop()}`, date: new Date().toISOString() }];
    return trashed;
  },
  organize_put_back: async (a) => {
    await wait(300);
    trashed = trashed.filter((t) => t.original !== a.source);
    return 1;
  },
};

/** Folder pickers: the sources, then the destination. */
export function mockPickFolder(a: Args): string | string[] | null {
  const o = (a.options ?? {}) as { title?: string; multiple?: boolean };
  if (o.title?.includes("organized folders go")) return "/Volumes/Photos/Library";
  if (o.title?.includes("folder of assets")) return "/Users/demo/Pictures/Family";
  if (o.title?.includes("organize")) return [["/Volumes/VIKI SSD 2/Phone Dump"], ["/Users/demo/Downloads"], ["/Volumes/Old Camera"]][picks++ % 3];
  return null;
}
