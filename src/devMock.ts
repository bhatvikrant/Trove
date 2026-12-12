/**
 * Browser-only stand-in for the Rust core, for visual QA in a normal browser.
 * Loaded only when the app is built with VITE_MOCK=1 (see main.tsx), so it is
 * dead code in every real build. All data is synthetic: generated pictures,
 * made-up names, no files read.
 *
 * `VITE_MOCK=demo` swaps the generated library for the README demo library:
 * real CC0 photos (docs/screenshots/CREDITS.md), served from `demo/NN.jpg` in
 * the build folder. See docs/contributing.md for how the screenshots are made.
 */
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import type { Asset, AssetFilter, DeletedItem, Kind } from "./types";
import { mockPickFolder, organizeHandlers } from "./devMockOrganize";

const DEMO = import.meta.env.VITE_MOCK === "demo";
const ROOT = DEMO ? "/Users/demo/Pictures/Travels" : "/Users/demo/Pictures/Family";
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

// The README demo library, in CREDITS.md order: Commons file name, capture
// time, GPS, pixel size, and the place Trove would resolve the GPS to.
type DemoRow = [string, string, number, number, number, number, string, string];
const DEMO_PHOTOS: DemoRow[] = [
  ["Alcazaba_Antequera.jpg", "2012-08-05T13:40:01", 37.0108, -4.5624, 3008, 2002, "Antequera", "Spain"],
  ["Backlit_Margarita_Island_Sunset_in_Las_Guevaras,_Venezuela_CaptureNX2.jpg", "2014-02-18", 10.9597, -63.9986, 2500, 1683, "Margarita Island", "Venezuela (Bolivarian Republic of)"],
  ["Beach_huts_at_Stångehuvud_1.jpg", "2017-06-13T16:20:15", 58.2682, 11.4187, 4378, 2462, "Lysekil", "Sweden"],
  ["Beach_huts_at_Stångehuvud_5.jpg", "2017-06-13T16:22:46", 58.2682, 11.4187, 4154, 3185, "Lysekil", "Sweden"],
  ["Beach,_Marker_Wadden,_2022.jpg", "2022-08-01T13:17:23", 52.5839, 5.3639, 5882, 3911, "Marker Wadden", "Netherlands"],
  ["Breakfast_in_Île_d'Orléans_072.jpg", "2022-07-25T07:10:09", 46.8982, -70.9487, 5109, 5788, "Île d’Orléans", "Canada"],
  ["Bunch_of_bananas_on_sale.jpg", "2013-03-16T10:05:03", 10.6418, -71.6146, 4165, 2767, "Maracaibo", "Venezuela (Bolivarian Republic of)"],
  ["Burgstraße_with_Kloster_zur_Heiligen_Familie,_Bernkastel-Kues,_2025.jpg", "2025-08-20T13:49:33", 49.9142, 7.0782, 3663, 5494, "Bernkastel-Kues", "Germany"],
  ["Cabin_at_Tipton_Place_at_Great_Smoky_Mountains_National_Park.jpg", "2024-07-08T12:58:40", 35.5880, -83.8123, 6000, 4000, "Cades Cove", "United States of America"],
  ["Cap_Hmem_Crique.jpg", "2025-11-02T14:27:16", 37.3367, 9.6940, 7919, 3970, "Bizerte", "Tunisia"],
  ["Cavern_in_Arraial_do_Cabo.jpg", "2023-06-11T10:37:53", -23.0070, -42.0066, 8464, 6380, "Arraial do Cabo", "Brazil"],
  ["Château_Frontenac_in_Quebec_city,_Canada_colorfull.jpg", "2022-04-15T17:35:26", 46.8116, -71.2047, 5502, 7827, "Québec City", "Canada"],
  ["Coccinella_in_Parc_du_Bois-de-Coulonge_uncut_version.jpg", "2023-09-03T10:38:15", 46.7893, -71.2438, 6494, 6554, "Québec City", "Canada"],
  ["International_Commerce_Centre_on_Victoria_Harbour.jpg", "2013-08-16T20:29:40", 22.3033, 114.1603, 3500, 2045, "Hong Kong", "Hong Kong"],
  ["Juan_Griego_Sunset.jpg", "2014-04-21T17:45:17", 11.0805, -63.9737, 4288, 2443, "Margarita Island", "Venezuela (Bolivarian Republic of)"],
  ["La_Caracola_Beach_2.jpg", "2014-05-12T13:28:58", 10.9607, -63.8188, 4238, 2141, "Margarita Island", "Venezuela (Bolivarian Republic of)"],
  ["La_Restinga_Beach_3.jpg", "2013-01-06T15:40:46", 11.0079, -64.1575, 5971, 1999, "Margarita Island", "Venezuela (Bolivarian Republic of)"],
  ["Landscape_Dordogne_Château_de_Hautefort_18.jpg", "2013-08-13T18:32:54", 45.2613, 1.1382, 4592, 3056, "Hautefort", "France"],
  ["Landscape_at_Cape_Sounion,_Greece.jpg", "2018-08-22T11:19:14", 37.6515, 24.0228, 5600, 3276, "Sounion", "Greece"],
  ["Landscape_prickly_pears_Phaistos.jpg", "2015-02-25T13:07:41", 35.0516, 24.8153, 4592, 2955, "Phaistos", "Greece"],
  ["Mountain_laurel_flowers,_Capen_Hill_2026-06-21.jpg", "2026-06-21T14:20:25", 42.1348, -72.0096, 5000, 4000, "Charlton", "United States of America"],
  ["Mountain_restaurant_L'Alpette,_Megève,_2025.jpg", "2025-03-03T10:18:50", 45.8234, 6.6171, 6016, 4000, "Megève", "France"],
  ["Mt_Hiei_Winter.JPG", "2015-01-02T10:47:54", 35.0485, 135.7852, 4000, 3000, "Kyoto", "Japan"],
  ["Northern_coast_Crete_beach_detail.jpg", "2015-02-26T11:04:24", 35.4034, 24.9593, 3006, 4517, "Heraklion", "Greece"],
  ["Parc_national_de_la_Jacques-Cartier,_Quebec,_Canada_22.jpg", "2022-08-20T13:51:12", 47.1749, -71.3696, 8256, 5504, "Jacques-Cartier", "Canada"],
  ["Pavo_Real_Venezolano.jpg", "2012-11-10T13:52:58", 10.0796, -69.3045, 3819, 2848, "Barquisimeto", "Venezuela (Bolivarian Republic of)"],
  ["Photogenic_mountain_along_the_Ponteilles_slope,_La_Thuile,_2024.jpg", "2024-04-02T13:47:51", 45.6806, 6.9382, 6016, 4000, "La Thuile", "Italy"],
  ["Port_de_Sormiou_with_small_beach,_2015.jpg", "2015-05-22T15:43:48", 43.2111, 5.4240, 3696, 5559, "Marseille", "France"],
  ["Rocks_El_Torcal_de_Antequera_karst_Andalusia_Spain.jpg", "2012-08-05T11:06:33", 36.9688, -4.5543, 3089, 2056, "Antequera", "Spain"],
  ["Rue_du_Lion-d'Or_à_Lausanne_(avril_2019).jpg", "2019-04-13T16:13:38", 46.5199, 6.6357, 4032, 3024, "Lausanne", "Switzerland"],
  ["San_Juan_Valley.jpg", "2012-12-24T14:37:03", 11.0170, -63.9395, 4288, 2848, "Margarita Island", "Venezuela (Bolivarian Republic of)"],
  ["Scuol-Motta_Naluns,_15-09-2023._(actm.)_09.jpg", "2023-09-15T10:57:55", 46.8110, 10.2719, 3774, 2916, "Scuol", "Switzerland"],
  ["Sugarloaf_Cable_Car_viewed_from_Rio_de_Janeiro,_Brazil.jpg", "2023-06-03T14:26:26", -22.9556, -43.1669, 8256, 5504, "Rio de Janeiro", "Brazil"],
  ["Tabayat_beach,_towards_the_south,_Timizguida_Ouftas,_Morocco,_2008.jpg", "2008-07-11T10:35:14", 30.9944, -9.8128, 2868, 1471, "Timizguida Ouftas", "Morocco"],
  ["Wetterspitzen_(Stubaier_Alpen).jpg", "2024-08-12T10:48:29", 46.9871, 11.2776, 9787, 5000, "Neustift im Stubaital", "Austria"],
];
// Two of the photos double as short clips, as in the original demo folder.
const DEMO_VIDEOS: Record<number, string> = { 5: "Marker_Wadden_waves.mov", 33: "Sugarloaf_cable_car.mov" };
const COUNTRY_CODES: Record<string, string> = {
  Austria: "AT", Brazil: "BR", Canada: "CA", France: "FR", Germany: "DE", Greece: "GR",
  "Hong Kong": "HK", Italy: "IT", Japan: "JP", Morocco: "MA", Netherlands: "NL", Spain: "ES",
  Sweden: "SE", Switzerland: "CH", Tunisia: "TN", "United States of America": "US", "Venezuela (Bolivarian Republic of)": "VE",
};
const demoSrc = (row: number) =>
  `${import.meta.env.BASE_URL}demo/${String(row).padStart(2, "0")}.jpg`;
/** Demo asset id → its row in DEMO_PHOTOS (1-based); videos reuse a photo. */
const demoRow = new Map<number, number>();

/** The picture for an asset: a demo photo, or a generated landscape. */
function image(id: number, w: number, h: number): string {
  const row = demoRow.get(id);
  return DEMO && row ? demoSrc(row) : picture(id, w, h);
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
if (DEMO) {
  DEMO_PHOTOS.forEach(([file, taken], k) => {
    const row = k + 1;
    const add = (name: string, kind: Kind, offset: number) => {
      const id = assets.length + 1;
      const ts = Math.floor(new Date(taken).getTime() / 1000) + offset;
      const d = new Date(ts * 1000);
      const [, , , , w, h] = DEMO_PHOTOS[k];
      demoRow.set(id, row);
      assets.push({
        id,
        path: `${ROOT}/${d.getFullYear()}/${name}`,
        name,
        ext: name.split(".").pop()!.toLowerCase(),
        kind,
        size: kind === "video" ? 18_400_000 : Math.round(w * h * 0.32),
        mtime: ts,
        captureTs: ts,
        year: d.getFullYear(),
        month: d.getMonth() + 1,
        day: d.getDate(),
        favorite: [2, 12, 19, 27, 32, 33].includes(row) && kind === "image",
      });
    };
    add(file, "image", 0);
    if (DEMO_VIDEOS[row]) add(DEMO_VIDEOS[row], "video", 90);
  });
}
for (let i = 1; !DEMO && i <= 640; i++) {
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
const isPet = (a: Asset) => !DEMO && a.kind === "image" && a.id % 29 === 0;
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

/** The demo library's places, grouped the way get_places reports them. */
function demoPlaces() {
  const countries = new Map<string, { country: string; code: string; count: number; cities: Map<string, { city: string; count: number; lat: number; lon: number }> }>();
  // The clips carry no GPS, as in the original demo folder.
  const located = assets.filter((a) => a.kind === "image");
  for (const a of located) {
    const [, , lat, lon, , , city, country] = DEMO_PHOTOS[demoRow.get(a.id)! - 1];
    const c = countries.get(country) ?? { country, code: COUNTRY_CODES[country], count: 0, cities: new Map() };
    countries.set(country, c);
    c.count++;
    const ci = c.cities.get(city) ?? { city, count: 0, lat, lon };
    c.cities.set(city, ci);
    ci.count++;
  }
  return {
    total: assets.length,
    noLocation: assets.length - located.length,
    countries: [...countries.values()]
      .sort((a, b) => b.count - a.count)
      .map((c) => ({ ...c, cities: [...c.cities.values()].sort((a, b) => b.count - a.count) })),
  };
}

const places = DEMO ? demoPlaces() : {
  total: assets.length,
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
    located: places.total - places.noLocation,
    deleted: deleted.length,
  };
}

const recents = [
  { path: ROOT, name: DEMO ? "Travels" : "Family", lastOpened: now - 3600, count: assets.length, exists: true },
  { path: "/Users/demo/Pictures/Trips", name: "Trips", lastOpened: now - 9 * DAY, count: 1204, exists: true },
  { path: "/Volumes/Backup/Old Phone", name: "Old Phone", lastOpened: now - 90 * DAY, count: 3310, exists: false },
];

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Args = any;
/**
 * A rough stand-in for the Rust query planner (src-tauri/src/query.rs), so the
 * chips under the toolbar can be seen and QA'd in a browser. Same idea: the
 * vocabulary is this library's own cities and people, nothing is built in.
 */
function planQuery(raw: string) {
  const FILLER = new Set(["show", "me", "my", "all", "the", "a", "an", "that", "i", "have", "of", "find", "with", "to", "for", "any", "please", "get", "there", "are", "is", "was", "shot", "taken"]);
  const PREPS = new Set(["in", "at", "near", "from", "on", "around", "during"]);
  const cities = places.countries.flatMap((c) => c.cities.map((x) => x.city));
  const countries = places.countries.map((c) => c.country);
  const names = people.map((p) => p.name).filter((n): n is string => !!n);
  const toks = raw.split(/\s+/).map((w) => w.replace(/[^\p{L}\p{N}']/gu, "")).filter(Boolean);
  const used = new Array(toks.length).fill(false);
  const low = toks.map((t) => t.toLowerCase());

  const take = (vocab: string[], maxWords: number): string[] => {
    const out: string[] = [];
    for (let i = 0; i < toks.length; i++) {
      for (let n = Math.min(maxWords, toks.length - i); n >= 1; n--) {
        if (used.slice(i, i + n).some(Boolean)) continue;
        const joined = low.slice(i, i + n).join(" ");
        if (n === 1 && FILLER.has(joined)) continue;
        const hit = vocab.find((v) => v.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim() === joined);
        if (hit) {
          for (let k = i; k < i + n; k++) used[k] = true;
          if (i > 0 && !used[i - 1] && PREPS.has(low[i - 1])) used[i - 1] = true;
          if (!out.includes(hit)) out.push(hit);
          break;
        }
      }
    }
    return out;
  };

  const understood: { kind: string; label: string }[] = [];
  const preds: ((a: Asset) => boolean)[] = [];

  // Dates: a year, "last N days", or a month name — enough to see the chip.
  const MONTHS = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
  for (let i = 0; i < toks.length && !understood.some((u) => u.kind === "date"); i++) {
    const y = /^(19|20)\d\d$/.test(low[i]) ? Number(low[i]) : null;
    const m = MONTHS.indexOf(low[i]);
    const nDays = (low[i] === "last" || low[i] === "past") && /^\d+$/.test(low[i + 1] ?? "") && (low[i + 2] ?? "").startsWith("day") ? Number(low[i + 1]) : null;
    if (y) {
      const from = Date.UTC(y, 0, 1) / 1000, to = Date.UTC(y + 1, 0, 1) / 1000;
      preds.push((a) => a.captureTs >= from && a.captureTs < to);
      understood.push({ kind: "date", label: String(y) });
      used[i] = true;
    } else if (m >= 0) {
      const d = new Date();
      const year = m <= d.getMonth() ? d.getFullYear() : d.getFullYear() - 1;
      const from = Date.UTC(year, m, 1) / 1000, to = Date.UTC(year, m + 1, 1) / 1000;
      preds.push((a) => a.captureTs >= from && a.captureTs < to);
      understood.push({ kind: "date", label: `${MONTHS[m][0].toUpperCase()}${MONTHS[m].slice(1)} ${year}` });
      used[i] = true;
    } else if (nDays) {
      const from = now - nDays * DAY;
      preds.push((a) => a.captureTs >= from);
      understood.push({ kind: "date", label: `Last ${nDays} days` });
      used[i] = used[i + 1] = used[i + 2] = true;
    }
    if (understood.some((u) => u.kind === "date") && i > 0 && !used[i - 1] && PREPS.has(low[i - 1])) used[i - 1] = true;
  }

  const cityOf = (a: Asset): string | null =>
    DEMO ? (DEMO_PHOTOS[(demoRow.get(a.id) ?? 1) - 1]?.[6] ?? null) : null;
  const countryOf = (a: Asset): string | null =>
    DEMO ? (DEMO_PHOTOS[(demoRow.get(a.id) ?? 1) - 1]?.[7] ?? null) : null;

  for (const city of take(cities, 4)) {
    understood.push({ kind: "place", label: city });
    // Generated library: no per-asset places, so stand in with the same rule
    // list_place_assets uses.
    preds.push((a) => (DEMO ? cityOf(a) === city : a.id % 3 === 0));
  }
  for (const country of take(countries, 4)) {
    understood.push({ kind: "place", label: country });
    preds.push((a) => (DEMO ? countryOf(a) === country : a.id % 2 === 0));
  }
  for (const name of take(names, 3)) {
    const cluster = people.find((p) => p.name === name)!.clusterId;
    understood.push({ kind: "person", label: name });
    preds.push((a) => a.id % 5 === cluster % 5 && a.kind === "image");
  }

  const KINDS: Record<string, Kind> = {
    photo: "image", photos: "image", picture: "image", pictures: "image", pic: "image", pics: "image", image: "image", images: "image",
    video: "video", videos: "video", movie: "video", movies: "video", clip: "video", clips: "video",
    pdf: "pdf", pdfs: "pdf", audio: "audio",
  };
  const LABEL: Record<Kind, string> = { image: "Photos", video: "Videos", audio: "Audio", pdf: "PDFs", other: "Files" };
  for (let i = 0; i < toks.length; i++) {
    if (used[i]) continue;
    if (["screenshot", "screenshots"].includes(low[i])) {
      understood.push({ kind: "media", label: "Screenshots" });
      preds.push(isShot);
      used[i] = true;
    } else if (["favourite", "favourites", "favorite", "favorites", "starred"].includes(low[i])) {
      understood.push({ kind: "favourite", label: "Favourites" });
      preds.push((a) => a.favorite);
      used[i] = true;
    } else if (KINDS[low[i]]) {
      const kind = KINDS[low[i]];
      if (!understood.some((u) => u.kind === "media" && u.label === LABEL[kind])) {
        understood.push({ kind: "media", label: LABEL[kind] });
        preds.push((a) => a.kind === kind);
      }
      used[i] = true;
    }
  }

  let words = toks.filter((_, i) => !used[i]);
  while (words.length && FILLER.has(words[0].toLowerCase())) words.shift();
  while (words.length && FILLER.has(words[words.length - 1].toLowerCase())) words.pop();

  return {
    phrase: words.join(" "),
    understood,
    keep: (a: Asset) => preds.every((p) => p(a)),
  };
}

// ---- Trips: three made-up trips from Delhi, with routes and days ----
type Stop = [number, number, string, string, number?]; // lat, lon, town, region, altitude
const TRIP_PLANS: { name: string; start: string; country: string; days: Stop[][]; flight?: boolean }[] = [
  {
    name: "Leh & Nubra Valley",
    start: "2025-06-12",
    country: "India",
    flight: true,
    days: [
      [[34.1526, 77.5771, "Leh", "Ladakh", 3500], [34.1642, 77.5848, "Leh", "Ladakh", 3524]],
      [[34.2787, 77.6045, "Khardung La", "Ladakh", 5359], [34.5539, 77.5600, "Diskit", "Ladakh", 3144], [34.6077, 77.5551, "Hunder", "Ladakh", 3080]],
      [[34.6930, 77.4440, "Turtuk", "Ladakh", 2900], [34.5539, 77.5600, "Diskit", "Ladakh", 3144]],
      [[33.9180, 78.4470, "Spangmik", "Ladakh", 4250], [33.7570, 78.6640, "Pangong Tso", "Ladakh", 4225]],
      [[34.0560, 77.6750, "Thiksey", "Ladakh", 3600], [34.1526, 77.5771, "Leh", "Ladakh", 3500]],
    ],
  },
  {
    name: "Jaipur",
    start: "2025-10-24",
    country: "India",
    days: [
      [[27.3, 76.6, "Behror", "Rajasthan"], [26.9239, 75.8267, "Jaipur", "Rajasthan"], [26.9855, 75.8513, "Amer", "Rajasthan"]],
      [[26.9239, 75.8267, "Jaipur", "Rajasthan"], [26.9124, 75.7873, "Jaipur", "Rajasthan"]],
    ],
  },
  {
    name: "Kyoto & Osaka",
    start: "2026-03-28",
    country: "Japan",
    flight: true,
    days: [
      [[34.6937, 135.5023, "Osaka", "Osaka"], [34.6525, 135.5063, "Osaka", "Osaka"]],
      [[35.0116, 135.7681, "Kyoto", "Kyoto"], [34.9671, 135.7727, "Kyoto", "Kyoto"], [35.0394, 135.7292, "Kyoto", "Kyoto"]],
      [[35.0170, 135.6713, "Arashiyama", "Kyoto"], [35.0116, 135.7681, "Kyoto", "Kyoto"]],
      [[34.6851, 135.8048, "Nara", "Nara"], [34.6937, 135.5023, "Osaka", "Osaka"]],
    ],
  },
];
const DELHI = { lat: 28.6139, lon: 77.209 };
let mockHome: { lat: number; lon: number } | null = null;
const hav = (a: { lat: number; lon: number }, b: { lat: number; lon: number }) => {
  const r = Math.PI / 180;
  const h = Math.sin(((b.lat - a.lat) * r) / 2) ** 2 + Math.cos(a.lat * r) * Math.cos(b.lat * r) * Math.sin(((b.lon - a.lon) * r) / 2) ** 2;
  return 2 * 6371 * Math.asin(Math.sqrt(h));
};
function mockTrips() {
  const images = live().filter((a) => a.kind === "image");
  let pick = 0;
  return TRIP_PLANS.map((plan, ti) => {
    const t0 = Math.floor(new Date(plan.start + "T09:00:00Z").getTime() / 1000);
    const route: { lat: number; lon: number; ts: number; day: number; flight: boolean; place: string; alt: number | null }[] = [];
    let prev = DELHI;
    let kmGround = 0;
    let kmAir = 0;
    let flights = 0;
    const days = plan.days.map((stops, d) => {
      let dayKm = 0;
      const highest = Math.max(...stops.map((s) => s[4] ?? 0));
      stops.forEach(([lat, lon, town, , alt], k) => {
        const here = { lat, lon };
        const dist = hav(prev, here);
        const flight = dist > 700 || (!!plan.flight && d === 0 && k === 0);
        if (flight) {
          kmAir += dist;
          flights++;
        } else {
          kmGround += dist * 1.15;
          dayKm += dist * 1.15;
        }
        route.push({ lat, lon, ts: t0 + d * DAY + k * 3 * 3600, day: d, flight, place: town, alt: alt ?? null });
        prev = here;
      });
      const cover = images[pick++ % images.length];
      const date = new Date((t0 + d * DAY) * 1000).toISOString().slice(0, 10);
      return {
        date,
        count: stops.length * 7,
        km: Math.round(dayKm),
        places: [...new Set(stops.map((s) => s[2]))],
        coverId: cover.id,
        coverPath: cover.path,
        coverKind: "image",
        highestM: highest || null,
        startTs: t0 + d * DAY,
        endTs: t0 + d * DAY + 6 * 3600,
      };
    });
    const back = hav(prev, DELHI);
    if (plan.flight) {
      kmAir += back;
      flights++;
    } else kmGround += back * 1.15;
    const all = plan.days.flat();
    const highestM = Math.max(...all.map((s) => s[4] ?? 0)) || null;
    return {
      id: `t${t0}`,
      name: plan.name,
      startTs: t0,
      endTs: t0 + (days.length - 1) * DAY + 6 * 3600,
      tzMin: 330,
      startDate: days[0].date,
      endDate: days[days.length - 1].date,
      nights: days.length - 1,
      count: days.reduce((n, d) => n + d.count, 0),
      coverId: days[Math.floor(days.length / 2)].coverId,
      coverPath: days[Math.floor(days.length / 2)].coverPath,
      coverKind: "image",
      kmGround: Math.round(kmGround),
      kmAir: Math.round(kmAir),
      flights,
      countries: [plan.country],
      regions: [...new Set(all.map((s) => s[3]))],
      cities: [...new Set(all.map((s) => s[2]))],
      highestM,
      highestId: highestM ? days[1].coverId : null,
      days,
      route,
      _ti: ti,
    };
  });
}
// ---- Travel stats: built from the mock trips plus everyday photos at home ----
const IN_REGIONS = ["Andaman and Nicobar Islands","Andhra Pradesh","Arunachal Pradesh","Assam","Bihar","Chandigarh","Chhattisgarh","Dadra and Nagar Haveli","Daman and Diu","Goa","Gujarat","Haryana","Himachal Pradesh","Jharkhand","Karnataka","Kashmir","Kerala","Laccadives","Madhya Pradesh","Maharashtra","Manipur","Meghalaya","Mizoram","NCT","Nagaland","Odisha","Pondicherry","Punjab","Rajasthan","Sikkim","Tamil Nadu","Telangana","Tripura","Uttar Pradesh","Uttarakhand","West Bengal"];
const JP_REGIONS = ["Aichi","Akita","Aomori","Chiba","Ehime","Fukui","Fukuoka","Fukushima","Gifu","Gunma","Hiroshima","Hokkaido","Hyōgo","Ibaraki","Ishikawa","Iwate","Kagawa","Kagoshima","Kanagawa","Kōchi","Kumamoto","Kyoto","Mie","Miyagi","Miyazaki","Nagano","Nagasaki","Nara","Niigata","Ōita","Okayama","Okinawa","Osaka","Saga","Saitama","Shiga","Shimane","Shizuoka","Tochigi","Tokushima","Tokyo","Tottori","Toyama","Wakayama","Yamagata","Yamaguchi","Yamanashi"];
function mockTravel(year: number | null) {
  const all = mockTrips();
  const trips = all.filter((t) => year === null || Number(t.startDate.slice(0, 4)) === year);
  const home = mockHome ?? DELHI;
  const imgs = live().filter((a) => a.kind === "image");
  const yearStart = year === null ? 1_735_689_600 : Math.floor(Date.UTC(year, 0, 1) / 1000);
  // Everyday photos around home through the year, plus each trip's stops.
  const glows = [
    ...Array.from({ length: 14 }, (_, i) => ({
      lat: home.lat + Math.sin(i * 2.1) * 0.25,
      lon: home.lon + Math.cos(i * 1.7) * 0.3,
      n: 40 - i * 2,
      ts: yearStart + i * 20 * 86400,
    })),
    ...trips.flatMap((t) => t.route.map((p) => ({ lat: p.lat, lon: p.lon, n: 5 + (p.day % 3) * 4, ts: p.ts }))),
  ].sort((a, b) => a.ts - b.ts);
  const routes = trips.map((t) => {
    const back = hav(t.route[t.route.length - 1], home) > 700;
    return {
      id: t.id,
      name: t.name,
      startTs: t.startTs,
      points: [[home.lat, home.lon, t.startTs], ...t.route.map((p) => [p.lat, p.lon, p.ts]), [home.lat, home.lon, t.endTs]],
      flights: [false, ...t.route.map((p) => p.flight), back],
    };
  });
  const leh = trips.find((t) => t.name.startsWith("Leh"));
  const kyoto = trips.find((t) => t.name.startsWith("Kyoto"));
  const days = trips.flatMap((t) => t.days.map((d) => ({ t, d })));
  const longest = days.sort((a, b) => b.d.km - a.d.km)[0];
  const pick = (i: number) => imgs[i % imgs.length];
  const visitedIn = new Map<string, number>([["NCT", 210]]);
  const visitedJp = new Map<string, number>();
  for (const t of trips)
    for (const r of t.regions) {
      const name = r === "Ladakh" ? "Kashmir" : r;
      const m = t.countries[0] === "Japan" ? visitedJp : visitedIn;
      m.set(name, (m.get(name) ?? 0) + t.count);
    }
  const visit = (country: string, code: string, m: Map<string, number>, known: string[]) => ({
    country,
    code,
    photos: [...m.values()].reduce((a, b) => a + b, 0),
    regions: [...m].map(([name, photos]) => ({ name, photos })).sort((a, b) => b.photos - a.photos),
    known,
  });
  const visited = [visit("India", "IN", visitedIn, IN_REGIONS), ...(visitedJp.size ? [visit("Japan", "JP", visitedJp, JP_REGIONS)] : [])];
  const records = [pick(3), pick(7), pick(11), pick(15), pick(19), pick(23)];
  return {
    home: { ...home, name: mockHome ? "Somewhere" : "New Delhi", country: "India", chosen: !!mockHome },
    years: [2026, 2025],
    totals: {
      located: glows.reduce((n, g) => n + g.n, 0),
      trips: trips.length,
      nights: trips.reduce((n, t) => n + t.nights, 0),
      kmGround: trips.reduce((n, t) => n + t.kmGround, 0),
      kmAir: trips.reduce((n, t) => n + t.kmAir, 0),
      flights: trips.reduce((n, t) => n + t.flights, 0),
      countries: visited.length,
      regions: visited.reduce((n, v) => n + v.regions.length, 0),
      cities: new Set(trips.flatMap((t) => t.cities)).size + 1,
    },
    highest: leh ? { id: records[0].id, value: 5359, place: "Khardung La", country: "India", date: leh.days[1].date } : null,
    farthest: kyoto ? { id: records[1].id, value: 5948, place: "Osaka", country: "Japan", date: kyoto.days[0].date } : null,
    longestDay: longest
      ? { date: longest.d.date, km: longest.d.km, tripId: longest.t.id, tripName: longest.t.name, places: longest.d.places, coverId: records[2].id }
      : null,
    topPlace: trips.length ? { city: leh ? "Leh" : trips[0].cities[0], country: "India", count: 34, coverId: records[3].id } : null,
    golden: { count: 61, of: 468, coverId: records[4].id },
    busiestDay: { date: trips[0]?.days[0].date ?? "2026-01-01", count: 87, place: "New Delhi", coverId: records[5].id },
    visited,
    glows,
    routes,
    assets: records,
  };
}

const tripAssets = (id: string) => {
  const t = mockTrips().find((x) => x.id === id);
  if (!t) return [];
  const imgs = live().filter((a) => a.kind === "image");
  return t.days.flatMap((d, i) => {
    const [y, m, dd] = d.date.split("-").map(Number);
    return imgs.slice((i * 5) % imgs.length, ((i * 5) % imgs.length) + 5).map((a, k) => ({ ...a, id: 9000 + t._ti * 100 + i * 10 + k, year: y, month: m, day: dd }));
  });
};

// Play My Year: oldest trip first, up to 8 spread-out photos each.
const mockReel = (year: number | null) =>
  mockTrips()
    .filter((t) => year === null || Number(t.startDate.slice(0, 4)) === year)
    .sort((a, b) => a.startTs - b.startTs)
    .map((t) => {
      const all = tripAssets(t.id);
      const step = Math.max(1, all.length / 8);
      const photos = Array.from({ length: Math.min(8, all.length) }, (_, i) => all[Math.floor(i * step)]).map((a) => ({
        ...a,
        people: [],
        place: t.cities[0] ? `${t.cities[0]}, ${t.countries[0]}` : null,
      }));
      return {
        id: t.id,
        name: t.name,
        startDate: t.startDate,
        endDate: t.endDate,
        nights: t.nights,
        km: t.kmGround + t.kmAir,
        count: t.count,
        countries: t.countries,
        cover: all[0] ?? null,
        photos,
      };
    });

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
    // ?slowrun plays a long analysis (scan, index, then Vision over 34,138
    // photos) so the sidebar's progress can be looked at mid-run.
    if (new URLSearchParams(location.search).has("slowrun")) {
      const base = { runId: 2, root: path };
      const t0 = Date.now();
      const total = 34_138;
      let scanned = 0;
      let indexed = 0;
      let processed = 0;
      const tick = setInterval(async () => {
        const elapsedMs = Date.now() - t0;
        if (scanned < total) {
          scanned = Math.min(total, scanned + 4_500);
          await emit("index-progress", { ...base, elapsedMs, scanned, indexed: 0, total: scanned < total ? null : total, done: false });
        } else if (indexed < total) {
          indexed = Math.min(total, indexed + 6_000);
          await emit("index-progress", { ...base, elapsedMs, scanned, indexed, total, done: indexed >= total });
        } else {
          processed = Math.min(total, processed + 128);
          await emit("vision-progress", { ...base, elapsedMs, processed, total, done: processed >= total });
          if (processed >= total) clearInterval(tick);
        }
      }, 600);
      return path;
    }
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
  get_data_sizes: () => ({ folder: null, app: 1_284_550_000 }),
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
  list_place_assets: ({ country, city }) =>
    DEMO
      ? live().filter((a) => {
          if (country === null) return a.kind === "video";
          if (a.kind !== "image") return false;
          const r = DEMO_PHOTOS[demoRow.get(a.id)! - 1];
          return r[7] === country && (!city || r[6] === city);
        })
      : live().slice(0, 60),
  get_people: () => people,
  list_person_assets: ({ clusterId }) => live().filter((a) => a.id % 5 === clusterId % 5 && a.kind === "image"),
  get_face_thumb: ({ path }) => face(byPath.get(path)?.id ?? 1),
  get_pets: () => DEMO ? [] : [
    { key: "pets:cats", label: "Cats", count: live().filter((a) => isPet(a) && a.id % 2 === 0).length, path: live().find((a) => isPet(a) && a.id % 2 === 0)!.path },
    { key: "pets:dogs", label: "Dogs", count: live().filter((a) => isPet(a) && a.id % 2 === 1).length, path: live().find((a) => isPet(a) && a.id % 2 === 1)!.path },
  ],
  search_assets: ({ query }) => {
    const plan = planQuery(String(query));
    const hits = live()
      .filter(plan.keep)
      .filter((_, k) => (plan.phrase ? k % (3 + (plan.phrase.length % 4)) === 0 : true))
      .slice(0, 120)
      .map((a, k) => ({
        ...a,
        snippet:
          plan.phrase && k % 4 === 0
            ? `…the \u0001${plan.phrase}\u0002 sign by the road…`
            : null,
      }));
    return { hits, understood: plan.understood, phrase: plan.phrase || null, semantic: true };
  },
  get_thumb: ({ path, size }) => {
    const a = byPath.get(path);
    if (a && a.kind !== "image" && a.kind !== "video") return null;
    const id = a?.id ?? path.length;
    return size >= 512 ? image(id, 800, 600) : image(id, 400, 300);
  },
  get_preview: ({ path }) => image(byPath.get(path)?.id ?? 1, 1600, 1200),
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
  get_trips: () => {
    const trips = mockTrips().reverse();
    const home = mockHome ?? DELHI;
    return {
      home: { ...home, name: mockHome ? "Somewhere" : "New Delhi", country: "India", chosen: !!mockHome },
      totals: {
        trips: trips.length,
        nights: trips.reduce((n, t) => n + t.nights, 0),
        kmGround: trips.reduce((n, t) => n + t.kmGround, 0),
        kmAir: trips.reduce((n, t) => n + t.kmAir, 0),
        flights: trips.reduce((n, t) => n + t.flights, 0),
        countries: 2,
        regions: 5,
      },
      located: 480,
      trips,
    };
  },
  get_trip: ({ id }) => mockTrips().find((t) => t.id === id) ?? null,
  get_travel: ({ year }) => mockTravel(year === null || year === undefined ? null : Number(year)),
  list_trip_assets: ({ id }) => tripAssets(String(id)),
  get_year_reel: ({ year }) => mockReel(year === null || year === undefined ? null : Number(year)),
  save_png: () => null,
  set_home: ({ lat, lon }) => {
    mockHome = lat === null ? null : { lat: Number(lat), lon: Number(lon) };
    return null;
  },
  delete_special_date: () => null,
  list_slideshow_presets: () => [],
  count_slideshow_assets: () => 120,
  list_slideshow_assets: () => live().filter((a) => a.kind === "image").slice(0, 30).map((a) => ({ ...a, people: [], place: null })),
  open_in_finder: () => null,
  reveal_in_finder: () => null,
  rescan: () => null,
  cancel_indexing: () => null,
};

// The slideshow asks for the current window (to go full screen).
mockWindows("main");

mockIPC(
  (cmd, args) => {
    const h = handlers[cmd];
    if (h) return h(args);
    const og = organizeHandlers[cmd];
    if (og) return og(args as Record<string, unknown>);
    if (cmd === "plugin:dialog|open") {
      const pick = mockPickFolder(args as Record<string, unknown>);
      if (pick) return pick;
    }
    if (cmd === "plugin:dialog|save") return "/Users/demo/Desktop/Trove share card.png";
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
  p.startsWith("data:") || p.startsWith(import.meta.env.BASE_URL + "demo/")
    ? p
    : image(byPath.get(p)?.id ?? 1, 1600, 1200);
