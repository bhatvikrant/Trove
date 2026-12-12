import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { confirm, message } from "@tauri-apps/plugin-dialog";
import { Sidebar } from "./components/Sidebar";
import { Toolbar, ZOOM_STEPS, type Segment } from "./components/Toolbar";
import { PhotoGrid, type PhotoGridHandle } from "./components/PhotoGrid";
import { Moments } from "./components/Moments";
import { Viewer } from "./components/Viewer";
import { PeoplePets } from "./components/PeoplePets";
import { DuplicatesView } from "./components/DuplicatesView";
import { OrganizeView } from "./components/organize/OrganizeView";
import { DeletedView } from "./components/DeletedView";
import { EmptyState } from "./components/EmptyState";
import { FilterChips } from "./components/FilterChips";
import { QueryReading } from "./components/QueryReading";
import { activeFacetCount } from "./components/FiltersMenu";
import { PlacesMap } from "./components/PlacesMap";
import { SettingsModal } from "./components/SettingsModal";
import { SlideshowSetup } from "./components/SlideshowSetup";
import { SlideshowPlayer, type PlayerItem } from "./components/SlideshowPlayer";
import { REEL_CONFIG } from "./yearReel";
import { OccasionsView } from "./components/OccasionsView";
import { TripsView } from "./components/TripsView";
import { TravelView } from "./components/TravelView";
import { TripView } from "./components/TripView";
import { HomePicker } from "./components/HomePicker";
import { Icon, type IconName } from "./components/Icons";
import { folderName } from "./paths";
import { showToast, Toaster } from "./toast";
import {
  addSpecialDate,
  cancelIndexing,
  deleteAsset,
  deleteSpecialDate,
  findDuplicates,
  getIndexStatus,
  getLastAnalysis,
  getLibrarySummary,
  getPeople,
  getPets,
  getPlaces,
  listDeleted,
  listLibrary,
  listPersonAssets,
  listPlaceAssets,
  listSlideshowAssets,
  listSpecialDates,
  getTrips,
  setHome,
  mergePeople,
  onAnalysisDone,
  onIndexCancelled,
  onIndexProgress,
  onMenuOpenFolder,
  onMenuSettings,
  onMenuHidePhotos,
  onVisionProgress,
  openInFinder,
  pickFolder,
  purgeDeleted,
  recoverDeleted,
  renameAsset,
  renamePerson,
  rescan,
  revealInFinder,
  searchAssets,
  setFavorite,
  setRoot,
} from "./api";
import {
  DEFAULT_SLIDESHOW_CONFIG,
  EMPTY_FILTER,
  type AnalysisRun,
  type Asset,
  type AssetFilter,
  type DeletedItem,
  type DuplicateGroup,
  type IndexProgress,
  type IndexStatus,
  type LibrarySummary,
  type Person,
  type PetGroup,
  type Places,
  type SavedSpecialDate,
  type TripsOverview,
  type SearchResult,
  type SlideshowConfig,
  type View,
  type VisionProgress,
  type RunStep,
} from "./types";
import { useRunEta } from "./runEta";

/**
 * How a run in flight describes itself. Shared by the sidebar footer and the
 * welcome screen's folder tile so the two can't drift apart.
 *
 * The index pass has two halves that report different numbers: the walk only
 * moves `scanned` and doesn't know the total until it ends, and the metadata
 * pass then climbs `indexed` towards it.
 */
function runLabel(progress: IndexProgress | null, vision: VisionProgress | null): string {
  if (vision) {
    return `Analysing photos… ${vision.processed.toLocaleString()} of ${vision.total.toLocaleString()}`;
  }
  if (progress && !progress.done) {
    return progress.total
      ? `Indexing… ${progress.indexed.toLocaleString()} of ${progress.total.toLocaleString()}`
      : `Scanning… ${progress.scanned.toLocaleString()} found`;
  }
  return "Analysing…";
}

function runStep(progress: IndexProgress | null, vision: VisionProgress | null): RunStep | null {
  if (vision) return { kind: "vision", done: vision.processed, total: vision.total, key: `v${vision.runId}:${vision.total}` };
  if (progress && !progress.done) {
    return progress.total
      ? { kind: "index", done: progress.indexed, total: progress.total, key: `i${progress.runId}:${progress.total}` }
      : { kind: "scan", done: progress.scanned, total: null, key: `s${progress.runId}` };
  }
  return null;
}

/** Optimistic progress shown between asking for a scan and the first event. */
const pendingIndex = (root: string): IndexProgress => ({
  runId: 0,
  root,
  elapsedMs: 0,
  scanned: 0,
  indexed: 0,
  total: null,
  done: false,
});

/** Views that show a grid of assets, and how each scopes the filter. */
function gridScope(view: View, f: AssetFilter): AssetFilter | null {
  switch (view.id) {
    case "library":
      return f;
    case "favorites":
      return { ...f, favorite: true };
    case "recent":
      return { ...f, collection: "recent" };
    case "screenshots":
      return { ...f, collection: "screenshots" };
    case "videos":
      return { ...f, kinds: ["video"] };
    case "photos":
      return { ...f, kinds: ["image"] };
    case "audio":
      return { ...f, kinds: ["audio"] };
    case "pdfs":
      return { ...f, kinds: ["pdf"] };
    case "pets":
      return { ...f, collection: view.key };
    case "person":
    case "place":
      return f;
    default:
      return null;
  }
}

const VIEW_META: Record<View["id"], { title: string; icon: IconName; empty: string; hint: string }> = {
  library: { title: "Library", icon: "library", empty: "No photos or videos yet", hint: "Everything Trove finds in this folder shows up here, newest first." },
  favorites: { title: "Favourites", icon: "heart", empty: "No Favourites", hint: "Select a photo and press . (full stop), or click the heart, to add it here." },
  recent: { title: "Recently Saved", icon: "recent", empty: "Nothing saved recently", hint: "Files added to this folder in the last 30 days appear here." },
  map: { title: "Map", icon: "map", empty: "No places yet", hint: "Photos with location data appear on the map." },
  videos: { title: "Videos", icon: "video", empty: "No Videos", hint: "Videos in this folder appear here." },
  screenshots: { title: "Screenshots", icon: "screenshot", empty: "No Screenshots", hint: "Screenshots from your Mac, iPhone and screenshot apps are gathered here automatically." },
  people: { title: "People & Pets", icon: "people", empty: "", hint: "" },
  photos: { title: "Photos", icon: "photo", empty: "No Photos", hint: "Still images in this folder appear here." },
  audio: { title: "Audio", icon: "audio", empty: "No Audio", hint: "Audio files in this folder appear here." },
  pdfs: { title: "PDFs", icon: "pdf", empty: "No PDFs", hint: "PDF documents in this folder appear here." },
  occasions: { title: "Occasions", icon: "calendar", empty: "", hint: "" },
  trips: { title: "Trips", icon: "suitcase", empty: "", hint: "" },
  travel: { title: "Travel", icon: "globe", empty: "", hint: "" },
  trip: { title: "Trip", icon: "suitcase", empty: "", hint: "" },
  duplicates: { title: "Duplicates", icon: "duplicates", empty: "", hint: "" },
  organize: { title: "Organize", icon: "sort", empty: "", hint: "" },
  deleted: { title: "Recently Deleted", icon: "trash", empty: "", hint: "" },
  person: { title: "Person", icon: "people", empty: "No photos", hint: "No photos of this person match the current filters." },
  pets: { title: "Pets", icon: "paw", empty: "No photos", hint: "No photos match the current filters." },
  place: { title: "Place", icon: "pin", empty: "No photos", hint: "No photos from this place match the current filters." },
};

const ZOOM_KEY = "trove.grid.zoom";
const SEGMENT_KEY = "trove.library.segment";
const SIDEBAR_KEY = "trove.sidebar.hidden";

/** Delimiters the backend wraps matched words in (see `fts::MARK_OPEN`). */
const MARK_OPEN = "\u0001";
const MARK_CLOSE = "\u0002";

function Snippet({ text }: { text: string }) {
  const parts: React.ReactNode[] = [];
  let rest = text;
  let k = 0;
  while (rest.length) {
    const a = rest.indexOf(MARK_OPEN);
    if (a < 0) {
      parts.push(rest);
      break;
    }
    const b = rest.indexOf(MARK_CLOSE, a);
    parts.push(rest.slice(0, a));
    parts.push(<mark key={k++}>{rest.slice(a + 1, b < 0 ? undefined : b)}</mark>);
    rest = b < 0 ? "" : rest.slice(b + 1);
  }
  return <>{parts}</>;
}

interface ViewerState {
  id: number;
  from: DOMRect | null;
  renaming: boolean;
  /** A fixed sequence to step through (a duplicates group); else the grid's. */
  list: Asset[] | null;
}

export default function App() {
  const [root, setRootPath] = useState<string | null>(null);
  const [progress, setProgress] = useState<IndexProgress | null>(null);
  // The folder the run in flight belongs to, or null when nothing is indexing.
  // Deliberately separate from `root`: indexing keeps going after the user
  // returns to the welcome screen, and starts before a folder is open when a
  // launch resumes the last one.
  const [indexRoot, setIndexRoot] = useState<string | null>(null);
  const [vision, setVision] = useState<VisionProgress | null>(null);
  const [runStart, setRunStart] = useState<number | null>(null);
  const [lastAnalysis, setLastAnalysis] = useState<AnalysisRun | null>(null);

  const [view, setView] = useState<View>({ id: "library" });
  const [segment, setSegment] = useState<Segment>(
    () => (localStorage.getItem(SEGMENT_KEY) as Segment) || "all"
  );
  const [yearFocus, setYearFocus] = useState<number | null>(null);
  const pendingMonth = useRef<{ year: number; month: number } | null>(null);
  const [zoom, setZoom] = useState(() => {
    const z = Number(localStorage.getItem(ZOOM_KEY));
    return Number.isInteger(z) && z >= 0 && z < ZOOM_STEPS.length ? z : 2;
  });
  const [sidebarHidden, setSidebarHidden] = useState(
    () => localStorage.getItem(SIDEBAR_KEY) === "1"
  );
  const [filter, setFilter] = useState<AssetFilter>(EMPTY_FILTER);
  const [query, setQuery] = useState("");
  const [search, setSearch] = useState<SearchResult | null>(null);

  const [assets, setAssets] = useState<Asset[] | null>(null);
  const [summary, setSummary] = useState<LibrarySummary | null>(null);
  const [places, setPlaces] = useState<Places | null>(null);
  const [people, setPeople] = useState<Person[] | null>(null);
  const [pets, setPets] = useState<PetGroup[] | null>(null);
  const [occasions, setOccasions] = useState<SavedSpecialDate[] | null>(null);
  const [trips, setTrips] = useState<TripsOverview | null>(null);
  const [homePicker, setHomePicker] = useState(false);
  const [pickerPlaces, setPickerPlaces] = useState<Places | null>(null);
  const [dups, setDups] = useState<DuplicateGroup[] | null>(null);
  const [deleted, setDeleted] = useState<DeletedItem[] | null>(null);
  const [deletedSel, setDeletedSel] = useState<Set<number>>(new Set());
  const [gridSel, setGridSel] = useState(0);

  const [viewer, setViewer] = useState<ViewerState | null>(null);
  // Bumped after anything that changes what's indexed (rename, delete,
  // favourite, a scan landing) so every view refetches.
  const [dataVersion, setDataVersion] = useState(0);
  const bump = useCallback(() => setDataVersion((v) => v + 1), []);

  const [dragging, setDragging] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [slideshowSetup, setSlideshowSetup] = useState(false);
  const [slideshow, setSlideshow] = useState<{ items: PlayerItem[]; config: SlideshowConfig } | null>(null);
  const [fullscreen, setFullscreen] = useState(false);

  const gridRef = useRef<PhotoGridHandle>(null);
  const rootRef = useRef(root);
  rootRef.current = root;
  const filterRef = useRef(filter);
  filterRef.current = filter;

  useEffect(() => localStorage.setItem(ZOOM_KEY, String(zoom)), [zoom]);
  useEffect(() => localStorage.setItem(SEGMENT_KEY, segment), [segment]);
  useEffect(() => localStorage.setItem(SIDEBAR_KEY, sidebarHidden ? "1" : "0"), [sidebarHidden]);

  // ---------- Indexing run bookkeeping ----------

  const runIdRef = useRef<number | null>(null);
  // A run the user stopped; straggler events tagged with it are ignored.
  const stoppedRunRef = useRef<number | null>(null);
  // Run ids only increase, so anything below the newest is superseded.
  const newestRunRef = useRef(0);
  const indexRootRef = useRef<string | null>(null);
  indexRootRef.current = indexRoot;

  const staleEvent = useCallback((runId: number) => {
    if (runId === stoppedRunRef.current || runId < newestRunRef.current) return true;
    newestRunRef.current = runId;
    return false;
  }, []);
  const beginClock = useCallback(() => {
    runIdRef.current = null;
    setRunStart(Date.now());
  }, []);
  const startClock = useCallback((runId: number, elapsed: number) => {
    if (runIdRef.current === runId) return;
    runIdRef.current = runId;
    setRunStart(Date.now() - elapsed);
  }, []);
  const clearRun = useCallback(() => {
    setIndexRoot(null);
    setProgress(null);
    setVision(null);
    setRunStart(null);
    runIdRef.current = null;
  }, []);

  useEffect(() => {
    let un: (() => void) | undefined;
    onAnalysisDone((r) => {
      if (staleEvent(r.runId)) return;
      setRunStart(null);
      setVision(null);
      setIndexRoot((cur) => (cur === r.root ? null : cur));
      if (r.root === rootRef.current) {
        setLastAnalysis({ durationMs: r.durationMs, finishedAt: r.finishedAt });
        bump();
      }
    }).then((fn) => (un = fn));
    return () => un?.();
  }, [staleEvent, bump]);

  useEffect(() => {
    let un: (() => void) | undefined;
    onIndexCancelled((c) => {
      stoppedRunRef.current = c.runId;
      clearRun();
    }).then((fn) => (un = fn));
    return () => un?.();
  }, [clearRun]);

  const adoptStatus = useCallback(
    (s: IndexStatus) => {
      setIndexRoot(s.root);
      startClock(s.runId, s.elapsedMs);
      setProgress({
        runId: s.runId,
        root: s.root,
        elapsedMs: s.elapsedMs,
        scanned: s.scanned,
        indexed: s.indexed,
        total: s.total,
        done: s.phase === "analyzing",
      });
      setVision(
        s.phase === "analyzing"
          ? { runId: s.runId, root: s.root, elapsedMs: s.elapsedMs, processed: s.processed, total: s.visionTotal, done: false }
          : null
      );
    },
    [startClock]
  );

  // Indexing outlives the screen that started it, so ask what's running.
  useEffect(() => {
    let dropped = false;
    getIndexStatus()
      .then((s) => {
        if (dropped || !s || indexRootRef.current) return;
        adoptStatus(s);
      })
      .catch(() => {});
    return () => {
      dropped = true;
    };
  }, [adoptStatus]);

  useEffect(() => {
    if (!root) {
      setLastAnalysis(null);
      return;
    }
    getLastAnalysis().then(setLastAnalysis).catch(() => setLastAnalysis(null));
  }, [root]);

  // Index progress: refresh what's on screen as items stream in, throttled —
  // the grid refetches the whole list, so not on every event.
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let last = 0;
    onIndexProgress((p) => {
      if (staleEvent(p.runId)) return;
      setProgress(p);
      setIndexRoot(p.root);
      startClock(p.runId, p.elapsedMs);
      if (p.root !== rootRef.current) return;
      const now = performance.now();
      if (p.done || now - last > 2500) {
        last = now;
        bump();
      }
    }).then((fn) => (unlisten = fn));
    return () => unlisten?.();
  }, [startClock, staleEvent, bump]);

  useEffect(() => {
    let un: (() => void) | undefined;
    let last = 0;
    onVisionProgress((p) => {
      if (staleEvent(p.runId)) return;
      setVision(p.done ? null : p);
      setIndexRoot(p.root);
      startClock(p.runId, p.elapsedMs);
      // Analysis feeds Screenshots, Pets and People; refresh those slowly.
      const now = performance.now();
      if (p.root === rootRef.current && now - last > 8000) {
        last = now;
        bump();
      }
    }).then((fn) => (un = fn));
    return () => un?.();
  }, [startClock, staleEvent, bump]);

  useEffect(() => {
    let un: (() => void) | undefined;
    onMenuSettings(() => setSettingsOpen(true)).then((fn) => (un = fn));
    return () => un?.();
  }, []);

  // ---------- Data for the current view ----------

  useEffect(() => {
    if (!root) return;
    getLibrarySummary().then(setSummary).catch(() => {});
  }, [root, dataVersion]);

  // Organize is mounted on first visit and kept, so a run survives switching views.
  const [organizeOpened, setOrganizeOpened] = useState(false);
  useEffect(() => {
    if (view.id === "organize") setOrganizeOpened(true);
  }, [view.id]);

  const scope = useMemo(() => gridScope(view, filter), [view, filter]);
  const viewKey = JSON.stringify(view);
  const lastViewKey = useRef(viewKey);

  useEffect(() => {
    if (!root || !scope) return;
    // A different view starts empty; the same view refreshing keeps showing
    // what it had until the new list lands, so a live scan doesn't flicker.
    if (lastViewKey.current !== viewKey) {
      setAssets(null);
      lastViewKey.current = viewKey;
    }
    let alive = true;
    const req =
      view.id === "person"
        ? listPersonAssets({ clusterId: view.clusterId, filter: scope })
        : view.id === "place"
          ? listPlaceAssets({ country: view.country, city: view.city ?? null, filter: scope })
          : listLibrary(scope);
    req
      .then((list) => {
        if (!alive) return;
        // Person and place lists come back oldest first; the grid is newest first.
        setAssets(view.id === "person" || view.id === "place" ? [...list].reverse() : list);
      })
      .catch((e) => console.error("listing failed", e));
    return () => {
      alive = false;
    };
  }, [root, scope, viewKey, dataVersion]); // eslint-disable-line react-hooks/exhaustive-deps

  // Search: debounced, scoped to whatever the current view shows.
  useEffect(() => {
    const q = query.trim();
    if (!root || !q) {
      setSearch(null);
      return;
    }
    let alive = true;
    const t = window.setTimeout(() => {
      searchAssets(q, scope ?? filter)
        .then((r) => alive && setSearch(r))
        .catch((e) => console.error("search failed", e));
    }, 160);
    return () => {
      alive = false;
      window.clearTimeout(t);
    };
  }, [query, root, scope, filter, dataVersion]);

  useEffect(() => {
    if (!root || view.id !== "map") return;
    getPlaces(filter).then(setPlaces).catch((e) => console.error("get_places failed", e));
  }, [root, view.id, filter, dataVersion]);

  useEffect(() => {
    if (!root || view.id !== "people") return;
    getPeople(filter).then(setPeople).catch((e) => console.error("get_people failed", e));
    getPets(filter).then(setPets).catch(() => setPets([]));
  }, [root, view.id, filter, dataVersion]);

  // Trips span the whole folder, so the browse filters don't apply to them.
  useEffect(() => {
    if (!root || (view.id !== "trips" && view.id !== "trip")) return;
    getTrips().then(setTrips).catch((e) => console.error("get_trips failed", e));
  }, [root, view.id, dataVersion]);

  useEffect(() => {
    if (homePicker) getPlaces().then(setPickerPlaces).catch(() => setPickerPlaces(null));
  }, [homePicker]);

  const chooseHome = useCallback(async (lat: number | null, lon: number | null) => {
    setHomePicker(false);
    try {
      await setHome(lat, lon);
      setTrips(await getTrips());
    } catch (e) {
      await message(String(e), { title: "Couldn’t set home", kind: "error" });
    }
  }, []);

  const refreshOccasions = useCallback(() => {
    listSpecialDates().then(setOccasions).catch(() => setOccasions([]));
  }, []);
  useEffect(() => {
    if (root && view.id === "occasions") refreshOccasions();
  }, [root, view.id, dataVersion, refreshOccasions]);

  // Duplicates are found when the view opens, not on every data change —
  // hashing is real work, and the view edits its own list as you resolve it.
  const [dupRun, setDupRun] = useState(0);
  useEffect(() => {
    if (!root || view.id !== "duplicates") return;
    let alive = true;
    setDups(null);
    findDuplicates()
      .then((g) => alive && setDups(g))
      .catch((e) => {
        console.error("find_duplicates failed", e);
        if (alive) setDups([]);
      });
    return () => {
      alive = false;
    };
  }, [root, view.id, dupRun]);

  useEffect(() => {
    if (!root || view.id !== "deleted") return;
    listDeleted()
      .then((d) => {
        setDeleted(d);
        setDeletedSel((sel) => new Set([...sel].filter((id) => d.some((x) => x.id === id))));
      })
      .catch(() => setDeleted([]));
  }, [root, view.id, dataVersion]);

  // Years/Months → All Photos lands on the month that was picked.
  useEffect(() => {
    const m = pendingMonth.current;
    if (!m || segment !== "all" || !assets) return;
    pendingMonth.current = null;
    requestAnimationFrame(() => gridRef.current?.scrollToMonth(m.year, m.month));
  }, [segment, assets]);

  // ---------- Navigation ----------

  const goTo = useCallback((v: View) => {
    setViewer(null);
    setQuery("");
    setView(v);
  }, []);

  const searching = query.trim().length > 0;
  /** What the grid is showing right now — search results or the view's list. */
  const shown: Asset[] | null = searching ? (search?.hits ?? null) : assets;

  const viewerList = viewer?.list ?? shown ?? [];
  const viewerIndex = viewer ? viewerList.findIndex((a) => a.id === viewer.id) : -1;
  const viewerAsset = viewerIndex >= 0 ? viewerList[viewerIndex] : null;

  // The viewed asset left the list (deleted elsewhere, filtered out): close.
  useEffect(() => {
    if (viewer && shown && !viewer.list && viewerIndex < 0) setViewer(null);
  }, [viewer, shown, viewerIndex]);

  const openViewer = useCallback((a: Asset, from: DOMRect | null, list: Asset[] | null = null) => {
    setViewer({ id: a.id, from, renaming: false, list });
  }, []);

  const closeViewer = useCallback(() => {
    const id = viewer?.id;
    setViewer(null);
    if (id !== undefined) {
      requestAnimationFrame(() => {
        gridRef.current?.revealAsset(id);
        gridRef.current?.focus();
      });
    }
  }, [viewer]);

  const stepViewer = useCallback(
    (delta: number) => {
      if (!viewer || viewerList.length === 0 || viewerIndex < 0) return;
      const n = viewerList.length;
      const next = viewerList[(viewerIndex + delta + n) % n];
      setViewer({ ...viewer, id: next.id, from: null, renaming: false });
    },
    [viewer, viewerList, viewerIndex]
  );

  // ---------- Asset actions ----------

  const patchAssets = useCallback((ids: Set<number>, patch: Partial<Asset>) => {
    const apply = <T extends Asset>(list: T[] | null) =>
      list ? list.map((a) => (ids.has(a.id) ? { ...a, ...patch } : a)) : list;
    setAssets(apply);
    setSearch((r) => (r ? { ...r, hits: apply(r.hits) ?? r.hits } : r));
    setViewer((v) => (v?.list ? { ...v, list: apply(v.list) } : v));
  }, []);

  const handleFavorite = useCallback(
    async (list: Asset[], favorite: boolean) => {
      const ids = new Set(list.map((a) => a.id));
      patchAssets(ids, { favorite });
      try {
        for (const a of list) if (a.favorite !== favorite) await setFavorite(a.id, favorite);
        showToast(
          favorite
            ? list.length === 1 ? "Added to Favourites" : `Added ${list.length} items to Favourites`
            : list.length === 1 ? "Removed from Favourites" : `Removed ${list.length} items from Favourites`
        );
      } catch (e) {
        await message(String(e), { title: "Couldn’t update favourites", kind: "error" });
      }
      bump();
    },
    [patchAssets, bump]
  );

  const handleRename = useCallback(
    async (asset: Asset, newName: string) => {
      const trimmed = newName.trim();
      if (!trimmed || trimmed === asset.name) return;
      try {
        const updated = await renameAsset(asset.path, trimmed);
        patchAssets(new Set([asset.id]), updated);
        showToast(`Renamed to “${trimmed}”`, { kind: "success" });
        bump();
      } catch (e) {
        await message(String(e), { title: "Couldn’t rename", kind: "error" });
      }
    },
    [patchAssets, bump]
  );

  const handleRecover = useCallback(
    async (ids: number[]) => {
      if (ids.length === 0) return;
      try {
        const n = await recoverDeleted(ids);
        showToast(n === 1 ? "Recovered 1 item" : `Recovered ${n} items`, { kind: "success" });
        // Recovering triggers a rescan; the progress events refresh the views.
        setProgress(rootRef.current ? pendingIndex(rootRef.current) : null);
        setIndexRoot(rootRef.current);
        beginClock();
      } catch (e) {
        await message(String(e), { title: "Couldn’t recover", kind: "error" });
      }
      bump();
    },
    [bump, beginClock]
  );

  /** Move assets to Recently Deleted, with an Undo that puts them back. */
  const handleDelete = useCallback(
    async (list: Asset[]) => {
      if (list.length === 0) return;
      const ids = new Set(list.map((a) => a.id));
      // Step the viewer off what's leaving before it disappears.
      if (viewer && ids.has(viewer.id)) {
        const at = viewerList.findIndex((a) => a.id === viewer.id);
        const after = viewerList.slice(at + 1).find((a) => !ids.has(a.id));
        const before = [...viewerList.slice(0, at)].reverse().find((a) => !ids.has(a.id));
        const next = after ?? before;
        setViewer(
          next
            ? { ...viewer, id: next.id, from: null, renaming: false, list: viewer.list?.filter((a) => !ids.has(a.id)) ?? null }
            : null
        );
      }
      const drop = <T extends Asset>(l: T[] | null) => (l ? l.filter((a) => !ids.has(a.id)) : l);
      setAssets(drop);
      setSearch((r) => (r ? { ...r, hits: drop(r.hits) ?? r.hits } : r));

      const binIds: number[] = [];
      let trashed = 0;
      for (const a of list) {
        try {
          const r = await deleteAsset(a.path);
          if (r.deletedId !== null) binIds.push(r.deletedId);
          else trashed++;
        } catch (e) {
          await message(String(e), { title: `Couldn’t delete “${a.name}”`, kind: "error" });
        }
      }
      bump();
      if (binIds.length) {
        const what = list.length === 1 ? `“${list[0].name}”` : `${binIds.length} items`;
        showToast(`Moved ${what} to Recently Deleted`, {
          action: { label: "Undo", onClick: () => handleRecover(binIds) },
          duration: 6000,
        });
      }
      if (trashed) {
        showToast(trashed === 1 ? "Moved 1 item to the Trash" : `Moved ${trashed} items to the Trash`);
      }
    },
    [viewer, viewerList, bump, handleRecover]
  );

  const handleReveal = useCallback((a: Asset) => {
    revealInFinder(a.path).catch((e) => showToast(String(e), { kind: "error" }));
  }, []);
  const handleCopyPath = useCallback((a: Asset) => {
    navigator.clipboard?.writeText(a.path);
    showToast("Copied path");
  }, []);
  const handleRenameRequest = useCallback((a: Asset) => {
    setViewer({ id: a.id, from: null, renaming: true, list: null });
  }, []);

  // ---------- People, occasions, slideshow ----------

  const handleRenamePerson = useCallback(async (clusterId: number, name: string) => {
    try {
      await renamePerson(clusterId, name);
      setPeople((ps) => ps?.map((p) => (p.clusterId === clusterId ? { ...p, name: name.trim() || null } : p)) ?? ps);
      setView((v) => (v.id === "person" && v.clusterId === clusterId ? { ...v, name: name.trim() || null } : v));
      showToast(name.trim() ? `Named “${name.trim()}”` : "Name cleared", { kind: "success" });
    } catch (e) {
      await message(String(e), { title: "Couldn’t rename", kind: "error" });
    }
  }, []);

  const handleMergePeople = useCallback(async (source: number, target: number) => {
    setPeople((ps) => (ps ? ps.filter((p) => p.clusterId !== source) : ps));
    try {
      await mergePeople(source, target);
      setPeople(await getPeople(filterRef.current));
      showToast("Merged people", { kind: "success" });
    } catch (e) {
      await message(String(e), { title: "Couldn’t merge", kind: "error" });
      getPeople(filterRef.current).then(setPeople).catch(() => {});
    }
  }, []);

  // Play My Year: the Travel page hands over ready-made slides.
  const playYear = useCallback((items: PlayerItem[]) => setSlideshow({ items, config: REEL_CONFIG }), []);

  const handleStartSlideshow = useCallback(async (config: SlideshowConfig) => {
    try {
      const items = await listSlideshowAssets(config);
      if (items.length === 0) {
        showToast("No photos or videos match this slideshow");
        return;
      }
      setSlideshowSetup(false);
      setSlideshow({ items, config });
    } catch (e) {
      await message(String(e), { title: "Couldn’t start slideshow", kind: "error" });
    }
  }, []);

  const handleAddOccasion = useCallback(async (month: number, day: number, label: string | null) => {
    try {
      const row = await addSpecialDate(month, day, label);
      setOccasions((os) => [...(os ?? []), row].sort((a, b) => a.month - b.month || a.day - b.day));
      showToast(`Added ${label ?? "occasion"}`, { kind: "success" });
    } catch (e) {
      await message(String(e), { title: "Couldn’t add", kind: "error" });
    }
  }, []);

  const handleDeleteOccasion = useCallback(
    async (id: number) => {
      setOccasions((os) => (os ? os.filter((o) => o.id !== id) : os));
      try {
        await deleteSpecialDate(id);
      } catch {
        refreshOccasions();
      }
    },
    [refreshOccasions]
  );

  const handlePlayOccasion = useCallback(
    (o: SavedSpecialDate) =>
      handleStartSlideshow({
        ...DEFAULT_SLIDESHOW_CONFIG,
        specialDates: [{ month: o.month, day: o.day, label: o.label ?? undefined }],
      }),
    [handleStartSlideshow]
  );

  const handleOnThisDay = useCallback(() => {
    const now = new Date();
    handleStartSlideshow({
      ...DEFAULT_SLIDESHOW_CONFIG,
      specialDates: [{ month: now.getMonth() + 1, day: now.getDate() }],
    });
  }, [handleStartSlideshow]);

  // ---------- Duplicates & Recently Deleted ----------

  const handleKeep = useCallback(
    async (keep: Asset, discard: Asset[]) => {
      setDups((gs) => gs?.filter((g) => !g.assets.some((a) => a.id === keep.id)) ?? gs);
      await handleDelete(discard);
    },
    [handleDelete]
  );

  const handlePurge = useCallback(
    async (ids: number[]) => {
      if (ids.length === 0) return;
      const ok = await confirm(
        ids.length === 1
          ? "This item will be moved to the macOS Trash."
          : `These ${ids.length.toLocaleString()} items will be moved to the macOS Trash.`,
        { title: "Delete from Trove?", kind: "warning", okLabel: "Delete", cancelLabel: "Cancel" }
      );
      if (!ok) return;
      try {
        await purgeDeleted(ids);
        setDeletedSel(new Set());
        showToast(ids.length === 1 ? "Moved to the Trash" : `Moved ${ids.length} items to the Trash`);
      } catch (e) {
        await message(String(e), { title: "Couldn’t delete", kind: "error" });
      }
      bump();
    },
    [bump]
  );

  // ---------- Folder ----------

  const openFolderPath = useCallback(
    async (path: string) => {
      setViewer(null);
      setAssets(null);
      setSummary(null);
      const attaching = indexRootRef.current === path;
      if (!attaching) {
        setProgress(pendingIndex(path));
        setVision(null);
        setIndexRoot(path);
        beginClock();
      }
      try {
        const resolved = await setRoot(path);
        setRootPath(resolved);
        if (!attaching) setIndexRoot(resolved);
      } catch (e) {
        if (!attaching) clearRun();
        await message(String(e), { title: "Couldn’t open folder", kind: "error" });
      }
    },
    [beginClock, clearRun]
  );

  const handlePickFolder = useCallback(async () => {
    const folder = await pickFolder();
    if (folder) openFolderPath(folder);
  }, [openFolderPath]);

  useEffect(() => {
    let un: (() => void) | undefined;
    onMenuOpenFolder(() => handlePickFolder()).then((fn) => (un = fn));
    return () => un?.();
  }, [handlePickFolder]);

  useEffect(() => {
    let un: (() => void) | undefined;
    try {
      const win = getCurrentWindow();
      const sync = () => win.isFullscreen().then(setFullscreen).catch(() => {});
      sync();
      win.onResized(sync).then((fn) => (un = fn)).catch(() => {});
    } catch {
      /* not running inside the Tauri webview */
    }
    return () => un?.();
  }, []);

  // Drag a folder onto the welcome screen to open it.
  useEffect(() => {
    let un: (() => void) | undefined;
    try {
      getCurrentWebview()
        .onDragDropEvent((event) => {
          if (rootRef.current) {
            setDragging(false);
            return;
          }
          const p = event.payload;
          if (p.type === "enter" || p.type === "over") setDragging(true);
          else if (p.type === "leave") setDragging(false);
          else if (p.type === "drop") {
            setDragging(false);
            if (p.paths && p.paths.length) openFolderPath(p.paths[0]);
          }
        })
        .then((fn) => (un = fn))
        .catch(() => {});
    } catch {
      /* not running inside the Tauri webview */
    }
    return () => un?.();
  }, [openFolderPath]);

  const handleRescan = useCallback(async () => {
    if (!root) return;
    setProgress(pendingIndex(root));
    setIndexRoot(root);
    beginClock();
    showToast("Rescanning for changes…");
    await rescan();
  }, [root, beginClock]);

  const handleCancelIndexing = useCallback(async () => {
    const target = indexRootRef.current;
    const name = target ? folderName(target) : null;
    stoppedRunRef.current = runIdRef.current;
    clearRun();
    try {
      await cancelIndexing();
      showToast(name ? `Stopped indexing “${name}”` : "Stopped indexing");
    } catch (e) {
      await message(String(e), { title: "Couldn’t stop indexing", kind: "error" });
    }
  }, [clearRun]);

  const handleHome = useCallback(() => {
    setRootPath(null);
    setViewer(null);
    setAssets(null);
    setSummary(null);
    setFilter(EMPTY_FILTER);
    setQuery("");
    setView({ id: "library" });
    setPeople(null);
    setPets(null);
    setPlaces(null);
    setTrips(null);
    setDups(null);
    setDeleted(null);
  }, []);

  // Hide Photos: blur every photo and video, for screen sharing and recordings.
  // Remembered across launches, so a recording never starts with them showing.
  const [photosHidden, setPhotosHidden] = useState(() => localStorage.getItem("trove.hidePhotos") === "1");
  useEffect(() => {
    document.documentElement.classList.toggle("photos-hidden", photosHidden);
    localStorage.setItem("trove.hidePhotos", photosHidden ? "1" : "0");
  }, [photosHidden]);
  const lastHideToggle = useRef(0);
  const hiddenRef = useRef(photosHidden);
  hiddenRef.current = photosHidden;
  const togglePhotosHidden = useCallback(() => {
    // The menu shortcut and the key handler can both see one press.
    const now = performance.now();
    if (now - lastHideToggle.current < 300) return;
    lastHideToggle.current = now;
    const next = !hiddenRef.current;
    setPhotosHidden(next);
    showToast(next ? "Photos hidden. ⇧⌘H shows them again." : "Photos showing");
  }, []);
  useEffect(() => {
    let un: (() => void) | undefined;
    onMenuHidePhotos(togglePhotosHidden).then((fn) => (un = fn));
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey && e.shiftKey && !e.altKey && e.key.toLowerCase() === "h") {
        e.preventDefault();
        togglePhotosHidden();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      un?.();
      window.removeEventListener("keydown", onKey);
    };
  }, [togglePhotosHidden]);

  // ⌃⌘S toggles the sidebar, as in Photos.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey && e.ctrlKey && e.key.toLowerCase() === "s") {
        e.preventDefault();
        setSidebarHidden((h) => !h);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // ---------- Derived ----------

  const showingRun = indexRoot !== null && indexRoot === root;
  const running = showingRun && runStart !== null;
  const indexing = showingRun && !!progress && !progress.done;

  const runPct = useMemo(() => {
    if (vision) return vision.total > 0 ? Math.min(100, (vision.processed / vision.total) * 100) : null;
    if (progress && !progress.done && progress.total) return Math.min(100, (progress.indexed / progress.total) * 100);
    return null;
  }, [progress, vision]);
  const label = useMemo(() => runLabel(progress, vision), [progress, vision]);
  const step = useMemo(() => runStep(progress, vision), [progress, vision]);
  const runLeftMs = useRunEta(running && step ? step.key : null, step?.done ?? 0, step?.total ?? null);
  const folderIndexing = useMemo(
    () => (indexRoot ? { root: indexRoot, label, pct: runPct } : null),
    [indexRoot, label, runPct]
  );

  const meta = VIEW_META[view.id];
  const title =
    searching
      ? "Search"
      : view.id === "person"
        ? view.name ?? "Unnamed Person"
        : view.id === "pets"
          ? view.label
          : view.id === "place"
            ? view.city ?? view.country
            : view.id === "trip"
              ? view.name
              : meta.title;

  const count = (n: number) => `${n.toLocaleString()} ${n === 1 ? "item" : "items"}`;
  const subtitle = (() => {
    if (searching)
      return search ? `${count(search.hits.length)} for “${query.trim()}”` : "Searching…";
    if (scope && assets) {
      if (gridSel > 1) return `${gridSel.toLocaleString()} of ${count(assets.length)} selected`;
      return count(assets.length);
    }
    if (view.id === "map" && places) {
      // `total` counts everything in the filter, located or not.
      const located = places.total - places.noLocation;
      return `${located.toLocaleString()} located${places.noLocation ? ` · ${places.noLocation.toLocaleString()} without location` : ""}`;
    }
    if (view.id === "deleted" && deleted) {
      return deletedSel.size ? `${deletedSel.size} of ${count(deleted.length)} selected` : count(deleted.length);
    }
    if (view.id === "duplicates" && dups) return `${dups.length.toLocaleString()} ${dups.length === 1 ? "group" : "groups"}`;
    return null;
  })();

  const isGrid = searching || !!scope;
  const showMoments = !searching && view.id === "library" && segment !== "all";
  const filtersApply =
    view.id !== "occasions" && view.id !== "duplicates" && view.id !== "deleted" && view.id !== "trips" && view.id !== "trip" && view.id !== "travel";
  const hasFacets = activeFacetCount(filter) > 0;

  const toolbarActions = (() => {
    if (searching) return null;
    if (view.id === "duplicates") {
      return (
        <button className="tb-btn" onClick={() => setDupRun((n) => n + 1)} title="Look again" aria-label="Look for duplicates again">
          <Icon name="refresh" size={16} />
        </button>
      );
    }
    if (view.id === "deleted" && deleted && deleted.length > 0) {
      const ids = deletedSel.size ? [...deletedSel] : deleted.map((d) => d.id);
      const all = deletedSel.size === 0;
      return (
        <>
          <button className="btn" onClick={() => handleRecover(ids)}>
            {all ? "Recover All" : "Recover"}
          </button>
          <button className="btn danger" onClick={() => handlePurge(ids)}>
            {all ? "Delete All" : "Delete"}
          </button>
        </>
      );
    }
    return null;
  })();

  const backFrom: (() => void) | undefined =
    !searching && (view.id === "person" || view.id === "pets")
      ? () => goTo({ id: "people" })
      : !searching && view.id === "place"
        ? () => goTo({ id: "map" })
        : !searching && view.id === "trip"
          ? () => goTo({ id: "trips" })
          : undefined;

  const emptyGrid = (() => {
    if (searching) {
      return (
        <div className="empty">
          <Icon name="search" size={40} className="empty-icon" />
          <h2>No Results</h2>
          <p>
            Nothing matches “{query.trim()}”. Try fewer words, or a place, person or date this
            library has — ask in plain words, like “photos in Goa last summer”.
          </p>
        </div>
      );
    }
    if (hasFacets || filter.start || filter.end) {
      return (
        <div className="empty">
          <Icon name="filter" size={40} className="empty-icon" />
          <h2>No items match these filters</h2>
          <button className="btn" onClick={() => setFilter(EMPTY_FILTER)}>
            Clear Filters
          </button>
        </div>
      );
    }
    return (
      <div className="empty">
        <Icon name={meta.icon} size={40} className="empty-icon" />
        <h2>{running && view.id === "library" ? "Indexing this folder…" : meta.empty}</h2>
        <p>{meta.hint}</p>
      </div>
    );
  })();

  const content = (() => {
    if (isGrid) {
      if (!shown) {
        return (
          <div className="empty">
            <span className="spinner" aria-label="Loading" />
          </div>
        );
      }
      if (shown.length === 0) return emptyGrid;
      if (showMoments) {
        return (
          <Moments
            assets={shown}
            by={segment === "years" ? "year" : "month"}
            scrollToYear={yearFocus}
            onPickYear={(y) => {
              setYearFocus(y);
              setSegment("months");
            }}
            onPickMonth={(year, month) => {
              pendingMonth.current = { year, month };
              setYearFocus(null);
              setSegment("all");
            }}
          />
        );
      }
      const hitById =
        searching && search ? new Map(search.hits.map((h) => [h.id, h])) : null;
      return (
        <PhotoGrid
          ref={gridRef}
          assets={shown}
          tileSize={ZOOM_STEPS[zoom]}
          sectioning={searching || view.id === "recent" ? "none" : "month"}
          caption={
            hitById
              ? (a) => {
                  const h = hitById.get(a.id);
                  return h?.snippet ? <Snippet text={h.snippet} /> : <span className="tile-caption-name">{a.name}</span>;
                }
              : undefined
          }
          onSelectionChange={(ids) => setGridSel(ids.size)}
          onOpen={(a, from) => openViewer(a, from)}
          onDelete={handleDelete}
          onToggleFavorite={handleFavorite}
          onReveal={handleReveal}
          onCopyPath={handleCopyPath}
          onRename={handleRenameRequest}
        />
      );
    }
    switch (view.id) {
      case "map":
        return (
          <div className="map-wrap">
            <PlacesMap places={places} onFocusPlace={(p) => goTo({ id: "place", country: p.country, city: p.city })} />
          </div>
        );
      case "people":
        return (
          <PeoplePets
            people={people}
            pets={pets}
            onPerson={(p) => goTo({ id: "person", clusterId: p.clusterId, name: p.name })}
            onPet={(g) => goTo({ id: "pets", key: g.key, label: g.label })}
            onMerge={handleMergePeople}
            onRename={handleRenamePerson}
          />
        );
      case "occasions":
        return (
          <OccasionsView
            occasions={occasions}
            onAdd={handleAddOccasion}
            onDelete={handleDeleteOccasion}
            onPlay={handlePlayOccasion}
          />
        );
      case "trips":
        return (
          <TripsView
            data={trips}
            onOpen={(t) => goTo({ id: "trip", tripId: t.id, name: t.name })}
            onChangeHome={() => setHomePicker(true)}
          />
        );
      case "trip":
        return (
          <TripView
            key={view.tripId}
            tripId={view.tripId}
            home={trips?.home ?? null}
            dataVersion={dataVersion}
            onOpenAsset={(a, from, list) => openViewer(a, from, list)}
            onMissing={() => goTo({ id: "trips" })}
          />
        );
      case "travel":
        return (
          <TravelView
            dataVersion={dataVersion}
            onOpenAsset={(a, from, list) => openViewer(a, from, list)}
            onOpenTrip={(id, name) => goTo({ id: "trip", tripId: id, name })}
            onPlayYear={playYear}
          />
        );
      case "duplicates":
        return <DuplicatesView groups={dups} onKeep={handleKeep} onOpen={(a, from, list) => openViewer(a, from, list)} />;
      case "deleted":
        return (
          <DeletedView items={deleted} selected={deletedSel} onSelect={setDeletedSel} onRecover={handleRecover} />
        );
      default:
        return null;
    }
  })();

  const hitForViewer =
    searching && viewerAsset ? search?.hits.find((h) => h.id === viewerAsset.id) : undefined;

  return (
    <div className={`app${fullscreen ? " fullscreen" : ""}${root ? " has-root" : ""}${sidebarHidden ? " sb-hidden" : ""}`}>
      {root ? (
        <div className="shell">
          {!sidebarHidden && (
            <Sidebar
              view={view}
              onView={goTo}
              summary={summary}
              root={root}
              run={{ running, step: running ? step : null, leftMs: runLeftMs, pct: runPct, lastAnalysis }}
              canRescan={!indexing}
              onCancelRun={handleCancelIndexing}
              onOnThisDay={handleOnThisDay}
              onPickFolder={handlePickFolder}
              onRescan={handleRescan}
              onReveal={() => openInFinder(root).catch((e) => showToast(String(e), { kind: "error" }))}
              onHome={handleHome}
              onSettings={() => setSettingsOpen(true)}
            />
          )}
          <main className="content">
            {(organizeOpened || view.id === "organize") && (
              // Stays mounted once opened, so a run carries on while other views are shown.
              <div className="og-host" data-shown={(view.id === "organize" && !viewerAsset) || undefined} style={{ display: view.id === "organize" && !viewerAsset ? "contents" : "none" }}>
                <OrganizeView
                  root={root}
                  sidebarHidden={sidebarHidden}
                  onToggleSidebar={() => setSidebarHidden((h) => !h)}
                  onOpenFolder={(p) => {
                    goTo({ id: "library" });
                    if (p !== root) openFolderPath(p);
                    else handleRescan();
                  }}
                  onLibraryChanged={(dest) => {
                    if (root && (dest === root || dest.startsWith(root + "/"))) handleRescan();
                  }}
                />
              </div>
            )}
            {view.id === "organize" && !viewerAsset ? null : viewerAsset ? (
              <Viewer
                key={`${viewer!.list ? "l" : "g"}`}
                asset={viewerAsset}
                position={{ index: viewerIndex, total: viewerList.length }}
                prevAsset={viewerList.length > 1 ? viewerList[(viewerIndex - 1 + viewerList.length) % viewerList.length] : null}
                nextAsset={viewerList.length > 1 ? viewerList[(viewerIndex + 1) % viewerList.length] : null}
                from={viewer!.from}
                startRenaming={viewer!.renaming}
                note={hitForViewer?.snippet ? <Snippet text={hitForViewer.snippet} /> : undefined}
                onNavigate={stepViewer}
                onClose={closeViewer}
                onRename={handleRename}
                onDelete={(a) => handleDelete([a])}
                onToggleFavorite={(a) => handleFavorite([a], !a.favorite)}
                onReveal={handleReveal}
                onCopyPath={handleCopyPath}
              />
            ) : (
              <>
                <Toolbar
                  title={title}
                  subtitle={subtitle}
                  sidebarHidden={sidebarHidden}
                  onToggleSidebar={() => setSidebarHidden((h) => !h)}
                  segment={!searching && view.id === "library" ? segment : null}
                  onSegment={(s) => {
                    setYearFocus(null);
                    setSegment(s);
                  }}
                  zoom={isGrid && !showMoments ? zoom : null}
                  onZoom={setZoom}
                  filter={filtersApply ? filter : null}
                  onFilter={setFilter}
                  onSlideshow={() => setSlideshowSetup(true)}
                  photosHidden={photosHidden}
                  onTogglePhotosHidden={togglePhotosHidden}
                  search={query}
                  onSearch={setQuery}
                  actions={toolbarActions}
                  onBack={backFrom}
                />
                {searching && search && (
                  <QueryReading understood={search.understood} phrase={search.phrase} />
                )}
                {filtersApply && hasFacets && <FilterChips filter={filter} onChange={setFilter} />}
                <div className="content-body">{content}</div>
              </>
            )}
          </main>
        </div>
      ) : (
        <div className="welcome-shell">
          <div className="welcome-bar" data-tauri-drag-region>
            <button className="tb-btn" onClick={() => setSettingsOpen(true)} title="Settings (⌘,)" aria-label="Settings">
              <Icon name="gear" size={17} />
            </button>
          </div>
          <EmptyState
            onPickFolder={handlePickFolder}
            onOpen={openFolderPath}
            refreshToken={dataVersion}
            indexing={folderIndexing}
            onCancelIndexing={handleCancelIndexing}
          />
        </div>
      )}

      {dragging && !root && (
        <div className="drop-overlay">
          <div className="drop-card">
            <Icon name="folder" size={36} />
            <div className="drop-title">Drop a folder to open it</div>
          </div>
        </div>
      )}

      {homePicker && (
        <HomePicker
          home={trips?.home ?? null}
          places={pickerPlaces}
          onPick={(lat, lon) => chooseHome(lat, lon)}
          onReset={() => chooseHome(null, null)}
          onClose={() => setHomePicker(false)}
        />
      )}
      {settingsOpen && (
        <SettingsModal
          onClose={() => setSettingsOpen(false)}
          root={root}
          onFolderReset={() => {
            setViewer(null);
            setPeople(null);
            setPlaces(null);
            bump();
            if (root) {
              setProgress(pendingIndex(root));
              setIndexRoot(root);
            }
            beginClock();
          }}
          onFeatureReset={(feature) => {
            bump();
            if (feature === "faces") setPeople((ps) => (ps ? ps.map((p) => ({ ...p, name: null })) : ps));
            else if (feature === "occasions") setOccasions([]);
          }}
          onAppReset={handleHome}
        />
      )}

      {slideshowSetup && (
        <SlideshowSetup onClose={() => setSlideshowSetup(false)} onStart={handleStartSlideshow} />
      )}

      {slideshow && (
        <SlideshowPlayer items={slideshow.items} config={slideshow.config} onClose={() => setSlideshow(null)} />
      )}

      <Toaster />
    </div>
  );
}
