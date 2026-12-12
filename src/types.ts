export type Kind = "image" | "video" | "audio" | "pdf" | "other";

export interface Asset {
  id: number;
  path: string;
  name: string;
  ext: string | null;
  kind: Kind;
  size: number;
  mtime: number; // unix seconds
  captureTs: number; // unix seconds — the date used for grouping
  year: number;
  month: number; // 1-12
  day: number; // 1-31
  favorite: boolean;
}

/**
 * A search result: the asset, plus the matched text when the hit came from the
 * recognized text in the image. `snippet` delimits the matched words with
 * U+0001 / U+0002 (control characters, so they can't occur in real OCR text).
 */
export interface SearchHit extends Asset {
  snippet: string | null;
}

/** One constraint the backend read out of a natural-language query. */
export interface QueryChip {
  kind: "date" | "place" | "person" | "camera" | "media" | "favourite" | "text";
  label: string;
}

/**
 * A search, and what the query was understood to mean. `understood` is shown
 * to the user: a query read as "Bangalore, Photos" has excluded most of the
 * library, and a filtered grid has to say what filtered it.
 */
export interface SearchResult {
  hits: SearchHit[];
  understood: QueryChip[];
  /** The part of the query matched against the photos themselves. */
  phrase: string | null;
  /** False when the semantic model isn't installed, so this was text-only. */
  semantic: boolean;
}

export type Orientation = "portrait" | "landscape" | "square";

/** A combinable set of constraints applied across every browse query. */
export interface AssetFilter {
  start: string | null; // inclusive date "YYYY-MM-DD"
  end: string | null;
  kinds: Kind[]; // empty = all
  favorite: boolean;
  cameras: string[];
  formats: string[]; // lowercase extensions
  orientation: Orientation | null;
  scenes: string[]; // Vision scene/content labels
  /** A smart collection the backend knows: screenshots | recent | pets | pets:cats … */
  collection?: string | null;
}

export const EMPTY_FILTER: AssetFilter = {
  start: null,
  end: null,
  kinds: [],
  favorite: false,
  cameras: [],
  formats: [],
  orientation: null,
  scenes: [],
};

export interface FacetValue {
  value: string;
  count: number;
}

export interface Facets {
  cameras: FacetValue[];
  formats: FacetValue[];
  scenes: FacetValue[];
}

export type VisionQuality = "accurate" | "fast";

export interface Settings {
  visionQuality: VisionQuality;
  storeInFolder: boolean;
}

/** One place Trove keeps data on disk. */
export interface DataLocation {
  path: string;
  /** `path` with the user's home collapsed to `~`, for display. */
  display: string;
  /** False for a sidecar not written yet — the path still says where it'd go. */
  exists: boolean;
}

/** Bytes each data location takes on disk; null where there's nothing yet. */
export interface DataSizes {
  folder: number | null;
  app: number | null;
}

/** Where the open folder's Trove data lives, inside it and on this Mac. */
export interface DataLocations {
  folder: DataLocation | null;
  app: DataLocation;
}

/** What the sidebar has selected — the thing the content area shows. */
export type View =
  | { id: "library" }
  | { id: "favorites" }
  | { id: "recent" }
  | { id: "map" }
  | { id: "videos" }
  | { id: "screenshots" }
  | { id: "people" }
  | { id: "photos" }
  | { id: "audio" }
  | { id: "pdfs" }
  | { id: "occasions" }
  | { id: "trips" }
  | { id: "travel" }
  | { id: "duplicates" }
  | { id: "deleted" }
  | { id: "organize" }
  /** Drill-ins: one person, one pet kind, one place. */
  | { id: "person"; clusterId: number; name: string | null }
  | { id: "pets"; key: string; label: string }
  | { id: "place"; country: string; city?: string }
  /** One trip: its map, day-by-day log and photos. */
  | { id: "trip"; tripId: string; name: string };

/** Counts behind the sidebar. */
export interface LibrarySummary {
  total: number;
  photos: number;
  videos: number;
  audio: number;
  pdfs: number;
  favorites: number;
  recent: number;
  screenshots: number;
  pets: number;
  located: number;
  deleted: number;
}

/** Pets of one kind — Vision groups by species, not by individual. */
export interface PetGroup {
  key: string; // pets:cats | pets:dogs | pets:other
  label: string;
  count: number;
  path: string; // representative photo
}

export interface DuplicateGroup {
  kind: "exact" | "similar";
  /** Best first — the one "Keep Best" keeps. */
  assets: Asset[];
}

export interface DeletedItem {
  id: number;
  origPath: string;
  binPath: string;
  name: string;
  kind: Kind;
  size: number;
  captureTs: number;
  deletedAt: number;
  daysLeft: number;
}

export interface PlaceCity {
  city: string;
  count: number;
  lat: number;
  lon: number;
}

export interface PlaceCountry {
  country: string;
  code: string | null; // ISO alpha-2, for the flag emoji
  count: number;
  cities: PlaceCity[];
}

export interface Places {
  total: number; // everything in the filter, located or not
  noLocation: number;
  countries: PlaceCountry[];
}

export interface FaceBox {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface Person {
  clusterId: number;
  name: string | null;
  count: number;
  path: string; // representative asset
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface KindCount {
  kind: Kind;
  count: number;
}

export interface DayNode {
  day: number;
  count: number;
  kinds: KindCount[];
}

export interface MonthNode {
  month: number;
  count: number;
  days: DayNode[];
}

export interface YearNode {
  year: number;
  count: number;
  months: MonthNode[];
}

export interface DateTree {
  total: number;
  years: YearNode[];
}

export interface IndexProgress {
  /** Identifies the analysis run these numbers belong to. */
  runId: number;
  /** The folder being indexed — not necessarily the one on screen. */
  root: string;
  /** How long the run has been going, measured by the backend. */
  elapsedMs: number;
  scanned: number;
  indexed: number;
  total: number | null;
  done: boolean;
  currentPath?: string;
}

/**
 * The step of a run in flight, as the sidebar shows it: what is happening, how
 * far along it is, and a key that changes whenever the pace has to be measured
 * again (a new step, run or total).
 */
export interface RunStep {
  kind: "scan" | "index" | "vision";
  done: number;
  total: number | null;
  key: string;
}

export interface VisionProgress {
  runId: number;
  root: string;
  elapsedMs: number;
  processed: number;
  total: number;
  done: boolean;
}

/**
 * The indexing run in flight, as the backend sees it. Indexing outlives the
 * screen that started it, so the UI asks for this on mount rather than relying
 * on having heard the events.
 */
export interface IndexStatus {
  runId: number;
  root: string;
  elapsedMs: number;
  /** Walking + reading metadata, then the photo-analysis pass. */
  phase: "indexing" | "analyzing";
  scanned: number;
  indexed: number;
  total: number | null;
  processed: number;
  visionTotal: number;
}

/** The `index-cancelled` event: a run stopped before it finished. */
export interface IndexCancelled {
  runId: number;
  root: string;
}

/** A finished analysis run: indexing + photo analysis, end to end. */
export interface AnalysisRun {
  durationMs: number;
  finishedAt: number; // unix seconds
}

/** The `analysis-done` event: a run that just ended. */
export interface AnalysisDone extends AnalysisRun {
  runId: number;
  root: string;
}

// Inclusive date range in local time. `null` means unbounded on that side.
export interface DateRange {
  start: string | null; // ISO date "YYYY-MM-DD"
  end: string | null; // ISO date "YYYY-MM-DD"
}

export interface RecentFolder {
  path: string;
  name: string;
  lastOpened: number; // unix seconds
  count: number | null; // assets indexed last time, if known
  exists: boolean;
}

export interface QuickLocation {
  label: string;
  path: string;
  kind: string; // pictures | desktop | downloads | movies | drive
}

export interface QuickLocations {
  standard: QuickLocation[];
  drives: QuickLocation[];
}

// ---------- Slideshow ----------

/** A recurring calendar day (month+day, any year), e.g. a birthday. */
export interface SpecialDate {
  month: number; // 1-12
  day: number; // 1-31
  label?: string;
}

/** Everything needed to resolve and play a slideshow. Serialized into presets. */
export interface SlideshowConfig {
  kinds: Kind[]; // empty = all
  favoriteOnly: boolean;
  specialDates: SpecialDate[]; // empty = all dates
  windowDays: number; // ± days around each special date
  personClusterIds: number[]; // any-of; empty = anyone
  // Playback
  durationSec: number;
  shuffle: boolean;
  loop: boolean;
  crossfade: boolean;
  kenBurns: boolean;
  captions: boolean;
  muteVideo: boolean;
}

export const DEFAULT_SLIDESHOW_CONFIG: SlideshowConfig = {
  kinds: ["image", "video"],
  favoriteOnly: false,
  specialDates: [],
  windowDays: 0,
  personClusterIds: [],
  durationSec: 5,
  shuffle: true,
  loop: true,
  crossfade: true,
  kenBurns: true,
  captions: true,
  muteVideo: true,
};

/** An asset resolved for the slideshow, with caption extras. */
export interface SlideshowItem extends Asset {
  people: string[];
  place: string | null;
}

export interface SlideshowPreset {
  id: number;
  name: string;
  config: string; // serialized SlideshowConfig
  createdAt: number;
}

/** A persisted occasion (recurring month+day) with its asset count. */
export interface SavedSpecialDate {
  id: number;
  month: number;
  day: number;
  label: string | null;
  count: number;
}

/** Where home is: chosen by the user, or guessed from the photos. */
export interface TripHome {
  lat: number;
  lon: number;
  name: string | null;
  country: string | null;
  chosen: boolean;
}

/** A run of photos taken away from home (see trips.rs for the rules). */
export interface Trip {
  id: string;
  name: string;
  startTs: number;
  endTs: number;
  tzMin: number;
  /** Local dates where the photos were taken, `YYYY-MM-DD`. */
  startDate: string;
  endDate: string;
  nights: number;
  count: number;
  coverId: number;
  coverPath: string;
  coverKind: Kind;
  kmGround: number;
  kmAir: number;
  flights: number;
  countries: string[];
  regions: string[];
  cities: string[];
  highestM: number | null;
  highestId: number | null;
}

export interface TripTotals {
  trips: number;
  nights: number;
  kmGround: number;
  kmAir: number;
  flights: number;
  countries: number;
  regions: number;
}

export interface TripsOverview {
  home: TripHome | null;
  totals: TripTotals;
  /** Located photos and videos in the folder. */
  located: number;
  /** Newest first. */
  trips: Trip[];
}

export interface TripDay {
  date: string;
  count: number;
  km: number;
  places: string[];
  coverId: number | null;
  coverPath: string | null;
  coverKind: Kind | null;
  highestM: number | null;
  startTs: number;
  endTs: number;
}

export interface RoutePoint {
  lat: number;
  lon: number;
  ts: number;
  /** Index into the trip's days. */
  day: number;
  /** The hop that arrives here was a flight. */
  flight: boolean;
  /** Nearest town. */
  place: string | null;
  /** Metres above sea level, when the camera recorded it. */
  alt: number | null;
}

export interface TripDetail extends Trip {
  days: TripDay[];
  route: RoutePoint[];
}

/** A photo that holds a travel record. */
export interface TravelSpot {
  id: number;
  /** Metres for the highest photo, km for the farthest. */
  value: number;
  place: string | null;
  country: string | null;
  date: string;
}

export interface CountryVisit {
  country: string;
  code: string | null;
  photos: number;
  /** Visited regions, most photographed first. */
  regions: { name: string; photos: number }[];
  /** Every region the offline geocoder knows for the country. */
  known: string[];
}

/** Photos in one ~20 km cell, glowing on the globe. */
export interface GlobeGlow {
  lat: number;
  lon: number;
  n: number;
  /** When the cell was first photographed. */
  ts: number;
}

/** A trip's path from home and back, for the globe. */
export interface GlobeRoute {
  id: string;
  name: string;
  startTs: number;
  /** `[lat, lon, ts]`. */
  points: [number, number, number][];
  /** Whether the hop arriving at each point was a flight. */
  flights: boolean[];
}

export interface TravelOverview {
  home: TripHome | null;
  /** Years with located photos, newest first. */
  years: number[];
  totals: {
    located: number;
    trips: number;
    nights: number;
    kmGround: number;
    kmAir: number;
    flights: number;
    countries: number;
    regions: number;
    cities: number;
  };
  highest: TravelSpot | null;
  farthest: TravelSpot | null;
  longestDay: {
    date: string;
    km: number;
    tripId: string;
    tripName: string;
    places: string[];
    coverId: number | null;
  } | null;
  topPlace: { city: string; country: string | null; count: number; coverId: number } | null;
  golden: { count: number; of: number; coverId: number | null } | null;
  busiestDay: { date: string; count: number; place: string | null; coverId: number | null } | null;
  visited: CountryVisit[];
  glows: GlobeGlow[];
  routes: GlobeRoute[];
  /** The photos the records point at. */
  assets: Asset[];
}

/** One trip in Play My Year: what its title card says and the photos after it. */
export interface ReelTrip {
  id: string;
  name: string;
  startDate: string;
  endDate: string;
  nights: number;
  km: number;
  count: number;
  countries: string[];
  cover: Asset | null;
  photos: SlideshowItem[];
}

// ---------- Organize (src-tauri/src/organize) ----------

export type MonthStyle = "num-dot-lower" | "num-dot-name" | "num-name" | "num" | "name";

export interface OrgLayout {
  monthStyle: MonthStyle;
  dayFolders: boolean;
  typeFolders: boolean;
  typeNames: { image: string; video: string; audio: string; pdf: string };
  /** GoPro, Insta360 and DJI footage in a folder named after the camera, in place of its type folder. */
  cameraFolders: boolean;
  undated: string;
  unsupported: string;
  duplicates: string;
}

export interface OrgRunRecord {
  id: string;
  date: string;
  appVersion: string;
  mode: string;
  sources: string[];
  added: number;
  skipped: number;
  undated: number;
}

export interface OrgManifest {
  app: string;
  appVersion: string;
  format: number;
  created: string;
  layout: OrgLayout;
  runs: OrgRunRecord[];
}

/** What's in a destination folder already. */
export type OrgDetected =
  | { kind: "empty" }
  | { kind: "trove"; manifest: OrgManifest }
  | { kind: "newer"; format: number; appVersion: string }
  | { kind: "inferred"; layout: OrgLayout; share: number; years: number[] }
  | { kind: "other"; items: number };

export interface OrgDisk {
  free: number | null;
  device: number | null;
  isVolume: boolean;
  exists: boolean;
}

export interface OrgSource {
  path: string;
  files: number;
  bytes: number;
  device: number | null;
  isVolume: boolean;
}

export interface OrgScanInfo {
  sources: OrgSource[];
  files: number;
  bytes: number;
  destFiles: number;
  destBytes: number;
  unlisted: string[];
}

export interface OrgScanProgress {
  phase: "listing" | "dates" | "destination";
  done: number;
  total: number;
  source: number | null;
}

export type OrgKind = "image" | "video" | "audio" | "pdf";
export type OrgCopies = "keepOne" | "setAside" | "keepAll";

export interface OrgOptions {
  mode: "copy" | "move";
  layout: OrgLayout;
  include: OrgKind[];
  useModified: boolean;
  copies: OrgCopies;
  photosOriginals: boolean;
  downloadCloud: boolean;
  unsupportedFolder: boolean;
  sidecars: boolean;
  livePhotos: boolean;
}

export interface Tally {
  files: number;
  bytes: number;
}

/**
 * Where a file ends up. Written: dated, undated, unsupported, duplicates,
 * companion. Left: alreadyThere, copyOf, excluded, photosLibrary, cloud,
 * sidecarOff, unreadable, junk, link.
 */
export type OrgAfter =
  | "dated"
  | "undated"
  | "unsupported"
  | "duplicates"
  | "companion"
  | "alreadyThere"
  | "copyOf"
  | "excluded"
  | "photosLibrary"
  | "cloud"
  | "sidecarOff"
  | "unreadable"
  | "junk"
  | "link";

export interface OrgSummary {
  files: Tally;
  write: Tally;
  /** What was found, by kind: image, video, audio, pdf, sidecar, other, junk, link. */
  before: Record<string, Tally>;
  after: Partial<Record<OrgAfter, Tally>>;
  newFolders: number;
  renamed: number;
  years: { year: number; there: number; adding: number }[];
  /** Files only in iCloud, sorted or not. */
  cloud: Tally;
  /** Original files inside Photos libraries, copied or not. */
  photosLibrary: Tally;
  unlisted: string[];
}

export interface OrgFolder {
  dir: string;
  bucket: "dated" | "undated" | "unsupported" | "duplicates";
  year: number | null;
  month: number | null;
  day: number | null;
  files: number;
  bytes: number;
  exists: boolean;
}

export interface OrgFileRow {
  from: string;
  to: string | null;
  of: string | null;
  why: OrgAfter;
  size: number;
}

export type OrgFileGroup = "undated" | "copies" | "there" | "left" | "unsupported";

export interface OrgProgress {
  doneFiles: number;
  totalFiles: number;
  doneBytes: number;
  totalBytes: number;
  current: string;
  bytesPerSec: number;
  after: Partial<Record<OrgAfter, Tally>>;
}

export interface OrgRunResult {
  id: string;
  after: Partial<Record<OrgAfter, Tally>>;
  written: Tally;
  failures: { path: string; error: string }[];
  /** cancelled, full, gone, sourceGone; null when it finished. */
  stopped: string | null;
  secs: number;
}

export interface OrgUndoResult {
  removed: number;
  putBack: number;
  kept: string[];
  failures: { path: string; error: string }[];
}

export interface OrgBlocker {
  why: "excluded" | "photosLibrary" | "cloud" | "sidecarOff" | "unreadable" | "unlisted" | "notCopied";
  files: number;
  bytes: number;
  examples: string[];
}

export interface OrgOriginal {
  path: string;
  name: string;
  verdict: "safe" | "notYet" | "destInside" | "gone" | "cancelled";
  files: number;
  bytes: number;
  matched: number;
  blockers: OrgBlocker[];
  frees: number;
  isVolume: boolean;
  syncsIcloud: boolean;
  nameSaysKeep: boolean;
}

export interface OrgTrashed {
  original: string;
  inTrash: string;
  date: string;
}
