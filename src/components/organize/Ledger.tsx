// Before & After: every file counted once on the left (what the folders
// held) and once on the right (where it is now). The totals must meet.
// After a run, each original folder is checked again before Trove calls it
// safe to delete.
import { useRef, useState } from "react";
import { createPortal } from "react-dom";
import { revealInFinder } from "../../api";
import type { OrgAfter, OrgBlocker, OrgOptions, OrgOriginal, Tally } from "../../types";
import { useModalFocus } from "../../useModalFocus";
import { Icon, type IconName } from "../Icons";
import { LEFT, WRITTEN, baseName, bytes, fmt, plural, tidyPath } from "./model";
import type { Organize } from "./useOrganize";

const BEFORE: { key: string; label: string; sub?: string; icon: IconName }[] = [
  { key: "image", label: "Photos", icon: "photo" },
  { key: "video", label: "Videos", icon: "video" },
  { key: "audio", label: "Audio", icon: "audio" },
  { key: "pdf", label: "PDFs", icon: "pdf" },
  { key: "sidecar", label: "Sidecar files", sub: ".AAE, .XMP, previews", icon: "copy" },
  { key: "other", label: "Other files", sub: "Not photos, videos or PDFs", icon: "file" },
  { key: "link", label: "Shortcuts", sub: "Symbolic links", icon: "file" },
  { key: "junk", label: "System files", sub: ".DS_Store and the like", icon: "trash" },
];

function afterLabel(k: OrgAfter, o: OrgOptions, dest: string): [string, string?] {
  const l = o.layout;
  switch (k) {
    case "dated":
      return ["Dated folders", `Year › month${l.dayFolders ? " › day" : ""}${l.typeFolders || l.cameraFolders ? ` › ${l.typeFolders ? "type" : ""}${l.typeFolders && l.cameraFolders ? " or " : ""}${l.cameraFolders ? "camera" : ""}` : ""}`];
    case "companion":
      return ["Next to their photo", "Live Photo videos and sidecars"];
    case "undated":
      return [l.undated, "No real date found"];
    case "unsupported":
      return [l.unsupported, "Old folder paths kept"];
    case "duplicates":
      return [l.duplicates, "Extra copies, to check later"];
    case "alreadyThere":
      return [`Already in ${dest}`, o.mode === "move" ? "Original left in place" : "Not copied again"];
    case "copyOf":
      return ["Extra copies", "One copy was kept"];
    case "excluded":
      return ["Types you left out"];
    case "photosLibrary":
      return ["Inside a Photos library", "Photos manages these"];
    case "cloud":
      return ["Only in iCloud", "Not downloaded"];
    case "sidecarOff":
      return ["Sidecar files", "You turned these off"];
    case "unreadable":
      return ["Couldn't read", "Tried again next time"];
    case "link":
      return ["Shortcuts", "Left alone"];
    case "junk":
      return ["System files", "Finder makes them again"];
  }
}

export function Ledger({ g, onFix, onShowLeft }: { g: Organize; onFix: (patch: Partial<OrgOptions>) => void; onShowLeft: () => void }) {
  const plan = g.runPlan ?? g.summary;
  if (!plan) return null;
  const o = g.options;
  const destName = g.dest ? baseName(g.dest) : "the destination";
  const after: Partial<Record<OrgAfter, Tally>> = g.result?.after ?? g.progress?.after ?? {};
  const N = plan.files.files;
  const done = Object.values(after).reduce((n, t) => n + (t?.files ?? 0), 0);
  const doneBytes = Object.values(after).reduce((n, t) => n + (t?.bytes ?? 0), 0);
  const togo = Math.max(0, N - done);
  const finished = g.runState === "done" && !g.result?.stopped && !g.result?.failures.length;
  const failed = g.result?.failures ?? [];
  const groups = [
    { title: `In ${destName}`, sub: o.mode === "move" ? "Moved, then checked" : "Copied, then read back and compared", keys: WRITTEN, icon: "folder" as IconName },
    { title: o.mode === "move" ? "Left where they were" : "Not copied", sub: "Nothing here is deleted", keys: LEFT, icon: "minus" as IconName },
  ];

  return (
    <div className="og-ledger">
      <div className={`og-ledger-sum${finished ? " ok" : ""}`} role="status" aria-live={finished ? "polite" : "off"}>
        <div className="og-ledger-eq num">
          <span>
            <span className="og-ledger-big">{fmt(N)}</span> before
          </span>
          <span className="og-ledger-op">=</span>
          <span>
            <span className="og-ledger-big">{fmt(done)}</span> after
          </span>
          {togo > 0 && (
            <>
              <span className="og-ledger-op">+</span>
              <span className="og-dim">
                <span className="og-ledger-big">{fmt(togo)}</span> {g.runState === "running" ? "still to go" : "not done"}
              </span>
            </>
          )}
        </div>
        <p className="og-ledger-line">
          {finished ? (
            <>
              <Icon name="check" size={14} /> Every file is accounted for. Before and after match, nothing is missing, and every copy was read back and compared.
            </>
          ) : g.runState === "undone" ? (
            "Undone. Every file is back where it was, and the folders Trove made are gone."
          ) : g.runState === "undoing" ? (
            "Putting files back, newest first…"
          ) : g.result?.stopped ? (
            "Stopped part way. Every file is either in its new place, checked, or still where it was. Run again to carry on."
          ) : failed.length ? (
            `${plural(failed.length, "file")} couldn't be done and stayed where ${failed.length === 1 ? "it was" : "they were"}.`
          ) : (
            "Each file is counted once on the left, and once on the right as soon as it lands. The two totals have to meet."
          )}
        </p>
      </div>

      {failed.length > 0 && (
        <section className="og-failures" aria-label="Files that couldn't be done">
          <h4>Couldn't be done</h4>
          <ul>
            {failed.slice(0, 20).map((f) => (
              <li key={f.path} className="num">
                <span className="og-file-name" title={f.path}>
                  {baseName(f.path)}
                </span>
                <span className="og-dim">{f.error}</span>
              </li>
            ))}
          </ul>
          {failed.length > 20 && <p className="og-dim num">and {fmt(failed.length - 20)} more</p>}
        </section>
      )}

      {g.runState === "done" && !g.result?.stopped && <Originals g={g} onFix={onFix} onShowLeft={onShowLeft} />}

      <div className="og-ledger-cols">
        <section className="og-ledger-card" aria-label="Before">
          <header>
            <h3>Before</h3>
            <span className="og-dim num">
              In your {g.sources.length === 1 ? "folder" : `${g.sources.length} folders`} · {bytes(plan.files.bytes)}
            </span>
          </header>
          <ul>
            {BEFORE.filter((b) => plan.before[b.key]?.files).map((b) => (
              <li key={b.key} className="og-ledger-row">
                <Icon name={b.icon} size={15} className="og-ledger-ico" />
                <span className="og-ledger-name">
                  {b.label}
                  {b.sub && <span className="og-ledger-sub">{b.sub}</span>}
                </span>
                <span className="og-ledger-n num">{fmt(plan.before[b.key].files)}</span>
                <span className="og-ledger-b num">{bytes(plan.before[b.key].bytes)}</span>
                <span className="og-ledger-state" />
              </li>
            ))}
          </ul>
          <footer className="num">
            <span>Total</span>
            <span className="og-ledger-n">{fmt(N)}</span>
            <span className="og-ledger-b">{bytes(plan.files.bytes)}</span>
            <span className="og-ledger-state" />
          </footer>
        </section>

        <Icon name="chevronRight" size={16} className="og-ledger-arrow" />

        <section className="og-ledger-card" aria-label="After">
          <header>
            <h3>After</h3>
            <span className="og-dim num">Where each file is now · {bytes(doneBytes)}</span>
          </header>
          {groups.map((grp) => {
            const keys = grp.keys.filter((k) => plan.after[k]?.files);
            if (!keys.length) return null;
            return (
              <div key={grp.title} className="og-ledger-group">
                <h4>
                  {grp.title} <span className="og-dim">{grp.sub}</span>
                </h4>
                <ul>
                  {keys.map((k) => {
                    const a = after[k];
                    const [label, sub] = afterLabel(k, o, destName);
                    return (
                      <li key={k} className={`og-ledger-row${a?.files ? "" : " empty"}`}>
                        <Icon name={grp.icon} size={15} className="og-ledger-ico" />
                        <span className="og-ledger-name">
                          {label}
                          {sub && <span className="og-ledger-sub">{sub}</span>}
                        </span>
                        <span className="og-ledger-n num">{fmt(a?.files ?? 0)}</span>
                        <span className="og-ledger-b num">{bytes(a?.bytes ?? 0)}</span>
                        <span className="og-ledger-state" />
                      </li>
                    );
                  })}
                </ul>
              </div>
            );
          })}
          {togo > 0 && (
            <div className="og-ledger-row togo">
              <Icon name={g.runState === "running" ? "clock" : "recover"} size={15} className="og-ledger-ico" />
              <span className="og-ledger-name">{g.runState === "running" ? "Still to go" : "Still where they were"}</span>
              <span className="og-ledger-n num">{fmt(togo)}</span>
              <span className="og-ledger-b num">{bytes(Math.max(0, plan.files.bytes - doneBytes))}</span>
              <span className="og-ledger-state" />
            </div>
          )}
          <footer className="num">
            <span>Total</span>
            <span className={`og-ledger-n${finished ? " og-ok" : ""}`}>{fmt(done + togo)}</span>
            <span className="og-ledger-b">{bytes(plan.files.bytes)}</span>
            <span className="og-ledger-state">{finished && <Icon name="check" size={12} className="og-ok" />}</span>
          </footer>
        </section>
      </div>
    </div>
  );
}

// ================================================================ safe to delete the originals

const FIX: Record<OrgBlocker["why"], { why: (n: number) => string; fix?: [string, Partial<OrgOptions>] }> = {
  excluded: {
    why: (n) => `${plural(n, "file is a type", "files are types")} you left out`,
    fix: ["Include Them", { include: ["image", "video", "audio", "pdf"], unsupportedFolder: true }],
  },
  photosLibrary: { why: (n) => `${plural(n, "file is", "files are")} inside a Photos library`, fix: ["Copy Originals Too", { photosOriginals: true }] },
  cloud: { why: (n) => `${plural(n, "file is", "files are")} only in iCloud`, fix: ["Download and Add", { downloadCloud: true }] },
  sidecarOff: { why: (n) => `${plural(n, "sidecar file")} weren't brought along`, fix: ["Bring Them", { sidecars: true }] },
  unreadable: { why: (n) => `${plural(n, "file")} couldn't be read` },
  unlisted: { why: (n) => `${plural(n, "folder")} couldn't be opened` },
  notCopied: { why: (n) => `${plural(n, "file has", "files have")} no copy in the destination` },
};

function Originals({ g, onFix, onShowLeft }: { g: Organize; onFix: (patch: Partial<OrgOptions>) => void; onShowLeft: () => void }) {
  const [confirm, setConfirm] = useState<OrgOriginal | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const destName = g.dest ? baseName(g.dest) : "the destination";
  const list = g.originals;
  const inTrash = new Set(g.trashed.map((t) => t.original));
  const sources = g.info?.sources.map((s) => s.path) ?? g.sources;

  const act = async (path: string, fn: () => Promise<void>) => {
    setBusy(path);
    setErr(null);
    try {
      await fn();
    } catch (e) {
      setErr(String(e));
    } finally {
      setBusy(null);
    }
  };

  const safe = list?.filter((x) => x.verdict === "safe") ?? [];
  const status = !list
    ? g.checking
      ? `Checking ${baseName(sources[g.checking.source] ?? "")} again before calling it safe… ${fmt(g.checking.done)} of ${fmt(g.checking.total)}`
      : "Checking each folder again before calling it safe…"
    : [
        inTrash.size ? `${inTrash.size} in the Trash` : "",
        safe.length - inTrash.size > 0 ? `${safe.length - inTrash.size} safe to delete` : "",
        list.length - safe.length > 0 ? `${list.length - safe.length} not safe yet` : "",
      ]
        .filter(Boolean)
        .join(" · ");

  return (
    <section className="og-orig" aria-label="Your original folders">
      <header>
        <h3>Your original folders</h3>
        <span className="og-dim num" role="status">
          {!list && <span className="spinner sm" aria-hidden="true" />}
          {status}
        </span>
      </header>
      {err && (
        <p className="og-orig-warn" role="alert">
          <Icon name="info" size={13} /> {err}
        </p>
      )}
      <ul>
        {(list ?? sources.map((p) => ({ path: p, name: baseName(p), verdict: "cancelled" as const }) as Partial<OrgOriginal> & { path: string; name: string })).map((x) => {
          const trashed = inTrash.has(x.path);
          const state = !list ? "checking" : trashed ? "trashed" : x.verdict === "safe" ? "safe" : x.verdict === "destInside" ? "inside" : x.verdict === "gone" ? "gone" : "blocked";
          const full = x as OrgOriginal;
          const notes: string[] = [];
          if (state === "safe") {
            if (full.nameSaysKeep) notes.push(`Its name says to keep it. Every file in it is safe in ${destName}, but check you don't keep it for another reason.`);
            if (full.syncsIcloud) notes.push("This folder syncs with iCloud Drive, so the Trash removes it from your other devices too.");
            if (full.isVolume) notes.push("It's a whole drive, so Trove moves what's on it to the drive's own Trash. The drive itself stays.");
          }
          const notCopied = full.blockers?.reduce((n, b) => n + b.files, 0) ?? 0;
          return (
            <li key={x.path} className={`og-orig-row ${state}`}>
              <Icon name={full.isVolume ? "drive" : "folder"} size={18} className="og-orig-ico" />
              <div className="og-orig-body">
                <span className="og-orig-name" title={x.name}>
                  {x.name}
                </span>
                <span className="og-orig-path" title={x.path}>
                  {tidyPath(x.path)}
                </span>
                <div className="og-orig-status num">
                  {state === "checking" && <span className="og-dim">Waiting to be checked</span>}
                  {state === "safe" && (
                    <span className="og-orig-ok">
                      <Icon name="check" size={13} /> Safe to delete. All {fmt(full.files)} files are in {destName}, checked byte for byte.
                    </span>
                  )}
                  {state === "trashed" && <span className="og-dim">In the Trash. {bytes(full.frees)} comes back once you empty it.</span>}
                  {state === "gone" && <span className="og-dim">Not there any more.</span>}
                  {state === "inside" && (
                    <span className="og-orig-warn">
                      <Icon name="info" size={13} /> Not safe: your organized folder, “{destName}”, is inside this {full.isVolume ? "drive" : "folder"}. Deleting it would delete the organized files too.
                    </span>
                  )}
                  {state === "blocked" && (
                    <>
                      <span className="og-orig-warn">
                        <Icon name="info" size={13} /> Not safe yet: {plural(notCopied, "file is", "files are")} only here.
                      </span>
                      <ul className="og-orig-why">
                        {full.blockers.map((b) => (
                          <li key={b.why}>
                            <span>{FIX[b.why].why(b.files)}</span>
                            {FIX[b.why].fix ? (
                              <button type="button" className="link-btn" onClick={() => onFix(FIX[b.why].fix![1])}>
                                {FIX[b.why].fix![0]}
                              </button>
                            ) : b.examples[0] ? (
                              <button type="button" className="link-btn" onClick={b.why === "unreadable" ? onShowLeft : () => revealInFinder(b.examples[0])}>
                                {b.why === "unreadable" ? "Show Files" : "Show One"}
                              </button>
                            ) : null}
                          </li>
                        ))}
                      </ul>
                    </>
                  )}
                  {notes.map((n) => (
                    <p key={n} className="og-orig-note">
                      {n}
                    </p>
                  ))}
                </div>
              </div>
              <div className="og-orig-act">
                {state === "safe" && (
                  <button type="button" className="btn danger" disabled={busy === x.path} onClick={() => setConfirm(full)}>
                    {full.isVolume ? "Move Contents to Trash…" : "Move to Trash…"}
                  </button>
                )}
                {state === "trashed" && (
                  <button type="button" className="btn" disabled={busy === x.path} onClick={() => act(x.path, () => g.putBack(x.path))}>
                    Put Back
                  </button>
                )}
                {state !== "gone" && (
                  <button
                    type="button"
                    className="btn og-orig-reveal"
                    onClick={() => revealInFinder(trashed ? (g.trashed.find((t) => t.original === x.path)?.inTrash ?? x.path) : x.path)}
                    title={trashed ? "Shows it in the Trash" : x.path}
                  >
                    <Icon name="reveal" size={13} />
                    {trashed ? "Show in Trash" : "Show in Finder"}
                  </button>
                )}
                <span className="og-orig-free num">{state === "safe" ? `Frees ${bytes(full.frees)}` : ""}</span>
              </div>
            </li>
          );
        })}
      </ul>
      {confirm && (
        <TrashConfirm
          x={confirm}
          dest={destName}
          onCancel={() => setConfirm(null)}
          onConfirm={() => {
            const x = confirm;
            setConfirm(null);
            act(x.path, () => g.trash(x.path));
          }}
        />
      )}
    </section>
  );
}

function TrashConfirm({ x, dest, onCancel, onConfirm }: { x: OrgOriginal; dest: string; onCancel: () => void; onConfirm: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  // Destructive: Cancel has focus first.
  useModalFocus(ref, onCancel, ".og-trash-cancel");
  return createPortal(
    <div className="modal-overlay og-trash-overlay" onMouseDown={(e) => e.target === e.currentTarget && onCancel()}>
      <div ref={ref} className="modal og-trash" role="alertdialog" aria-modal="true" aria-labelledby="og-trash-title" aria-describedby="og-trash-desc">
        <div className="modal-body">
          <Icon name="trash" size={22} className="og-trash-ico" />
          <h2 id="og-trash-title" className="og-trash-title">
            Move “{x.name}” to the Trash?
          </h2>
          <p id="og-trash-desc" className="og-trash-desc num">
            {x.isVolume ? "Everything on this drive" : "This folder"} ({fmt(x.files)} files) goes to the Trash. Every file is in {dest}, checked byte for byte. You can put it back until you empty the Trash, which frees {bytes(x.frees)}.
          </p>
          <code className="og-trash-path">{x.path}</code>
          <div className="og-trash-btns">
            <button type="button" className="btn og-trash-cancel" onClick={onCancel}>
              Cancel
            </button>
            <button type="button" className="btn danger solid" onClick={onConfirm}>
              Move to Trash
            </button>
          </div>
        </div>
      </div>
    </div>,
    document.body
  );
}
