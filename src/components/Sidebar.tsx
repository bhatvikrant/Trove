import { useState, type ReactNode } from "react";
import { folderName } from "../paths";
import { formatLeft } from "../runEta";
import type { AnalysisRun, LibrarySummary, RunStep, View } from "../types";
import { ContextMenu } from "./ContextMenu";
import { Icon, type IconName } from "./Icons";

interface Props {
  view: View;
  onView: (v: View) => void;
  summary: LibrarySummary | null;
  root: string;
  /** Indexing / analysis in flight for this folder. */
  run: {
    running: boolean;
    /** The step in flight, or null between asking for a run and its first event. */
    step: RunStep | null;
    /** Time the step has left, once its pace is known. */
    leftMs: number | null;
    pct: number | null;
    lastAnalysis: AnalysisRun | null;
  };
  canRescan: boolean;
  onCancelRun: () => void;
  onOnThisDay: () => void;
  onPickFolder: () => void;
  onRescan: () => void;
  onReveal: () => void;
  onHome: () => void;
  onSettings: () => void;
}

/** Views that light up a sidebar row. Drill-ins keep their parent lit. */
function activeId(v: View): View["id"] {
  if (v.id === "person" || v.id === "pets") return "people";
  if (v.id === "place") return "map";
  if (v.id === "trip") return "trips";
  return v.id;
}

const STEP_TITLE: Record<RunStep["kind"], string> = {
  scan: "Scanning folder",
  index: "Reading files",
  vision: "Analysing photos",
};

/**
 * The run in flight: what it's doing and how far along on top, the bar, then
 * the count and the time left. Two short lines instead of one long one, so
 * nothing is cut off in a 220px sidebar.
 */
function RunProgress({ run, onCancel }: { run: Props["run"]; onCancel: () => void }) {
  const { step, leftMs, pct } = run;
  const title = step ? STEP_TITLE[step.kind] : "Starting";
  const count = !step
    ? null
    : step.total === null
      ? `${step.done.toLocaleString()} found`
      : `${step.done.toLocaleString()} of ${step.total.toLocaleString()}`;
  const left = !step || step.total === null ? null : leftMs === null ? "Estimating…" : `${formatLeft(leftMs)} left`;
  const pctText = pct === null ? null : `${pct < 1 && pct > 0 ? "<1" : Math.floor(pct)}%`;
  const spoken = [title, count, left && leftMs !== null ? `about ${formatLeft(leftMs)} left` : null].filter(Boolean).join(", ");
  return (
    <div className="sb-run">
      <div className="sb-run-row">
        <span className="sb-run-title">{title}</span>
        {pctText && <span className="sb-run-pct">{pctText}</span>}
        <button className="sb-icon-btn" onClick={onCancel} title="Stop (what's done so far is kept)" aria-label="Stop analysing">
          <Icon name="close" size={12} />
        </button>
      </div>
      <div
        className={`sb-run-track${pct === null ? " indeterminate" : ""}`}
        role="progressbar"
        aria-label={title}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={pct === null ? undefined : Math.floor(pct)}
        aria-valuetext={spoken}
      >
        <div className="sb-run-fill" style={pct === null ? undefined : { transform: `scaleX(${pct / 100})` }} />
      </div>
      {(count || left) && (
        <div className="sb-run-meta" title={spoken}>
          <span>{count}</span>
          {left && <span className={leftMs === null ? "sb-run-wait" : undefined}>{left}</span>}
        </div>
      )}
    </div>
  );
}

/** A finished duration, read as prose: `8s`, `4m 31s`, `1h 12m`. */
function duration(ms: number): string {
  const secs = Math.max(0, Math.round(ms / 1000));
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  if (mins < 60) return `${mins}m ${secs % 60}s`;
  return `${Math.floor(mins / 60)}h ${mins % 60}m`;
}

const COLLAPSED_KEY = "trove.sidebar.collapsed";

function loadCollapsed(): Record<string, boolean> {
  try {
    return JSON.parse(localStorage.getItem(COLLAPSED_KEY) ?? "{}");
  } catch {
    return {};
  }
}

function Section({
  id,
  title,
  collapsed,
  onToggle,
  children,
}: {
  id: string;
  title: string;
  collapsed: boolean;
  onToggle: (id: string) => void;
  children: ReactNode;
}) {
  return (
    <div className="sb-section">
      <button
        className="sb-heading"
        onClick={() => onToggle(id)}
        aria-expanded={!collapsed}
      >
        <span>{title}</span>
        <Icon
          name="chevronDown"
          size={12}
          className={`sb-heading-chev${collapsed ? " closed" : ""}`}
        />
      </button>
      {!collapsed && <div className="sb-group">{children}</div>}
    </div>
  );
}

export function Sidebar({
  view,
  onView,
  summary,
  root,
  run,
  canRescan,
  onCancelRun,
  onOnThisDay,
  onPickFolder,
  onRescan,
  onReveal,
  onHome,
  onSettings,
}: Props) {
  const [collapsed, setCollapsed] = useState(loadCollapsed);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const active = activeId(view);

  const toggle = (id: string) =>
    setCollapsed((c) => {
      const next = { ...c, [id]: !c[id] };
      localStorage.setItem(COLLAPSED_KEY, JSON.stringify(next));
      return next;
    });

  const item = (
    id: Exclude<View["id"], "person" | "pets" | "place" | "trip">,
    icon: IconName,
    label: string,
    badge?: number
  ) => (
    <button
      key={id}
      className={`sb-item${active === id ? " on" : ""}`}
      aria-current={active === id ? "page" : undefined}
      onClick={() => onView({ id } as View)}
    >
      <Icon name={icon} size={17} className="sb-ico" />
      <span className="sb-label">{label}</span>
      {badge ? <span className="sb-badge">{badge.toLocaleString()}</span> : null}
    </button>
  );

  // Arrow keys walk the rows, like a native source list.
  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const rows = Array.from(
      e.currentTarget.querySelectorAll<HTMLButtonElement>(".sb-item")
    );
    const i = rows.indexOf(document.activeElement as HTMLButtonElement);
    if (i < 0) return;
    e.preventDefault();
    const next = rows[i + (e.key === "ArrowDown" ? 1 : -1)];
    next?.focus();
    next?.click();
  };

  const s = summary;

  return (
    <aside className="sb" aria-label="Library">
      {/* Clears the traffic lights and doubles as a window drag handle. */}
      <div className="sb-top" data-tauri-drag-region />

      <nav className="sb-scroll" onKeyDown={onKeyDown}>
        <div className="sb-group">
          {item("library", "library", "Library")}
        </div>

        <Section id="pinned" title="Pinned" collapsed={!!collapsed.pinned} onToggle={toggle}>
          {item("favorites", "heart", "Favourites")}
          {item("recent", "recent", "Recently Saved")}
          {item("map", "map", "Map")}
          {item("videos", "video", "Videos")}
          {item("screenshots", "screenshot", "Screenshots")}
          {item("people", "people", "People & Pets")}
        </Section>

        <Section id="memories" title="Memories" collapsed={!!collapsed.memories} onToggle={toggle}>
          <button className="sb-item" onClick={onOnThisDay}>
            <Icon name="clock" size={17} className="sb-ico" />
            <span className="sb-label">On This Day</span>
            <Icon name="play" size={10} className="sb-trail" />
          </button>
          {item("trips", "suitcase", "Trips")}
          {item("travel", "globe", "Travel")}
          {item("occasions", "calendar", "Occasions")}
        </Section>

        <Section id="types" title="Media Types" collapsed={!!collapsed.types} onToggle={toggle}>
          {item("photos", "photo", "Photos")}
          {(!s || s.audio > 0) && item("audio", "audio", "Audio")}
          {(!s || s.pdfs > 0) && item("pdfs", "pdf", "PDFs")}
        </Section>

        <Section id="utilities" title="Utilities" collapsed={!!collapsed.utilities} onToggle={toggle}>
          {item("organize", "sort", "Organize")}
          {item("duplicates", "duplicates", "Duplicates")}
          {item("deleted", "trash", "Recently Deleted", s?.deleted)}
        </Section>
      </nav>

      <footer className="sb-foot">
        {run.running && <RunProgress run={run} onCancel={onCancelRun} />}
        <div className="sb-foot-row">
          <button
            className="sb-folder"
            title={
              run.lastAnalysis
                ? `${root}\nLast analysed in ${duration(run.lastAnalysis.durationMs)}`
                : root
            }
            aria-haspopup="menu"
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              setMenu({ x: r.left, y: r.top - 8 });
            }}
          >
            <Icon name="folder" size={15} />
            <span className="sb-folder-name">{folderName(root)}</span>
            {s && <span className="sb-folder-count">{s.total.toLocaleString()}</span>}
          </button>
          <button
            className="sb-icon-btn"
            onClick={onSettings}
            title="Settings (⌘,)"
            aria-label="Settings"
          >
            <Icon name="gear" size={16} />
          </button>
        </div>
      </footer>

      {menu && (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          anchor="above"
          onClose={() => setMenu(null)}
          items={[
            { label: "Open Another Folder…", onClick: onPickFolder },
            { label: "Rescan for Changes", onClick: onRescan, disabled: !canRescan },
            { label: "Show in Finder", onClick: onReveal },
            { label: "Close Folder", onClick: onHome },
          ]}
        />
      )}
    </aside>
  );
}
