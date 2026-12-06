import { useEffect, useRef } from "react";
import type { DeletedItem } from "../types";
import { AssetThumb } from "./AssetThumb";
import { Icon } from "./Icons";

/**
 * Recently Deleted: what Trove took out of the folder in the last 30 days.
 * Click to select (⌘ / ⇧ to add), then Recover or Delete from the toolbar.
 */
export function DeletedView({
  items,
  selected,
  onSelect,
  onRecover,
}: {
  items: DeletedItem[] | null;
  selected: Set<number>;
  onSelect: (ids: Set<number>) => void;
  onRecover: (ids: number[]) => void;
}) {
  const anchor = useRef<number | null>(null);
  useEffect(() => {
    anchor.current = null;
  }, [items]);

  if (!items) {
    return (
      <div className="empty">
        <span className="spinner" />
      </div>
    );
  }
  if (items.length === 0) {
    return (
      <div className="empty">
        <Icon name="trash" size={40} className="empty-icon" />
        <h2>No recently deleted items</h2>
        <p>
          Deleted photos and videos wait here for 30 days, then move to the
          macOS Trash.
        </p>
      </div>
    );
  }

  const click = (e: React.MouseEvent, i: number) => {
    const id = items[i].id;
    if (e.shiftKey && anchor.current !== null) {
      const [lo, hi] = [anchor.current, i].sort((a, b) => a - b);
      onSelect(new Set(items.slice(lo, hi + 1).map((x) => x.id)));
      return;
    }
    anchor.current = i;
    if (e.metaKey || e.ctrlKey) {
      const n = new Set(selected);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      onSelect(n);
    } else {
      onSelect(new Set([id]));
    }
  };

  return (
    <div
      className="deleted-scroll"
      tabIndex={0}
      onMouseDown={(e) => e.target === e.currentTarget && onSelect(new Set())}
      onKeyDown={(e) => {
        if ((e.metaKey || e.ctrlKey) && e.key === "a") {
          e.preventDefault();
          onSelect(new Set(items.map((x) => x.id)));
        } else if (e.key === "Escape") {
          onSelect(new Set());
        }
      }}
    >
      <p className="deleted-note">
        Items show the days left before they move to the macOS Trash.
      </p>
      <div className="deleted-grid">
        {items.map((d, i) => (
          <button
            key={d.id}
            className={`tile${selected.has(d.id) ? " sel" : ""}`}
            title={`${d.name}\nFrom ${d.origPath}`}
            aria-pressed={selected.has(d.id)}
            onClick={(e) => click(e, i)}
            onDoubleClick={() => onRecover([d.id])}
          >
            <AssetThumb path={d.binPath} kind={d.kind} size={256} lazy />
            <span className="tile-days num">
              {d.daysLeft} {d.daysLeft === 1 ? "day" : "days"}
            </span>
          </button>
        ))}
      </div>
    </div>
  );
}
