// The Overview tab: a bar per year (what's there, what this adds), the
// chosen year's months and days, then the calls only the person can make
// and the things Trove handles on its own.
import { useMemo, useState, type CSSProperties, type ReactNode } from "react";
import type { OrgFolder, OrgOptions, OrgSummary } from "../../types";
import { Icon, type IconName } from "../Icons";
import { Segmented } from "../Segmented";
import { MONTHS, baseName, bytes, count, fmt, monthFolder, plural, size } from "./model";
import type { Organize } from "./useOrganize";

type SetOpt = <K extends keyof OrgOptions>(k: K, v: OrgOptions[K]) => void;

/** How many cards under "Needs your call" (the dot on the Overview tab). */
export function decisionCount(s: OrgSummary, o: OrgOptions, mismatch: boolean): number {
  let n = 0;
  if (mismatch) n++;
  if (count(s.after, "undated") || o.useModified) n++;
  if (count(s.after, "copyOf") + count(s.after, "duplicates")) n++;
  if (s.photosLibrary.files) n++;
  if (s.cloud.files) n++;
  return n;
}

interface Day {
  d: number;
  files: number;
  bytes: number;
  exists: boolean;
  types: { name: string; files: number }[];
}
interface Month {
  m: number;
  files: number;
  bytes: number;
  days: Day[];
}

/** The dated folders, grouped by year and month. */
function byDate(folders: OrgFolder[]): Map<number, Month[]> {
  const years = new Map<number, Map<number, Month>>();
  for (const f of folders) {
    if (f.bucket !== "dated" || f.year == null || f.month == null) continue;
    const months = years.get(f.year) ?? new Map<number, Month>();
    years.set(f.year, months);
    const m = months.get(f.month) ?? { m: f.month, files: 0, bytes: 0, days: [] };
    months.set(f.month, m);
    m.files += f.files;
    m.bytes += f.bytes;
    const dd = f.day ?? 0;
    let day = m.days.find((x) => x.d === dd);
    if (!day) {
      day = { d: dd, files: 0, bytes: 0, exists: true, types: [] };
      m.days.push(day);
    }
    day.files += f.files;
    day.bytes += f.bytes;
    day.exists &&= f.exists;
    // A type or camera folder inside the day (or the month, without day folders).
    if (f.dir.split("/").length > (f.day != null ? 3 : 2)) day.types.push({ name: baseName(f.dir), files: f.files });
  }
  const out = new Map<number, Month[]>();
  for (const [y, ms] of years) out.set(y, [...ms.values()].sort((a, b) => a.m - b.m));
  return out;
}

export function Overview({ g, set, mismatch, onKeepMine, matchLayout }: {
  g: Organize;
  set: SetOpt;
  mismatch: boolean;
  onKeepMine: () => void;
  matchLayout: () => void;
}) {
  const s = g.summary!;
  const o = g.options;
  const l = o.layout;
  const destName = g.dest ? baseName(g.dest) : "the destination";
  const hasExisting = !!g.detected && g.detected.kind !== "empty";
  const dates = useMemo(() => byDate(g.folders ?? []), [g.folders]);

  const [year, setYear] = useState<number | null>(null);
  const [hover, setHover] = useState<number | null>(null);
  const [month, setMonth] = useState<number | null>(null);
  const [day, setDay] = useState<number | null>(null);

  const chart = s.years;
  const busiest = chart.reduce<(typeof chart)[number] | undefined>((a, c) => (!a || c.adding > a.adding ? c : a), undefined);
  const selY = year != null && chart.some((c) => c.year === year) ? year : busiest?.year;
  const months = selY != null ? (dates.get(selY) ?? []) : [];
  const M = months.find((m) => m.m === month) ?? months.reduce<Month | undefined>((a, b) => (!a || b.files > a.files ? b : a), undefined);
  const D = M && l.dayFolders ? (M.days.find((d) => d.d === day) ?? M.days.reduce((a, b) => (b.files > a.files ? b : a), M.days[0])) : undefined;
  const max = Math.max(1, ...chart.map((c) => c.there + c.adding));
  const shown = chart.find((c) => c.year === (hover ?? selY));

  // While running, the new part of each year fills up, oldest first.
  const done = g.runState === "done" ? Infinity : g.runState === "running" ? (g.progress?.doneFiles ?? 0) : 0;
  let acc = 0;
  const fillFor = (n: number) => {
    const f = Math.max(0, Math.min(1, (done - acc) / Math.max(1, n)));
    acc += n;
    return f;
  };

  const undated = count(s.after, "undated");
  const copies = count(s.after, "copyOf") + count(s.after, "duplicates");
  const copiesBytes = size(s.after, "copyOf") + size(s.after, "duplicates");
  const decisions = decisionCount(s, o, mismatch);
  const destInside = g.dest ? g.sources.find((src) => g.dest!.startsWith(src + "/")) : undefined;

  return (
    <div className="og-cb-overview">
      {chart.length > 0 ? (
        <>
          <div className="og-years og-cb-years" role="radiogroup" aria-label="Year" onPointerLeave={() => setHover(null)}>
            {chart.map((c) => {
              const fill = fillFor(c.adding);
              const h = ((c.there + c.adding) / max) * 120 + 3;
              return (
                <button
                  key={c.year}
                  type="button"
                  role="radio"
                  aria-checked={selY === c.year}
                  aria-label={`${c.year}: ${c.adding ? `${fmt(c.adding)} to add` : "nothing to add"}${c.there ? `, ${fmt(c.there)} already there` : ""}`}
                  className={`og-year${selY === c.year ? " on" : ""}`}
                  onClick={() => {
                    setYear(c.year);
                    setMonth(null);
                    setDay(null);
                  }}
                  onPointerEnter={() => setHover(c.year)}
                  onFocus={() => setHover(c.year)}
                  onBlur={() => setHover(null)}
                >
                  <span className="og-cb-bar" style={{ height: h }}>
                    {c.adding > 0 && (
                      <span className="og-cb-bar-new" style={{ flexBasis: `${(c.adding / (c.adding + c.there)) * 100}%` }}>
                        <span className="og-year-done" style={{ transform: `scaleY(${fill})` }} />
                      </span>
                    )}
                    {c.there > 0 && <span className="og-cb-bar-old" />}
                  </span>
                  <span className="og-year-label num">{c.year}</span>
                  <span className="og-year-n num">{c.adding ? `+${fmt(c.adding)}` : "–"}</span>
                </button>
              );
            })}
          </div>
          <div className="og-cb-legend" aria-live="polite">
            {shown ? (
              <span className="num">
                <strong>{shown.year}</strong> · {shown.adding ? `${fmt(shown.adding)} files to add` : "nothing new"}
                {hasExisting ? ` · ${fmt(shown.there)} already there` : ""}
              </span>
            ) : (
              <span />
            )}
            {hasExisting && (
              <span className="og-cb-keys">
                <span className="og-key old" /> already there <span className="og-key add" /> to add
              </span>
            )}
          </div>
        </>
      ) : (
        <p className="og-cb-nothing">No dated files to add{undated ? `; ${plural(undated, "file")} without a date go to “${l.undated}”` : ""}.</p>
      )}

      {selY != null && M ? (
        <div className="og-tl-detail">
          <div className="og-months" role="radiogroup" aria-label={`Month in ${selY}`}>
            {MONTHS.map((name, i) => {
              const mm = months.find((x) => x.m === i + 1);
              return (
                <button
                  key={name}
                  type="button"
                  role="radio"
                  aria-checked={M.m === i + 1}
                  disabled={!mm}
                  className={`og-month${M.m === i + 1 ? " on" : ""}`}
                  onClick={() => {
                    setMonth(i + 1);
                    setDay(null);
                  }}
                >
                  {name.slice(0, 3)}
                  <span className="og-month-n num">{mm ? `+${fmt(mm.files)}` : "–"}</span>
                </button>
              );
            })}
          </div>

          <div className="og-cal-wrap">
            {l.dayFolders && (
              <div className="og-cal" role="group" aria-label={`${MONTHS[M.m - 1]} ${selY}`}>
                {["S", "M", "T", "W", "T", "F", "S"].map((w, i) => (
                  <span key={"w" + i} className="og-cal-dow" aria-hidden="true">
                    {w}
                  </span>
                ))}
                {Array.from({ length: new Date(selY, M.m, 0).getDate() }, (_, i) => {
                  const dd = M.days.find((x) => x.d === i + 1);
                  const maxDay = Math.max(1, ...M.days.map((x) => x.files));
                  return (
                    <button
                      key={i}
                      type="button"
                      className={`og-day${dd ? " has" : ""}${dd && !dd.exists && hasExisting ? " fresh" : ""}${D?.d === i + 1 ? " on" : ""}`}
                      disabled={!dd}
                      aria-pressed={D?.d === i + 1}
                      style={{ gridColumnStart: i === 0 ? new Date(selY, M.m - 1, 1).getDay() + 1 : undefined, ...(dd ? { "--a": 0.2 + 0.8 * (dd.files / maxDay) } : {}) } as CSSProperties}
                      onClick={() => setDay(i + 1)}
                      aria-label={`${MONTHS[M.m - 1]} ${i + 1}: ${dd ? `${fmt(dd.files)} to add` : "nothing to add"}`}
                    >
                      <span className="num">{i + 1}</span>
                    </button>
                  );
                })}
              </div>
            )}
            <div className="og-daycard">
              <span className="og-label">
                {selY} › {monthFolder(M.m, l.monthStyle)}
                {D && D.d ? ` › ${String(D.d).padStart(2, "0")}` : ""}
              </span>
              <p className="og-daycard-state num">
                {hasExisting && (D ? D.exists : M.days.every((x) => x.exists)) ? "Folder already there" : "New folder"} · adds {fmt((D ?? M).files)}
              </p>
              {(D ? [D] : M.days).some((x) => x.types.length > 0) && (
                <ul className="og-daytypes">
                  {mergeTypes(D ? [D] : M.days).map((t) => (
                    <li key={t.name}>
                      <Icon name="folder" size={14} />
                      <span>{t.name}</span>
                      <span className="num og-dim">{fmt(t.files)}</span>
                    </li>
                  ))}
                </ul>
              )}
              <span className="og-daycard-size num">{bytes((D ?? M).bytes)}</span>
            </div>
          </div>
        </div>
      ) : null}

      {decisions > 0 && (
        <section className="og-decide" aria-label="Needs your call">
          <h3 className="og-wb-h">Needs your call</h3>
          <div className="og-decide-grid">
            {mismatch && g.detected && (g.detected.kind === "trove" || g.detected.kind === "inferred") && (
              <Card icon="folder" title={`Your layout doesn't match ${destName}`} tone="warn">
                <p>
                  {destName} uses <code>{monthFolder(10, (g.detected.kind === "trove" ? g.detected.manifest.layout : g.detected.layout).monthStyle)}</code>
                  {(g.detected.kind === "trove" ? g.detected.manifest.layout : g.detected.layout).dayFolders ? " with day folders" : ", no day folders"}. With your settings, new folders would sit next to the old ones.
                </p>
                <div className="og-card-btns">
                  <button type="button" className="btn primary" onClick={matchLayout}>
                    Match {destName}
                  </button>
                  <button type="button" className="btn" onClick={onKeepMine}>
                    Keep Mine
                  </button>
                </div>
              </Card>
            )}
            {(undated > 0 || o.useModified) && (
              <Card icon="calendar" title={undated ? `${plural(undated, "file has", "files have")} no real date` : "Files with no date use their modified date"}>
                <p>No camera date and no date in the name. Their modified date often changed when they were copied between drives, so it may not be when they were taken.</p>
                <Segmented
                  label="Files with no date"
                  value={o.useModified ? "modified" : "folder"}
                  onChange={(v) => set("useModified", v === "modified")}
                  options={[
                    { value: "folder", label: `“${l.undated}” folder` },
                    { value: "modified", label: "Use modified date" },
                  ]}
                />
              </Card>
            )}
            {copies > 0 && (
              <Card icon="duplicates" title={`${plural(copies, "copy", "copies")}, ${bytes(copiesBytes)}`}>
                <p>The same file, found more than once in these folders. Matched by content, not name.</p>
                <Segmented
                  label="Copies"
                  value={o.copies}
                  onChange={(v) => set("copies", v)}
                  options={[
                    { value: "keepOne", label: "Keep one" },
                    { value: "setAside", label: "Set aside" },
                    { value: "keepAll", label: "Keep all" },
                  ]}
                />
              </Card>
            )}
            {s.photosLibrary.files > 0 && (
              <Card icon="photo" title={`A Photos library with ${plural(s.photosLibrary.files, "original")}`}>
                <p>
                  Photos manages it, so Trove never moves anything out of it; it can copy the originals ({bytes(s.photosLibrary.bytes)}).
                </p>
                <Segmented
                  label="Photos library"
                  value={o.photosOriginals ? "include" : "skip"}
                  onChange={(v) => set("photosOriginals", v === "include")}
                  options={[
                    { value: "skip", label: "Leave it out" },
                    { value: "include", label: "Copy originals" },
                  ]}
                />
              </Card>
            )}
            {s.cloud.files > 0 && (
              <Card icon="download" title={`${plural(s.cloud.files, "file is", "files are")} only in iCloud`}>
                <p>They show in Finder but aren't on this Mac. Downloading them fetches {bytes(s.cloud.bytes)}.</p>
                <Segmented
                  label="iCloud files"
                  value={o.downloadCloud ? "download" : "skip"}
                  onChange={(v) => set("downloadCloud", v === "download")}
                  options={[
                    { value: "download", label: "Download them" },
                    { value: "skip", label: "Leave them out" },
                  ]}
                />
              </Card>
            )}
          </div>
        </section>
      )}

      <section className="og-handled" aria-label="Handled for you">
        <h3 className="og-wb-h">Handled for you</h3>
        <ul>
          {count(s.after, "alreadyThere") > 0 && (
            <Handled icon="check">
              {plural(count(s.after, "alreadyThere"), "file is", "files are")} already in {destName}, matched by content. They're skipped.
            </Handled>
          )}
          {count(s.after, "unsupported") > 0 && (
            <Handled icon="folder">
              {plural(count(s.after, "unsupported"), "file")} Trove can't sort by date (.zip, .psd, .dmg…) go to “{l.unsupported}”, keeping their old folder path, so nothing gets left behind.
            </Handled>
          )}
          {count(s.after, "companion") > 0 && (
            <Handled icon="video">{plural(count(s.after, "companion"), "Live Photo video or sidecar file", "Live Photo videos and sidecar files")} stay next to the photo they belong to.</Handled>
          )}
          {count(s.after, "junk") > 0 && <Handled icon="trash">{plural(count(s.after, "junk"), "system file")} (.DS_Store, Thumbs.db) are skipped.</Handled>}
          {count(s.after, "link") > 0 && <Handled icon="info">{plural(count(s.after, "link"), "shortcut")} (symbolic links) are left alone, so nothing is sorted twice.</Handled>}
          {count(s.after, "unreadable") > 0 && (
            <Handled icon="info">{plural(count(s.after, "unreadable"), "file")} couldn't be read. They're listed under Files, and Trove tries them again next time.</Handled>
          )}
          {s.unlisted.length > 0 && <Handled icon="info">{plural(s.unlisted.length, "folder")} couldn't be opened, so the files in them aren't counted.</Handled>}
          {s.renamed > 0 && (
            <Handled icon="file">
              {s.renamed === 1 ? "Two different files share a name on the same day. One gets “(2)”" : `${fmt(s.renamed)} files share a name with a different file on the same day. Each gets a number`}, so nothing is overwritten.
            </Handled>
          )}
          {destInside && <Handled icon="info">{destName} is inside {baseName(destInside)}, so Trove leaves it out of the scan and never re-sorts its own output.</Handled>}
          <Handled icon="clock">Dates use the time where the photo was taken, so a photo at 11:40 PM stays on its own day.</Handled>
          <Handled icon="pause">If a drive is unplugged or fills up, Trove stops cleanly. Run again and it carries on; nothing is ever half-copied.</Handled>
        </ul>
      </section>
    </div>
  );
}

function mergeTypes(days: Day[]): { name: string; files: number }[] {
  const m = new Map<string, number>();
  for (const d of days) for (const t of d.types) m.set(t.name, (m.get(t.name) ?? 0) + t.files);
  return [...m.entries()].map(([name, files]) => ({ name, files })).sort((a, b) => b.files - a.files);
}

function Card({ icon, title, tone, children }: { icon: IconName; title: string; tone?: "warn"; children: ReactNode }) {
  return (
    <div className={`og-decide-card${tone ? ` ${tone}` : ""}`}>
      <Icon name={icon} size={18} className="og-decide-ico" />
      <h4 className="num">{title}</h4>
      {children}
    </div>
  );
}

function Handled({ icon, children }: { icon: IconName; children: ReactNode }) {
  return (
    <li>
      <Icon name={icon} size={14} />
      <span className="num">{children}</span>
    </li>
  );
}
