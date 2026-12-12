import { useEffect, useRef, type ReactNode } from "react";
import type { AssetFilter } from "../types";
import { CalendarPicker } from "./CalendarPicker";
import { FiltersMenu } from "./FiltersMenu";
import { Icon } from "./Icons";

export type Segment = "years" | "months" | "all";

const SEGMENTS: { id: Segment; label: string }[] = [
  { id: "years", label: "Years" },
  { id: "months", label: "Months" },
  { id: "all", label: "All Photos" },
];

/** Tile sizes the zoom control steps through (CSS px). */
export const ZOOM_STEPS = [72, 96, 128, 168, 220, 300];

interface Props {
  title: string;
  subtitle?: string | null;
  sidebarHidden: boolean;
  onToggleSidebar: () => void;
  /** Years / Months / All Photos — only the Library shows it. */
  segment?: Segment | null;
  onSegment?: (s: Segment) => void;
  /** Index into ZOOM_STEPS, or null when the view has no grid. */
  zoom: number | null;
  onZoom: (i: number) => void;
  /** Filters + date range, when the view respects them. */
  filter: AssetFilter | null;
  onFilter: (f: AssetFilter) => void;
  onSlideshow: () => void;
  /** Whether every photo is blurred, for screen sharing and recordings. */
  photosHidden: boolean;
  onTogglePhotosHidden: () => void;
  search: string;
  onSearch: (q: string) => void;
  /** Buttons particular to a view (Duplicates, Recently Deleted). */
  actions?: ReactNode;
  /** Back button for drill-ins (a person, a place). */
  onBack?: () => void;
}

export function Toolbar({
  title,
  subtitle,
  sidebarHidden,
  onToggleSidebar,
  segment,
  onSegment,
  zoom,
  onZoom,
  filter,
  onFilter,
  onSlideshow,
  photosHidden,
  onTogglePhotosHidden,
  search,
  onSearch,
  actions,
  onBack,
}: Props) {
  const searchRef = useRef<HTMLInputElement>(null);

  // ⌘F or "/" focuses search, from anywhere that isn't already a text field.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      const typing = t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable;
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
      } else if (e.key === "/" && !typing) {
        e.preventDefault();
        searchRef.current?.focus();
      } else if ((e.metaKey || e.ctrlKey) && zoom !== null && !typing) {
        // ⌘+ / ⌘− zoom the grid, like Photos.
        if (e.key === "=" || e.key === "+") {
          e.preventDefault();
          onZoom(Math.min(ZOOM_STEPS.length - 1, zoom + 1));
        } else if (e.key === "-") {
          e.preventDefault();
          onZoom(Math.max(0, zoom - 1));
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [zoom, onZoom]);

  return (
    <header className="tb" data-tauri-drag-region>
      {sidebarHidden && <div className="tb-lights" data-tauri-drag-region />}
      <button
        className="tb-btn"
        onClick={onToggleSidebar}
        title={sidebarHidden ? "Show Sidebar (⌃⌘S)" : "Hide Sidebar (⌃⌘S)"}
        aria-label={sidebarHidden ? "Show sidebar" : "Hide sidebar"}
      >
        <Icon name="sidebar" size={18} />
      </button>
      {onBack && (
        <button className="tb-btn" onClick={onBack} title="Back" aria-label="Back">
          <Icon name="chevronLeft" size={18} />
        </button>
      )}

      <div className="tb-title" data-tauri-drag-region>
        <h1 data-tauri-drag-region>{title}</h1>
        {subtitle && (
          <span className="tb-sub" data-tauri-drag-region>
            {subtitle}
          </span>
        )}
      </div>

      <div className="tb-spacer" data-tauri-drag-region />

      {segment && onSegment && (
        <div className="seg" role="tablist" aria-label="Library view">
          {SEGMENTS.map((s) => (
            <button
              key={s.id}
              role="tab"
              aria-selected={segment === s.id}
              className={`seg-item${segment === s.id ? " on" : ""}`}
              onClick={() => onSegment(s.id)}
            >
              {s.label}
            </button>
          ))}
        </div>
      )}

      <div className="tb-spacer" data-tauri-drag-region />

      {actions}

      {/* In Years / Months the slider has nothing to size, but it keeps its
          place, so the segmented control above doesn't shift under the pointer. */}
      {(zoom !== null || segment) && (
        <div
          className={`tb-zoom${zoom === null ? " idle" : ""}`}
          title="Zoom (⌘− / ⌘+)"
          aria-hidden={zoom === null || undefined}
        >
          <button
            className="tb-btn sm"
            aria-label="Smaller thumbnails"
            disabled={zoom === null || zoom === 0}
            onClick={() => zoom !== null && onZoom(zoom - 1)}
          >
            <Icon name="minus" size={14} />
          </button>
          <input
            type="range"
            min={0}
            max={ZOOM_STEPS.length - 1}
            step={1}
            value={zoom ?? 0}
            aria-label="Thumbnail size"
            onChange={(e) => onZoom(Number(e.target.value))}
          />
          <button
            className="tb-btn sm"
            aria-label="Larger thumbnails"
            disabled={zoom === null || zoom === ZOOM_STEPS.length - 1}
            onClick={() => zoom !== null && onZoom(zoom + 1)}
          >
            <Icon name="plus" size={14} />
          </button>
        </div>
      )}

      {filter && (
        <>
          <FiltersMenu filter={filter} onChange={onFilter} />
          <CalendarPicker
            range={{ start: filter.start, end: filter.end }}
            onChange={(r) => onFilter({ ...filter, start: r.start, end: r.end })}
          />
        </>
      )}

      <button
        className={`tb-btn${photosHidden ? " on" : ""}`}
        onClick={onTogglePhotosHidden}
        title={photosHidden ? "Show Photos (⇧⌘H)" : "Hide Photos for screen sharing (⇧⌘H)"}
        aria-label="Hide photos"
        aria-pressed={photosHidden}
      >
        <Icon name="eyeOff" size={15} />
      </button>

      <button className="tb-btn" onClick={onSlideshow} title="Slideshow" aria-label="Slideshow">
        <Icon name="play" size={15} />
      </button>

      <label className={`tb-search${search ? " has" : ""}`}>
        <Icon name="search" size={14} />
        <input
          ref={searchRef}
          type="search"
          placeholder="Search"
          value={search}
          spellCheck={false}
          autoCorrect="off"
          aria-label="Search in plain words: what's in a photo, a place, a person, a date, or text in the photo"
          title="Search in plain words — try “photos in Goa last summer” (⌘F)"
          onChange={(e) => onSearch(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              onSearch("");
              e.currentTarget.blur();
            } else if (e.key === "ArrowDown" || e.key === "Enter") {
              // Dive into the results.
              e.preventDefault();
              document.querySelector<HTMLElement>(".grid-scroll")?.focus();
            }
          }}
        />
        {search && (
          <button
            className="tb-search-clear"
            aria-label="Clear search"
            onClick={() => {
              onSearch("");
              searchRef.current?.focus();
            }}
          >
            <Icon name="close" size={10} />
          </button>
        )}
      </label>
    </header>
  );
}
