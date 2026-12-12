// Organize: sort folders and drives into one dated library, never losing a
// file. A short guided setup, then a workbench: settings on the left, what
// will happen on the right, and a live Before & After while it runs.
// Decisions and the reasons for them: docs/organize.md.
import { useEffect, useState, type FormEvent } from "react";
import { pickFolders } from "../../api";
import type { OrgDetected, OrgOptions, OrgSource } from "../../types";
import { Icon } from "../Icons";
import { Segmented } from "../Segmented";
import { FilesTab, FoldersTab, LibraryFileTab, type FileTab } from "./Tabs";
import { Ledger } from "./Ledger";
import { Overview, decisionCount } from "./Overview";
import { KIND_ICON, KIND_LABEL, KINDS, MONTH_STYLES, baseName, bytes, clock, count, dur, durShort, fmt, monthFolder, sameLayout, tidyPath } from "./model";
import { useOrganize, type Organize } from "./useOrganize";

type Tab = "overview" | "folders" | "files" | "library" | "ledger";
type SetOpt = <K extends keyof OrgOptions>(k: K, v: OrgOptions[K]) => void;

export function OrganizeView({
  root,
  sidebarHidden,
  onToggleSidebar,
  onOpenFolder,
  onLibraryChanged,
}: {
  /** The folder open in Trove, offered as a destination. */
  root: string | null;
  sidebarHidden: boolean;
  onToggleSidebar: () => void;
  onOpenFolder: (path: string) => void;
  /** A run changed what's in `dest`: Trove re-reads it if it's open. */
  onLibraryChanged: (dest: string) => void;
}) {
  const g = useOrganize();
  const [stage, setStage] = useState<"setup" | "work">("setup");
  const [step, setStep] = useState(0);
  const [tab, setTab] = useState<Tab>("overview");
  const [fileTab, setFileTab] = useState<FileTab>("undated");
  const [keepMine, setKeepMine] = useState(false);
  const set: SetOpt = (k, v) => g.setOptions((o) => ({ ...o, [k]: v }));

  useEffect(() => {
    if (g.runState === "done" && g.dest) onLibraryChanged(g.dest);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [g.runState]);

  // After Undo the ledger would describe files that are gone, so it goes too.
  const showLedger = g.runState !== "idle" && g.runState !== "undone";
  useEffect(() => {
    if (!showLedger && tab === "ledger") setTab("overview");
  }, [showLedger, tab]);

  const destLayout = g.detected?.kind === "trove" ? g.detected.manifest.layout : g.detected?.kind === "inferred" ? g.detected.layout : null;
  const mismatch = !!destLayout && !sameLayout(destLayout, g.options.layout);
  const matchLayout = () => {
    if (destLayout) set("layout", destLayout);
    setKeepMine(false);
  };

  const addSources = async () => {
    const picked = await pickFolders("Choose folders or drives to organize", true);
    const fresh = picked.filter((p) => !g.sources.includes(p));
    if (fresh.length) g.setSources([...g.sources, ...fresh]);
  };
  const removeSource = (p: string) => g.setSources(g.sources.filter((s) => s !== p));
  const chooseDest = async () => {
    const [d] = await pickFolders("Choose where the organized folders go", false);
    if (d) {
      g.setDest(d);
      setKeepMine(false);
    }
  };

  if (stage === "setup")
    return (
      <Setup
        g={g}
        step={step}
        setStep={setStep}
        root={root}
        sidebarHidden={sidebarHidden}
        onToggleSidebar={onToggleSidebar}
        set={set}
        addSources={addSources}
        removeSource={removeSource}
        chooseDest={chooseDest}
        onDone={() => {
          setTab("overview");
          setStage("work");
        }}
      />
    );

  const running = g.runState === "running" || g.runState === "undoing";
  const s = g.summary;
  const total = s?.write.files ?? 0;
  const decisions = s ? decisionCount(s, g.options, mismatch && !keepMine) : 0;

  return (
    <>
      <div className="tb" data-tauri-drag-region>
        <SidebarToggle hidden={sidebarHidden} onToggle={onToggleSidebar} />
        <div className="tb-title og-cb-title">
          <h1>Organize</h1>
          <span className="tb-sub">
            {g.sources.length === 1 ? baseName(g.sources[0]) : `${g.sources.length} folders`} → {g.dest ? baseName(g.dest) : "…"}
          </span>
        </div>
        <div className="tb-spacer" />
        <button
          type="button"
          className="btn"
          disabled={running}
          onClick={() => {
            if (g.runState !== "idle") g.finish();
            setStep(0);
            setStage("setup");
          }}
        >
          Set Up Again…
        </button>
      </div>
      <div className="content-body og-wb">
        <SidePanel
          g={g}
          set={set}
          running={running || g.runState === "done"}
          mismatch={mismatch}
          matchLayout={matchLayout}
          addSources={addSources}
          removeSource={removeSource}
          chooseDest={chooseDest}
        />
        <section className="og-wb-main" aria-label="Result">
          <div className="og-wb-head">
            <dl className="og-stats">
              <div>
                <dt>Files to add</dt>
                <dd className="num">{s ? fmt(total) : "–"}</dd>
              </div>
              <div>
                <dt>Size</dt>
                <dd className="num">{s?.write.files ? bytes(s.write.bytes) : "–"}</dd>
              </div>
              {g.detected && g.detected.kind !== "empty" ? (
                <div>
                  <dt>Already there</dt>
                  <dd className="num">{s ? fmt(count(s.after, "alreadyThere")) : "–"}</dd>
                </div>
              ) : null}
              <div>
                <dt>New folders</dt>
                <dd className="num">{s ? fmt(s.newFolders) : "–"}</dd>
              </div>
              <div>
                <dt>Time</dt>
                <dd className="num">{s ? durShort(g.secs) : "–"}</dd>
              </div>
            </dl>
            <Segmented
              label="Show"
              value={tab}
              onChange={setTab}
              options={[
                {
                  value: "overview",
                  label: (
                    <>
                      Overview
                      {decisions ? (
                        <span className="og-cb-dot num" aria-label={`${decisions} to decide`}>
                          {decisions}
                        </span>
                      ) : null}
                    </>
                  ),
                },
                { value: "folders", label: "Folders" },
                { value: "files", label: "Files" },
                { value: "library", label: "Library File" },
                ...(showLedger ? [{ value: "ledger" as Tab, label: "Before & After" }] : []),
              ]}
            />
          </div>

          {g.error && (
            <div className="og-error" role="alert">
              <Icon name="info" size={14} />
              <span>{g.error}</span>
              <button type="button" className="link-btn" onClick={() => g.setError(null)}>
                Dismiss
              </button>
            </div>
          )}

          <div className="og-wb-list og-scroll og-cb-body">
            {!s ? (
              <div className="empty">
                <span className="spinner" />
                <p className="num">{waitingLine(g)}</p>
              </div>
            ) : tab === "overview" ? (
              <Overview g={g} set={set} mismatch={mismatch && !keepMine} onKeepMine={() => setKeepMine(true)} matchLayout={matchLayout} />
            ) : tab === "folders" ? (
              <FoldersTab g={g} />
            ) : tab === "files" ? (
              <FilesTab g={g} tab={fileTab} setTab={setFileTab} />
            ) : tab === "ledger" && showLedger ? (
              <Ledger
                g={g}
                onFix={(patch) => {
                  g.finish();
                  g.setOptions((o) => ({ ...o, ...patch }));
                  setTab("overview");
                }}
                onShowLeft={() => {
                  setFileTab("left");
                  setTab("files");
                }}
              />
            ) : (
              <LibraryFileTab g={g} />
            )}
          </div>

          <BottomBar
            g={g}
            onStart={() => {
              setTab("ledger");
              g.start();
            }}
            onOpenFolder={onOpenFolder}
          />
        </section>
      </div>
    </>
  );
}

function SidebarToggle({ hidden, onToggle }: { hidden: boolean; onToggle: () => void }) {
  return (
    <>
      {hidden && <div className="tb-lights" data-tauri-drag-region />}
      <button className="tb-btn" onClick={onToggle} title={hidden ? "Show Sidebar (⌃⌘S)" : "Hide Sidebar (⌃⌘S)"} aria-label={hidden ? "Show sidebar" : "Hide sidebar"}>
        <Icon name="sidebar" size={18} />
      </button>
    </>
  );
}

function waitingLine(g: Organize): string {
  if (g.scanning) return scanLine(g);
  if (g.readingDest) return `Reading what's in ${g.dest ? baseName(g.dest) : "the destination"}…`;
  return "Working out where everything goes…";
}

function scanLine(g: Organize): string {
  const p = g.scanProgress;
  if (!p) return "Looking through your folders…";
  if (p.phase === "listing") return `Listing files… ${fmt(p.done)} found`;
  if (p.phase === "dates") return `Reading dates… ${fmt(p.done)} of ${fmt(p.total)}`;
  return "Reading what's in the destination…";
}

// ================================================================ setup

const STEPS = ["Folders", "Destination", "Layout"];

function Setup({
  g,
  step,
  setStep,
  root,
  sidebarHidden,
  onToggleSidebar,
  set,
  addSources,
  removeSource,
  chooseDest,
  onDone,
}: {
  g: Organize;
  step: number;
  setStep: (n: number) => void;
  root: string | null;
  sidebarHidden: boolean;
  onToggleSidebar: () => void;
  set: SetOpt;
  addSources: () => void;
  removeSource: (p: string) => void;
  chooseDest: () => void;
  onDone: () => void;
}) {
  const [unlocked, setUnlocked] = useState(false);
  const newer = g.detected?.kind === "newer";
  const destInsideSource = g.dest ? g.sources.find((s) => g.dest!.startsWith(s + "/")) : undefined;
  const canNext = step === 0 ? g.sources.length > 0 : step === 1 ? !!g.dest && !newer && g.spaceOk : true;
  const rootOffer = root && root !== g.dest && !g.sources.includes(root) ? root : null;

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!canNext) return;
    if (step < 2) setStep(step + 1);
    else onDone();
  };

  return (
    <>
      <div className="tb" data-tauri-drag-region>
        <SidebarToggle hidden={sidebarHidden} onToggle={onToggleSidebar} />
        <div className="tb-title">
          <h1>Organize</h1>
          <span className="tb-sub">Sort files into dated folders</span>
        </div>
        <div className="tb-spacer" />
      </div>
      <div className="content-body og-scroll">
        <div className="og-guided">
          <ol className="og-steps" aria-label="Steps">
            {STEPS.map((s, i) => (
              <li key={s} className={i === step ? "on" : i < step ? "done" : ""} aria-current={i === step ? "step" : undefined}>
                <button type="button" disabled={i > step} onClick={() => setStep(i)}>
                  <span className="og-step-dot">{i < step ? <Icon name="check" size={11} /> : i + 1}</span>
                  {s}
                </button>
              </li>
            ))}
          </ol>

          <form className="og-card" onSubmit={submit}>
            {step === 0 && (
              <section>
                <h2 className="og-h2">Which folders should Trove organize?</h2>
                <p className="og-lede">
                  Add whole drives or messy folders. Trove looks inside every subfolder and reads only the first few kilobytes of each file to find its date. Nothing moves until
                  you say so.
                </p>
                {g.sources.length === 0 ? (
                  <button type="button" className="og-drop" onClick={addSources}>
                    <Icon name="drive" size={28} />
                    <span className="og-drop-title">Choose a drive or folder</span>
                    <span className="og-drop-sub">You can add more than one</span>
                  </button>
                ) : (
                  <div className="og-sources">
                    {g.sources.map((p) => (
                      <SourceRow key={p} path={p} g={g} onRemove={() => removeSource(p)} />
                    ))}
                    <button type="button" className="btn og-add" onClick={addSources}>
                      <Icon name="plus" size={13} /> Add Another Folder…
                    </button>
                  </div>
                )}
                {g.sources.length > 0 && (
                  <div className="og-scanline num" role="status">
                    <span>{g.scanning ? scanLine(g) : g.info ? `Found ${fmt(g.info.files)} files, ${bytes(g.info.bytes)}` : ""}</span>
                    <span>{g.scanning ? "You can keep going while it reads" : ""}</span>
                  </div>
                )}
              </section>
            )}

            {step === 1 && (
              <section>
                <h2 className="og-h2">Where should the organized folders go?</h2>
                <p className="og-lede">
                  Pick an empty folder, or one you organized before. Trove adds to it: new years, months and days get their own folders, and anything already there is skipped.
                </p>
                <div className="og-field og-destpick">
                  {g.dest ? (
                    <div className="og-source">
                      <span className="og-source-ico">
                        <Icon name={g.destDisk?.isVolume ? "drive" : "folder"} size={18} />
                      </span>
                      <span className="og-source-body">
                        <span className="og-source-name">{baseName(g.dest)}</span>
                        <span className="og-source-path" title={g.dest}>
                          {tidyPath(g.dest)}
                        </span>
                      </span>
                      <span className="og-source-stat num">{g.free != null ? `${bytes(g.free)} free` : ""}</span>
                      <button type="button" className="btn" onClick={chooseDest}>
                        Change…
                      </button>
                    </div>
                  ) : (
                    <div className="og-destbtns">
                      <button type="button" className="btn primary" onClick={chooseDest}>
                        Choose Folder…
                      </button>
                      {rootOffer && (
                        <button type="button" className="btn" onClick={() => g.setDest(rootOffer)}>
                          Use “{baseName(rootOffer)}”
                        </button>
                      )}
                    </div>
                  )}
                </div>
                {g.dest && <DestDetect detected={g.detected} dest={g.dest} />}
                {destInsideSource && (
                  <p className="og-note">
                    <Icon name="info" size={14} /> This folder is inside {baseName(destInsideSource)}. Trove leaves it out of the scan, so it never re-sorts its own output.
                  </p>
                )}
                {g.dest && !newer && (
                  <>
                    <div className="og-field">
                      <span className="og-label" id="og-mode">
                        Your original files
                      </span>
                      <ModeCards g={g} set={set} />
                    </div>
                    <SpaceLine g={g} />
                  </>
                )}
              </section>
            )}

            {step === 2 && (
              <section>
                <h2 className="og-h2">How should the folders be named?</h2>
                {g.detected && (g.detected.kind === "trove" || g.detected.kind === "inferred") && !unlocked ? (
                  <>
                    <p className="og-lede">
                      {g.detected.kind === "trove"
                        ? `${baseName(g.dest!)} was organized by Trove, so new files follow the same layout.`
                        : `Trove matched the layout of your folders in ${baseName(g.dest!)}.`}
                    </p>
                    <PathPreview g={g} />
                    <button type="button" className="link-btn og-unlock" onClick={() => setUnlocked(true)}>
                      Use a Different Layout…
                    </button>
                  </>
                ) : (
                  <>
                    <div className="og-example">
                      <span className="og-label">Example</span>
                      <PathPreview g={g} />
                    </div>
                    {g.detected && (g.detected.kind === "trove" || g.detected.kind === "inferred") && (
                      <p className="og-note warn">
                        <Icon name="info" size={14} /> {baseName(g.dest!)} already uses a layout. Changing it puts new files in new folders next to the old ones. Trove doesn't
                        rename existing folders.
                      </p>
                    )}
                    <LayoutControls o={g.options} set={set} />
                  </>
                )}
              </section>
            )}

            <footer className="og-card-foot">
              {step > 0 ? (
                <button type="button" className="btn" onClick={() => setStep(step - 1)}>
                  Back
                </button>
              ) : (
                <span />
              )}
              <span className="og-foot-est num" aria-live="polite">
                {setupEstimate(g)}
              </span>
              <button type="submit" className="btn primary" disabled={!canNext}>
                {step < 2 ? "Continue" : "Review Plan"}
              </button>
            </footer>
          </form>
        </div>
      </div>
    </>
  );
}

function setupEstimate(g: Organize): string {
  if (g.scanning) return scanLine(g);
  if (g.readingDest) return `Reading ${g.dest ? baseName(g.dest) : "the destination"}…`;
  if (g.planning && !g.summary) return "Working it out…";
  if (g.summary) return g.summary.write.files ? `${fmt(g.summary.write.files)} files to add · ${dur(g.secs)}` : "Nothing new to add";
  return "";
}

function SourceRow({ path, g, onRemove }: { path: string; g: Organize; onRemove?: () => void }) {
  const s: OrgSource | undefined = g.info?.sources.find((x) => x.path === path);
  return (
    <div className="og-source">
      <span className="og-source-ico">
        <Icon name={path.startsWith("/Volumes/") ? "drive" : "folder"} size={18} />
      </span>
      <span className="og-source-body">
        <span className="og-source-name" title={baseName(path)}>
          {baseName(path)}
        </span>
        <span className="og-source-path" title={path}>
          {tidyPath(path)}
        </span>
      </span>
      <span className="og-source-stat num">
        {s ? (
          <>
            {fmt(s.files)} files · {bytes(s.bytes)}
          </>
        ) : g.scanning ? (
          <>
            <span className="spinner sm" aria-hidden="true" />
            Reading…
          </>
        ) : null}
      </span>
      {onRemove && (
        <button type="button" className="og-icon-btn" aria-label={`Remove ${baseName(path)}`} onClick={onRemove}>
          <Icon name="close" size={12} />
        </button>
      )}
    </div>
  );
}

function DestDetect({ detected, dest }: { detected: OrgDetected | null; dest: string }) {
  const name = baseName(dest);
  if (!detected)
    return (
      <div className="og-detect" role="status">
        <span className="spinner sm" aria-hidden="true" /> Reading {name}…
      </div>
    );
  switch (detected.kind) {
    case "empty":
      return (
        <div className="og-detect ok">
          <Icon name="check" size={14} />
          <span>Empty. Trove creates the year folders here and adds a small library file so it can add to this folder later.</span>
        </div>
      );
    case "trove": {
      const m = detected.manifest;
      const last = m.runs[m.runs.length - 1];
      return (
        <div className="og-detect ok">
          <Icon name="check" size={14} />
          <span>
            Trove organized this folder
            {last ? ` on ${new Date(last.date).toLocaleDateString("en-GB", { day: "numeric", month: "short", year: "numeric" })}` : ""} (Trove {m.appVersion}), and its library file
            says how. New files follow the same layout, and files already there are skipped.
          </span>
        </div>
      );
    }
    case "inferred": {
      const l = detected.layout;
      const ys = detected.years;
      return (
        <div className="og-detect ok">
          <Icon name="check" size={14} />
          <span>
            No library file, so Trove read the folder names:{" "}
            <strong>
              {ys[0] ?? 2016} / {monthFolder(3, l.monthStyle)}
            </strong>
            {l.dayFolders ? " with day folders" : ", no day folders"}
            {l.typeFolders ? " and type folders" : ""}
            {l.cameraFolders ? ", with camera folders" : ""}
            {ys.length ? `, ${ys[0]}–${ys[ys.length - 1]}` : ""}. New files follow that layout. Anything else in it stays where it is.
          </span>
        </div>
      );
    }
    case "newer":
      return (
        <div className="og-detect bad" role="alert">
          <Icon name="info" size={14} />
          <span>A newer Trove ({detected.appVersion}) organized this folder. Update Trove to add to it, so nothing is written in a way that version doesn't expect.</span>
        </div>
      );
    case "other":
      return (
        <div className="og-detect ok">
          <Icon name="check" size={14} />
          <span>{fmt(detected.items)} files and folders here, but no year folders. The new year folders go next to them, and nothing already here is moved.</span>
        </div>
      );
  }
}

function ModeCards({ g, set }: { g: Organize; set: SetOpt }) {
  const opts: {
    value: OrgOptions["mode"];
    title: string;
    badge?: string;
    sub: string;
  }[] = [
    {
      value: "copy",
      title: "Copy them",
      badge: "Safest",
      sub: `Originals stay exactly where they are.${g.summary?.write.bytes ? ` Needs ${bytes(g.summary.write.bytes)}.` : ""}`,
    },
    {
      value: "move",
      title: "Move them",
      sub: g.sameDisk ? "Same disk, so moving is a rename: fast, and no extra space." : "Each file is copied, checked byte for byte, then removed from the old place.",
    },
  ];
  return (
    <div className="set-options" role="radiogroup" aria-labelledby="og-mode">
      {opts.map((o) => (
        <label key={o.value} className={`set-opt${g.options.mode === o.value ? " on" : ""}`}>
          <input type="radio" name="og-mode" checked={g.options.mode === o.value} onChange={() => set("mode", o.value)} />
          <span className="set-opt-body">
            <span className="set-opt-title">
              {o.title}
              {o.badge && <span className="og-badge">{o.badge}</span>}
            </span>
            <span className="set-opt-sub">{o.sub}</span>
          </span>
        </label>
      ))}
    </div>
  );
}

function SpaceLine({ g }: { g: Organize }) {
  if (!g.summary || g.free == null) return null;
  if (!g.need)
    return (
      <p className="og-space ok">
        <Icon name="check" size={13} /> No extra space needed.
      </p>
    );
  return (
    <div className={`og-space${g.spaceOk ? " ok" : " bad"}`} role={g.spaceOk ? undefined : "alert"}>
      <div className="og-space-bar" aria-hidden="true">
        <div
          className="og-space-fill"
          style={{
            transform: `scaleX(${Math.min(1, g.need / Math.max(1, g.free))})`,
          }}
        />
      </div>
      <span className="num">
        {g.spaceOk
          ? `Needs ${bytes(g.need)} of ${bytes(g.free)} free.`
          : `Not enough space: needs ${bytes(g.need)}, only ${bytes(g.free)} free. Move instead of copy, pick another destination, or leave some file types out.`}
      </span>
    </div>
  );
}

function LayoutControls({ o, set }: { o: OrgOptions; set: SetOpt }) {
  const layout = (patch: Partial<OrgOptions["layout"]>) => set("layout", { ...o.layout, ...patch });
  return (
    <>
      <div className="og-field">
        <span className="og-label" id="og-ms">
          Month folders
        </span>
        <div className="og-chips" role="radiogroup" aria-labelledby="og-ms">
          {MONTH_STYLES.map((m) => (
            <label key={m.value} className={`og-chip${o.layout.monthStyle === m.value ? " on" : ""}`}>
              <input type="radio" name="og-ms" checked={o.layout.monthStyle === m.value} onChange={() => layout({ monthStyle: m.value })} />
              {m.label}
            </label>
          ))}
        </div>
      </div>
      <div className="og-field og-grid2">
        <label className={`set-toggle${o.layout.dayFolders ? " on" : ""}`}>
          <input type="checkbox" checked={o.layout.dayFolders} onChange={(e) => layout({ dayFolders: e.target.checked })} />
          <span className="set-opt-body">
            <span className="set-opt-title">A folder for each day</span>
            <span className="set-opt-sub">2016 › {monthFolder(10, o.layout.monthStyle)} › 16</span>
          </span>
        </label>
        <label className={`set-toggle${o.layout.typeFolders ? " on" : ""}`}>
          <input type="checkbox" checked={o.layout.typeFolders} onChange={(e) => layout({ typeFolders: e.target.checked })} />
          <span className="set-opt-body">
            <span className="set-opt-title">Split by type</span>
            <span className="set-opt-sub">Images, Videos, PDFs… only when a day has them</span>
          </span>
        </label>
        <label className={`set-toggle og-span2${o.layout.cameraFolders ? " on" : ""}`}>
          <input type="checkbox" checked={o.layout.cameraFolders} onChange={(e) => layout({ cameraFolders: e.target.checked })} />
          <span className="set-opt-body">
            <span className="set-opt-title">Action cameras get their own folder</span>
            <span className="set-opt-sub">GoPro, Insta360 and DJI footage goes in a folder named after the camera, like GoPro HERO13 Black</span>
          </span>
        </label>
      </div>
    </>
  );
}

/** An example path: the busiest planned folder, or a made-up day before there's a plan. */
function PathPreview({ g }: { g: Organize }) {
  const l = g.options.layout;
  const busiest = g.folders?.filter((f) => f.bucket === "dated" && f.year && f.month).sort((a, b) => b.files - a.files)[0];
  const y = busiest?.year ?? 2016;
  const m = busiest?.month ?? 10;
  const d = busiest?.day ?? 16;
  const parts = [String(y), monthFolder(m, l.monthStyle), ...(l.dayFolders ? [String(d).padStart(2, "0")] : []), ...(l.typeFolders ? [l.typeNames.image] : []), "IMG_0042.HEIC"];
  const roles = ["year", "month", ...(l.dayFolders ? ["day"] : []), ...(l.typeFolders ? ["type"] : []), "file"];
  const destName = g.dest ? baseName(g.dest) : "Library";
  return (
    <div className="og-path" aria-label={`Example: ${destName}/${parts.join("/")}`}>
      <span className="og-path-root" title={g.dest ?? undefined}>
        <Icon name="drive" size={13} />
        {destName}
      </span>
      {parts.map((part, i) => (
        <span key={i} className={`og-path-seg ${roles[i]}`}>
          <Icon name="chevronRight" size={10} className="og-path-sep" />
          {roles[i] !== "file" && <Icon name="folder" size={13} />}
          <span className="og-path-name">{part}</span>
        </span>
      ))}
    </div>
  );
}

// ================================================================ workbench side panel

function SidePanel({
  g,
  set,
  running,
  mismatch,
  matchLayout,
  addSources,
  removeSource,
  chooseDest,
}: {
  g: Organize;
  set: SetOpt;
  running: boolean;
  mismatch: boolean;
  matchLayout: () => void;
  addSources: () => void;
  removeSource: (p: string) => void;
  chooseDest: () => void;
}) {
  const o = g.options;
  const layout = (patch: Partial<OrgOptions["layout"]>) => set("layout", { ...o.layout, ...patch });
  const destName = g.dest ? baseName(g.dest) : "";
  const d = g.detected;
  return (
    <aside className="og-wb-side og-scroll" aria-label="Organize settings" {...((running ? { inert: "" } : {}) as object)}>
      <section className="og-wb-sec">
        <h3 className="og-wb-h">From</h3>
        <div className="og-sources compact">
          {g.sources.map((p) => (
            <SourceRow key={p} path={p} g={g} onRemove={g.sources.length > 1 ? () => removeSource(p) : undefined} />
          ))}
        </div>
        <button type="button" className="link-btn og-wb-add" onClick={addSources}>
          Add Folder…
        </button>
      </section>

      <section className="og-wb-sec">
        <h3 className="og-wb-h">To</h3>
        <div className="og-row">
          <span className="og-ellipsis og-wb-dest" title={g.dest ?? undefined}>
            <Icon name={g.destDisk?.isVolume ? "drive" : "folder"} size={14} />
            {destName}
          </span>
          <button type="button" className="link-btn" onClick={chooseDest}>
            Change…
          </button>
        </div>
        <p className="og-wb-note num">
          {d?.kind === "trove"
            ? `Trove library. Layout read from its library file.`
            : d?.kind === "inferred"
              ? `Your own folders. Layout read from the folder names.`
              : d?.kind === "other"
                ? "New year folders go next to what's there."
                : "Empty folder."}
          {g.free != null ? ` ${bytes(g.free)} free.` : ""}
        </p>
        <div className="og-row">
          <span id="og-orig">Originals</span>
          <Segmented
            label="Originals"
            value={o.mode}
            onChange={(v) => set("mode", v)}
            options={[
              { value: "copy", label: "Copy" },
              { value: "move", label: "Move" },
            ]}
          />
        </div>
        <p className={`og-wb-note num${g.spaceOk ? "" : " bad"}`} role={g.spaceOk ? undefined : "alert"}>
          {o.mode === "move" ? (g.sameDisk ? "Same disk: each move is a rename. " : "Each file is copied, checked, then removed. ") : "Originals stay where they are. "}
          {g.spaceOk ? (g.need ? `Writes ${bytes(g.need)}.` : "No extra space needed.") : `Needs ${bytes(g.need)}, only ${bytes(g.free ?? 0)} free.`}
        </p>
      </section>

      <section className="og-wb-sec">
        <h3 className="og-wb-h">Folders</h3>
        <div className="og-row">
          <label htmlFor="og-ms-sel">Month name</label>
          <select
            id="og-ms-sel"
            className="field"
            value={o.layout.monthStyle}
            onChange={(e) =>
              layout({
                monthStyle: e.target.value as OrgOptions["layout"]["monthStyle"],
              })
            }
          >
            {MONTH_STYLES.map((m) => (
              <option key={m.value} value={m.value}>
                {m.label}
              </option>
            ))}
          </select>
        </div>
        <label className="og-row check">
          <span>Day folders</span>
          <input type="checkbox" className="og-switch" role="switch" checked={o.layout.dayFolders} onChange={(e) => layout({ dayFolders: e.target.checked })} />
        </label>
        <label className="og-row check">
          <span>Type folders</span>
          <input type="checkbox" className="og-switch" role="switch" checked={o.layout.typeFolders} onChange={(e) => layout({ typeFolders: e.target.checked })} />
        </label>
        <label className="og-row check" title="GoPro, Insta360 and DJI footage goes in a folder named after the camera">
          <span>Camera folders</span>
          <input type="checkbox" className="og-switch" role="switch" checked={o.layout.cameraFolders} onChange={(e) => layout({ cameraFolders: e.target.checked })} />
        </label>
        {(d?.kind === "trove" || d?.kind === "inferred") && (
          <p className={`og-wb-note${mismatch ? " warn" : ""}`}>
            {mismatch ? (
              <>
                Doesn't match {destName}.{" "}
                <button type="button" className="link-btn" onClick={matchLayout}>
                  Match It
                </button>
              </>
            ) : (
              `Matches the folders already in ${destName}.`
            )}
          </p>
        )}
      </section>

      <section className="og-wb-sec">
        <h3 className="og-wb-h">Decisions</h3>
        <div className="og-row">
          <label htmlFor="og-und">No date</label>
          <select id="og-und" className="field" value={o.useModified ? "modified" : "folder"} onChange={(e) => set("useModified", e.target.value === "modified")}>
            <option value="folder">Undated folder</option>
            <option value="modified">Use modified date</option>
          </select>
        </div>
        <div className="og-row">
          <label htmlFor="og-dup">Copies</label>
          <select id="og-dup" className="field" value={o.copies} onChange={(e) => set("copies", e.target.value as OrgOptions["copies"])}>
            <option value="keepOne">Keep one</option>
            <option value="setAside">Set aside</option>
            <option value="keepAll">Keep all</option>
          </select>
        </div>
        <div className="og-row">
          <label htmlFor="og-pl">Photos libraries</label>
          <select id="og-pl" className="field" value={o.photosOriginals ? "include" : "skip"} onChange={(e) => set("photosOriginals", e.target.value === "include")}>
            <option value="skip">Leave out</option>
            <option value="include">Copy originals</option>
          </select>
        </div>
        <div className="og-row">
          <label htmlFor="og-un">Unsupported files</label>
          <select id="og-un" className="field" value={o.unsupportedFolder ? "folder" : "leave"} onChange={(e) => set("unsupportedFolder", e.target.value === "folder")}>
            <option value="folder">Unsupported folder</option>
            <option value="leave">Leave them</option>
          </select>
        </div>
        <div className="og-row">
          <label htmlFor="og-cl">iCloud files</label>
          <select id="og-cl" className="field" value={o.downloadCloud ? "download" : "skip"} onChange={(e) => set("downloadCloud", e.target.value === "download")}>
            <option value="download">Download</option>
            <option value="skip">Leave out</option>
          </select>
        </div>
      </section>

      <section className="og-wb-sec">
        <h3 className="og-wb-h">Rules</h3>
        <label className="og-row check">
          <span>Keep Live Photos together</span>
          <input type="checkbox" className="og-switch" role="switch" checked={o.livePhotos} onChange={(e) => set("livePhotos", e.target.checked)} />
        </label>
        <label className="og-row check">
          <span>Bring sidecar files (.AAE, .XMP)</span>
          <input type="checkbox" className="og-switch" role="switch" checked={o.sidecars} onChange={(e) => set("sidecars", e.target.checked)} />
        </label>
      </section>

      <section className="og-wb-sec">
        <fieldset className="og-wb-kinds">
          <legend className="og-wb-h">Include</legend>
          {KINDS.map((k) => (
            <label key={k} className="og-row check">
              <span className="og-wb-kind">
                <Icon name={KIND_ICON[k]} size={14} />
                {KIND_LABEL[k]}
              </span>
              <input
                type="checkbox"
                className="og-switch"
                role="switch"
                checked={o.include.includes(k)}
                onChange={(e) => set("include", e.target.checked ? [...o.include, k] : o.include.filter((x) => x !== k))}
              />
            </label>
          ))}
        </fieldset>
      </section>
    </aside>
  );
}

// ================================================================ bottom bar

function BottomBar({ g, onStart, onOpenFolder }: { g: Organize; onStart: () => void; onOpenFolder: (path: string) => void }) {
  const destName = g.dest ? baseName(g.dest) : "";
  const verb = g.options.mode === "copy" ? "Copying" : "Moving";
  const p = g.progress;

  if (g.runState === "running" || g.runState === "undoing") {
    const frac = p && p.totalBytes ? p.doneBytes / p.totalBytes : p && p.totalFiles ? p.doneFiles / p.totalFiles : 0;
    const left = p && p.bytesPerSec > 0 ? (p.totalBytes - p.doneBytes) / p.bytesPerSec : null;
    return (
      <footer className="og-tl-bar" role="status" aria-live="polite">
        <div className="og-tl-run">
          {/* Announced once; the progress bar carries the count. */}
          <span className="sr-only">{g.runState === "undoing" ? "Undoing" : "Organizing"}</span>
          <span className="num og-nowrap" aria-hidden="true">
            {g.runState === "undoing" ? "Undoing…" : p ? `${verb} ${fmt(p.doneFiles)} of ${fmt(p.totalFiles)}` : `${verb}…`}
          </span>
          <div className="og-progress" role="progressbar" aria-label="Organizing" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(frac * 100)}>
            <div className="og-progress-fill" style={{ transform: `scaleX(${frac})` }} />
          </div>
          <span className="og-dim num og-nowrap">{g.runState === "running" && left != null && left > 1 ? `${durShort(left)} left · done by ${clock(left)}` : ""}</span>
          {g.runState === "running" && (
            <button type="button" className="btn" onClick={g.stop} title="Stop after the file being copied. Run again later to carry on.">
              Stop
            </button>
          )}
        </div>
      </footer>
    );
  }

  if (g.runState === "done" && g.result) {
    const r = g.result;
    const stopped = r.stopped;
    return (
      <footer className="og-tl-bar" role="status" aria-live="polite">
        <div className="og-tl-run">
          <Icon name={stopped || r.failures.length ? "info" : "check"} size={16} className={stopped || r.failures.length ? "og-warn" : "og-ok"} />
          <span className="num">
            {stopped ? stoppedLine(stopped, r.written.files, destName) : `Added ${fmt(r.written.files)} files to ${destName} in ${dur(r.secs).replace("about ", "")}.`}
            {r.failures.length ? ` ${fmt(r.failures.length)} couldn't be done.` : ""}
          </span>
          <div className="og-tl-acts">
            {g.trashed.length ? (
              <span className="og-dim og-undo-off" title="Put the originals back from the Trash to undo">
                Put originals back to undo
              </span>
            ) : r.written.files ? (
              <button type="button" className="btn" onClick={g.undo}>
                Undo
              </button>
            ) : null}
            <button type="button" className="btn" onClick={g.finish}>
              {stopped ? "Carry On…" : "Done"}
            </button>
            {g.dest && (
              <button type="button" className="btn primary" onClick={() => onOpenFolder(g.dest!)}>
                Open in Trove
              </button>
            )}
          </div>
        </div>
      </footer>
    );
  }

  const s = g.summary;
  const nothing = !!s && s.write.files === 0;
  const busy = !s || g.planning;
  return (
    <footer className="og-tl-bar">
      <div className="og-tl-dest">
        <span className="og-dim">{g.options.mode === "copy" ? "Copy into" : "Move into"}</span>
        <span className="og-tl-destbtn" title={g.dest ?? undefined}>
          <Icon name="drive" size={14} />
          {g.dest ? tidyPath(g.dest) : ""}
        </span>
        <span className={`og-dim num${g.spaceOk ? "" : " og-bad"}`}>
          {g.runState === "undone"
            ? "Undone. Everything is back where it was."
            : !s
              ? waitingLine(g)
              : nothing
                ? `Everything here is already in ${destName}.`
                : !g.spaceOk
                  ? `Needs ${bytes(g.need)}, ${bytes(g.free ?? 0)} free`
                  : `${g.need ? bytes(g.need) : "No extra space"} · ${dur(g.secs)} · done by ${clock(g.secs)}`}
        </span>
      </div>
      <button type="button" className="btn primary og-tl-go" disabled={busy || !g.spaceOk || nothing} onClick={onStart}>
        {nothing ? "Nothing to Add" : s ? `Organize ${fmt(s.write.files)} Files` : "Organize"}
      </button>
    </footer>
  );
}

function stoppedLine(why: string, written: number, dest: string): string {
  const done = `${fmt(written)} files are in ${dest}.`;
  switch (why) {
    case "cancelled":
      return `Stopped. ${done} Run again to carry on from there.`;
    case "full":
      return `${dest} is full. ${done} Free some space and run again to carry on.`;
    case "gone":
      return `${dest} went away (unplugged?). ${done} Plug it back in and run again.`;
    case "sourceGone":
      return `A folder being organized went away (unplugged?). ${done} Plug it back in and run again.`;
    default:
      return `Stopped. ${done}`;
  }
}
