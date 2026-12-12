// The Folders, Files and Library File tabs.
import { useEffect, useMemo, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { organize, revealInFinder } from "../../api";
import type { OrgAfter, OrgFileGroup, OrgFileRow, OrgFolder, OrgManifest } from "../../types";
import { Icon } from "../Icons";
import { Segmented } from "../Segmented";
import { baseName, bytes, count, fmt, tidyPath } from "./model";
import type { Organize } from "./useOrganize";

// ================================================================ folders

interface Node {
  name: string;
  path: string;
  files: number;
  bytes: number;
  /** Every folder under it is there already. */
  exists: boolean;
  children: Node[];
}

function tree(rows: OrgFolder[]): Node[] {
  const root: Node = { name: "", path: "", files: 0, bytes: 0, exists: true, children: [] };
  for (const r of rows) {
    let at = root;
    const parts = r.dir.split("/");
    parts.forEach((name, i) => {
      const path = parts.slice(0, i + 1).join("/");
      let child = at.children.find((c) => c.name === name);
      if (!child) {
        child = { name, path, files: 0, bytes: 0, exists: true, children: [] };
        at.children.push(child);
      }
      child.files += r.files;
      child.bytes += r.bytes;
      child.exists &&= r.exists;
      at = child;
    });
  }
  const sort = (n: Node) => {
    // Years first, in order; Undated, Unsupported and Duplicates after them.
    n.children.sort((a, b) => {
      const ya = /^\d{4}$/.test(a.name);
      const yb = /^\d{4}$/.test(b.name);
      return ya !== yb ? (ya ? -1 : 1) : a.name.localeCompare(b.name, undefined, { numeric: true });
    });
    n.children.forEach(sort);
  };
  sort(root);
  return root.children;
}

export function FoldersTab({ g }: { g: Organize }) {
  const nodes = useMemo(() => tree(g.folders ?? []), [g.folders]);
  const [open, setOpen] = useState<Set<string>>(() => {
    const first = nodes.reduce<Node | undefined>((a, n) => (!a || n.files > a.files ? n : a), undefined);
    const second = first?.children.reduce<Node | undefined>((a, n) => (!a || n.files > a.files ? n : a), undefined);
    return new Set([first?.path, second?.path].filter(Boolean) as string[]);
  });
  const toggle = (k: string) =>
    setOpen((s) => {
      const n = new Set(s);
      if (n.has(k)) n.delete(k);
      else n.add(k);
      return n;
    });
  const hasExisting = !!g.detected && g.detected.kind !== "empty";

  if (!nodes.length) return <p className="og-files-more">Nothing to add, so no folders change.</p>;

  const render = (n: Node, depth: number): JSX.Element => {
    const canOpen = n.children.length > 0;
    const isOpen = open.has(n.path);
    return (
      <div key={n.path} role="treeitem" aria-expanded={canOpen ? isOpen : undefined} aria-level={depth + 1} aria-selected={false}>
        <button type="button" className={`og-tree-row${canOpen ? "" : " leaf"}`} style={{ paddingLeft: 8 + depth * 18 }} onClick={() => canOpen && toggle(n.path)} tabIndex={canOpen ? 0 : -1}>
          <Icon name="chevronRight" size={11} className={`og-tree-chev${canOpen ? "" : " leaf"}${isOpen ? " open" : ""}`} />
          <Icon name="folder" size={14} className="og-tree-folder" />
          <span className="og-tree-name">{n.name}</span>
          {hasExisting && !n.exists && <span className="og-new">new</span>}
          <span className="og-tree-spacer" />
          <span className="og-tree-count num">+{fmt(n.files)}</span>
          <span className="og-tree-size num">{bytes(n.bytes)}</span>
        </button>
        {isOpen && n.children.map((c) => render(c, depth + 1))}
      </div>
    );
  };
  return (
    <div className="og-tree" role="tree" aria-label="Folders">
      {nodes.map((n) => render(n, 0))}
    </div>
  );
}

// ================================================================ files

export type FileTab = OrgFileGroup;

const WHY: Partial<Record<OrgAfter, string>> = {
  excluded: "A type you left out",
  photosLibrary: "Inside a Photos library",
  cloud: "Only in iCloud",
  sidecarOff: "Sidecar file",
  unreadable: "Couldn't be read",
  junk: "System file",
  link: "Shortcut (link)",
};

const PAGE = 200;

export function FilesTab({ g, tab, setTab }: { g: Organize; tab: FileTab; setTab: (t: FileTab) => void }) {
  const s = g.summary!;
  const o = g.options;
  const destName = g.dest ? baseName(g.dest) : "the destination";
  const totals: Record<FileTab, number> = {
    undated: count(s.after, "undated"),
    copies: count(s.after, "copyOf") + count(s.after, "duplicates"),
    there: count(s.after, "alreadyThere"),
    unsupported: count(s.after, "unsupported"),
    left: (["excluded", "photosLibrary", "cloud", "sidecarOff", "unreadable", "junk", "link"] as OrgAfter[]).reduce((n, k) => n + count(s.after, k), 0),
  };
  const notes: Record<FileTab, string> = {
    undated: o.useModified
      ? "These have no camera date and no date in the name, nor a believable modified date."
      : `No camera date and no date in the name. They go to “${o.layout.undated}”, keeping their old folder path as a clue.`,
    copies:
      o.copies === "keepOne"
        ? "Exact copies of another file in these folders, matched by content. One is kept; these stay where they are."
        : o.copies === "setAside"
          ? `Exact copies of another file. These go to a “${o.layout.duplicates}” folder to check later.`
          : "Every copy is kept.",
    there: `Already in ${destName}, matched by content. Skipped, so running Organize twice never makes copies.`,
    unsupported: `Files Trove can't sort by date. They go to “${o.layout.unsupported}”, keeping their old folder path.`,
    left: "These stay where they are, for the reason shown.",
  };

  const [rows, setRows] = useState<OrgFileRow[] | null>(null);
  const [total, setTotal] = useState(0);
  const [loading, setLoading] = useState(false);
  useEffect(() => {
    if (g.runState === "running" || g.runState === "undoing") return;
    let live = true;
    setRows(null);
    organize
      .files(tab, 0, PAGE)
      .then((p) => {
        if (!live) return;
        setRows(p.rows);
        setTotal(p.total);
      })
      .catch(() => live && setRows([]));
    return () => {
      live = false;
    };
  }, [tab, g.planVersion, g.runState]);

  const more = () => {
    if (!rows) return;
    setLoading(true);
    organize
      .files(tab, rows.length, PAGE)
      .then((p) => setRows([...rows, ...p.rows]))
      .finally(() => setLoading(false));
  };

  return (
    <div className="og-files">
      <Segmented
        label="Files"
        value={tab}
        onChange={setTab}
        options={[
          { value: "undated", label: <>Undated <span className="og-seg-n num">{fmt(totals.undated)}</span></> },
          { value: "copies", label: <>Copies <span className="og-seg-n num">{fmt(totals.copies)}</span></> },
          { value: "there", label: <>Already There <span className="og-seg-n num">{fmt(totals.there)}</span></> },
          { value: "unsupported", label: <>Unsupported <span className="og-seg-n num">{fmt(totals.unsupported)}</span></> },
          { value: "left", label: <>Left Out <span className="og-seg-n num">{fmt(totals.left)}</span></> },
        ]}
      />
      <p className="og-files-note">{notes[tab]}</p>
      {rows === null ? (
        <p className="og-files-more">
          <span className="spinner sm" aria-hidden="true" /> Loading…
        </p>
      ) : rows.length === 0 ? (
        <p className="og-files-more">None.</p>
      ) : (
        <ul className="og-filelist">
          {rows.map((r) => (
            <li key={r.from} className="og-file">
              <Icon name="file" size={14} />
              <span className="og-file-name" title={r.from}>
                {baseName(r.from)}
              </span>
              <span className="og-file-from" title={detail(r, g.dest, g.sources)}>
                {detail(r, g.dest, g.sources)}
              </span>
              <span className="og-file-size num">{bytes(r.size)}</span>
              <button type="button" className="og-icon-btn" aria-label={`Show ${baseName(r.from)} in Finder`} title="Show in Finder" onClick={() => revealInFinder(r.from)}>
                <Icon name="reveal" size={12} />
              </button>
            </li>
          ))}
        </ul>
      )}
      {rows && total > rows.length && (
        <p className="og-files-more num">
          <button type="button" className="link-btn" onClick={more} disabled={loading}>
            Show {fmt(Math.min(PAGE, total - rows.length))} More
          </button>{" "}
          of {fmt(total - rows.length)} left
        </p>
      )}
    </div>
  );
}

function detail(r: OrgFileRow, dest: string | null, sources: string[]): string {
  // A path as the user knows it: inside the library, or "<source>/<path in it>".
  const short = (p: string) => {
    if (dest && p.startsWith(dest + "/")) return p.slice(dest.length + 1);
    if (sources.includes(p)) return baseName(p);
    const src = sources.find((s) => p.startsWith(s + "/"));
    return src ? `${baseName(src)}/${p.slice(src.length + 1)}` : tidyPath(p);
  };
  const dir = (p: string) => p.slice(0, p.lastIndexOf("/"));
  if (r.why === "copyOf" && r.of) return `Same as ${short(r.of)}`;
  if (r.why === "alreadyThere" && r.to) return `Already at ${short(r.to)}`;
  if (r.to) return `${short(dir(r.from))} → ${short(dir(r.to))}`;
  return `${WHY[r.why] ?? r.why} · ${short(dir(r.from))}`;
}

// ================================================================ library file

export function LibraryFileTab({ g }: { g: Organize }) {
  const [version, setVersion] = useState("");
  useEffect(() => {
    getVersion().then(setVersion).catch(() => {});
  }, []);
  const before: OrgManifest | null = g.detected?.kind === "trove" ? g.detected.manifest : null;
  const s = g.summary;
  const next: OrgManifest = {
    app: "Trove",
    appVersion: version || before?.appVersion || "",
    format: before?.format ?? 1,
    created: before?.created ?? "(this run)",
    layout: g.options.layout,
    runs: [
      ...(before?.runs ?? []),
      ...(s && s.write.files
        ? [
            {
              id: "(this run)",
              date: "(this run)",
              appVersion: version,
              mode: g.options.mode,
              sources: g.sources,
              added: s.write.files,
              skipped: count(s.after, "alreadyThere") + count(s.after, "copyOf"),
              undated: count(s.after, "undated"),
            },
          ]
        : []),
    ],
  };
  const old = before ? JSON.stringify(before, null, 2).split("\n") : [];
  const lines = JSON.stringify(next, null, 2).split("\n");
  const done = g.runState === "done";
  return (
    <div className="og-manifest">
      <p className="og-files-note">
        Trove keeps one small file at the top of the destination, <code>.trove-organize.json</code>. It records the layout, the Trove version and every run, so next time Trove adds to this folder the same way, even on another Mac. Delete it and Trove reads the layout from the folder names instead. An older Trove that finds a newer file asks you to update rather than guess.
      </p>
      <div className="og-manifest-head">
        <Icon name="file" size={14} />
        <span className="og-ellipsis">{g.dest ? tidyPath(g.dest) : ""}/.trove-organize.json</span>
        <span className="og-dim">{done ? "updated" : before ? "will be updated" : "will be created"}</span>
      </div>
      <pre className="og-pre" aria-label="Library file contents">
        {lines.map((line, i) => (
          <span key={i} className={before && !old.includes(line) ? "add" : undefined}>
            {line}
          </span>
        ))}
      </pre>
      <p className="og-files-note">
        Each run also writes an undo log to <code>.trove/runs/</code>, one line per file with where it came from. Undo uses it to put every file back, even weeks later. While a run is going, Trove locks the folder so two Macs can't organize into it at once.
      </p>
    </div>
  );
}
