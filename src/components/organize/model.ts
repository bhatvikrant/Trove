// Shared helpers for the Organize screen: number and time words, folder
// names as the engine writes them, and rough time estimates.
import type { MonthStyle, OrgAfter, OrgKind, OrgLayout, OrgOptions, Tally } from "../../types";
import type { IconName } from "../Icons";

export const MONTHS = [
  "January",
  "February",
  "March",
  "April",
  "May",
  "June",
  "July",
  "August",
  "September",
  "October",
  "November",
  "December",
];

export const MONTH_STYLES: { value: MonthStyle; label: string }[] = [
  { value: "num-dot-lower", label: "10.october" },
  { value: "num-dot-name", label: "10. October" },
  { value: "num-name", label: "10 October" },
  { value: "num", label: "10" },
  { value: "name", label: "October" },
];

/** A month folder's name, as `MonthStyle::folder` writes it. */
export function monthFolder(m: number, style: MonthStyle): string {
  const name = MONTHS[Math.min(11, m - 1)];
  const mm = String(m).padStart(2, "0");
  switch (style) {
    case "num-dot-lower":
      return `${mm}.${name.toLowerCase()}`;
    case "num-dot-name":
      return `${mm}. ${name}`;
    case "num-name":
      return `${mm} ${name}`;
    case "num":
      return mm;
    case "name":
      return name;
  }
}

export const KINDS: OrgKind[] = ["image", "video", "audio", "pdf"];
export const KIND_LABEL: Record<OrgKind, string> = { image: "Photos", video: "Videos", audio: "Audio", pdf: "PDFs" };
export const KIND_ICON: Record<OrgKind, IconName> = { image: "photo", video: "video", audio: "audio", pdf: "pdf" };

export const DEFAULT_LAYOUT: OrgLayout = {
  monthStyle: "num-dot-lower",
  dayFolders: true,
  typeFolders: true,
  typeNames: { image: "Images", video: "Videos", audio: "Audio", pdf: "PDFs" },
  cameraFolders: true,
  undated: "Undated",
  unsupported: "Unsupported",
  duplicates: "Duplicates",
};

export const DEFAULT_OPTIONS: OrgOptions = {
  mode: "copy",
  layout: DEFAULT_LAYOUT,
  include: ["image", "video", "audio", "pdf"],
  useModified: false,
  copies: "keepOne",
  photosOriginals: false,
  downloadCloud: true,
  unsupportedFolder: true,
  sidecars: true,
  livePhotos: true,
};

export function sameLayout(a: OrgLayout, b: OrgLayout): boolean {
  return a.monthStyle === b.monthStyle && a.dayFolders === b.dayFolders && a.typeFolders === b.typeFolders;
}

export const fmt = (n: number) => n.toLocaleString("en-US");

export function bytes(n: number): string {
  if (n >= 1e12) return `${(n / 1e12).toFixed(2)} TB`;
  if (n >= 1e9) return `${n >= 100e9 ? Math.round(n / 1e9) : (n / 1e9).toFixed(1)} GB`;
  if (n >= 1e6) return `${Math.round(n / 1e6)} MB`;
  if (n <= 0) return "0 KB";
  return `${Math.max(1, Math.round(n / 1e3))} KB`;
}

export function dur(secs: number): string {
  const s = Math.max(0, Math.round(secs));
  if (s < 10) return "a few seconds";
  if (s < 60) return `about ${Math.round(s / 5) * 5} s`;
  const m = Math.round(s / 60);
  if (m < 60) return `about ${m} min`;
  return `about ${Math.floor(m / 60)} h ${m % 60} min`;
}

export const durShort = (secs: number) => dur(secs).replace("about ", "~").replace("a few seconds", "<10 s");

/** The clock time `secs` from now. */
export function clock(secs: number): string {
  const d = new Date(Date.now() + secs * 1000);
  const t = d.toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" });
  const days = Math.round((new Date(d).setHours(0, 0, 0, 0) - new Date().setHours(0, 0, 0, 0)) / 864e5);
  return days === 0 ? t : days === 1 ? `tomorrow ${t}` : `${d.toLocaleDateString("en-US", { weekday: "short" })} ${t}`;
}

/** The last folder of a path. */
export function baseName(p: string): string {
  const parts = p.split("/").filter(Boolean);
  return parts[parts.length - 1] ?? p;
}

/** A path with the home folder written as ~. */
export function tidyPath(p: string): string {
  return p.replace(/^\/Users\/[^/]+/, "~");
}

/**
 * Rough seconds a run takes, from what the end-to-end tests measured: about
 * 80 MB/s and a few files a millisecond between disks, a rename on one disk.
 */
export function estimateSecs(write: Tally, sameDisk: boolean, mode: OrgOptions["mode"]): number {
  if (!write.files) return 0;
  if (mode === "move" && sameDisk) return write.files * 0.0005;
  return write.bytes / 80e6 + write.files * 0.002;
}

export const WRITTEN: OrgAfter[] = ["dated", "companion", "undated", "unsupported", "duplicates"];
export const LEFT: OrgAfter[] = ["alreadyThere", "copyOf", "excluded", "photosLibrary", "cloud", "sidecarOff", "unreadable", "link", "junk"];

export const count = (t: Partial<Record<OrgAfter, Tally>> | undefined, k: OrgAfter) => t?.[k]?.files ?? 0;
export const size = (t: Partial<Record<OrgAfter, Tally>> | undefined, k: OrgAfter) => t?.[k]?.bytes ?? 0;

export function plural(n: number, one: string, many = `${one}s`): string {
  return `${fmt(n)} ${n === 1 ? one : many}`;
}
