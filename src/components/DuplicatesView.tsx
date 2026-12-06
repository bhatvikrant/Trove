import { useEffect, useState } from "react";
import type { Asset, DuplicateGroup } from "../types";
import { AssetThumb } from "./AssetThumb";
import { Icon } from "./Icons";

function humanSize(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let v = bytes;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(v >= 10 || i === 0 ? 0 : 1)} ${units[i]}`;
}

const groupKey = (g: DuplicateGroup) => g.assets.map((a) => a.id).join("-");

/**
 * Exact copies and near-identical shots. Each group keeps one file — the best
 * by default (a favourite, else the largest) — and the rest go to Recently
 * Deleted, so a wrong call is a click away from undone.
 */
export function DuplicatesView({
  groups,
  onKeep,
  onOpen,
}: {
  groups: DuplicateGroup[] | null;
  /** Keep `keep`, delete the others in its group. */
  onKeep: (keep: Asset, discard: Asset[]) => void;
  onOpen: (asset: Asset, from: DOMRect, siblings: Asset[]) => void;
}) {
  // Which asset each group keeps, by group key. Defaults to the first (best).
  const [keepers, setKeepers] = useState<Record<string, number>>({});
  useEffect(() => setKeepers({}), [groups]);

  if (!groups) {
    return (
      <div className="empty">
        <span className="spinner" />
        <p>Looking for duplicates…</p>
        <p className="empty-sub">Comparing files of the same size, then the photos themselves.</p>
      </div>
    );
  }
  if (groups.length === 0) {
    return (
      <div className="empty">
        <Icon name="duplicates" size={40} className="empty-icon" />
        <h2>No duplicates</h2>
        <p>Nothing in this folder is a copy of something else.</p>
      </div>
    );
  }

  return (
    <div className="dup-scroll">
      {groups.map((g) => {
        const key = groupKey(g);
        const keepId = keepers[key] ?? g.assets[0].id;
        const keep = g.assets.find((a) => a.id === keepId) ?? g.assets[0];
        const discard = g.assets.filter((a) => a.id !== keep.id);
        const saves = discard.reduce((n, a) => n + a.size, 0);
        return (
          <section key={key} className="dup-group">
            <header className="dup-head">
              <div>
                <h3>{g.kind === "exact" ? "Exact copies" : "Similar photos"}</h3>
                <span className="dup-sub">
                  {g.assets.length} items · keeping one frees {humanSize(saves)}
                </span>
              </div>
              <button className="btn" onClick={() => onKeep(keep, discard)}>
                Keep 1, Delete {discard.length}
              </button>
            </header>
            <div className="dup-row">
              {g.assets.map((a) => (
                <button
                  key={a.id}
                  className={`dup-tile${a.id === keep.id ? " keep" : ""}`}
                  title={`${a.name}\nClick to keep this one · double-click to open`}
                  aria-pressed={a.id === keep.id}
                  onClick={() => setKeepers((k) => ({ ...k, [key]: a.id }))}
                  onDoubleClick={(e) =>
                    onOpen(a, e.currentTarget.getBoundingClientRect(), g.assets)
                  }
                >
                  <AssetThumb path={a.path} kind={a.kind} size={256} lazy />
                  {a.id === keep.id && <span className="dup-keep">Keep</span>}
                  <span className="dup-meta">
                    <span className="dup-name">{a.name}</span>
                    <span className="num">{humanSize(a.size)}</span>
                  </span>
                </button>
              ))}
            </div>
          </section>
        );
      })}
    </div>
  );
}
