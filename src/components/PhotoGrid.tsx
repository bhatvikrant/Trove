import {
  forwardRef,
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import type { Asset } from "../types";
import { AssetThumb } from "./AssetThumb";
import { ContextMenu, type ContextMenuItem } from "./ContextMenu";
import { Icon } from "./Icons";

const MONTHS = [
  "January", "February", "March", "April", "May", "June",
  "July", "August", "September", "October", "November", "December",
];

/** Gap between tiles — tight, so the grid reads as one surface of photos. */
const GAP = 2;
const HEADER_H = 56;
const CAPTION_H = 40;

export type Sectioning = "month" | "none";

/** Actions the grid offers on its selection; the app decides what they do. */
export interface GridActions {
  onOpen: (asset: Asset, from: DOMRect | null) => void;
  onDelete: (assets: Asset[]) => void;
  onToggleFavorite: (assets: Asset[], favorite: boolean) => void;
  onReveal: (asset: Asset) => void;
  onCopyPath: (asset: Asset) => void;
  onRename: (asset: Asset) => void;
}

export interface PhotoGridHandle {
  /** Scroll so the section for `YYYY-M` sits at the top. */
  scrollToMonth: (year: number, month: number) => void;
  /** Scroll an asset into view (after the viewer closes on a different one). */
  revealAsset: (id: number) => void;
  focus: () => void;
}

type Row =
  | { type: "header"; key: string; year: number; month: number; count: number }
  | { type: "tiles"; key: string; start: number; end: number };

interface Props extends GridActions {
  assets: Asset[];
  /** Target tile edge in CSS px; the grid stretches tiles to fill the width. */
  tileSize: number;
  sectioning: Sectioning;
  /** Optional caption under each tile (search snippets). */
  caption?: (a: Asset) => ReactNode;
  /** Extra context-menu items for a selection, appended after the defaults. */
  extraMenu?: (selected: Asset[]) => ContextMenuItem[];
  /** Reports selection changes up, for the toolbar's count. */
  onSelectionChange?: (ids: Set<number>) => void;
  /** Hide destructive actions (e.g. a read-only view). */
  readOnly?: boolean;
}

function monthKey(a: Asset) {
  return `${a.year}-${a.month}`;
}

export const PhotoGrid = forwardRef<PhotoGridHandle, Props>(function PhotoGrid(
  {
    assets,
    tileSize,
    sectioning,
    caption,
    extraMenu,
    onSelectionChange,
    readOnly,
    onOpen,
    onDelete,
    onToggleFavorite,
    onReveal,
    onCopyPath,
    onRename,
  },
  ref
) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  // Index of the keyboard cursor, and the anchor shift-click extends from.
  const [cursor, setCursor] = useState<number | null>(null);
  const anchorRef = useRef<number | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);

  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setWidth(el.clientWidth));
    ro.observe(el);
    setWidth(el.clientWidth);
    return () => ro.disconnect();
  }, []);

  // Selection only refers to assets still in view.
  useEffect(() => {
    setSelected((cur) => {
      if (cur.size === 0) return cur;
      const ids = new Set(assets.map((a) => a.id));
      const next = new Set([...cur].filter((id) => ids.has(id)));
      return next.size === cur.size ? cur : next;
    });
    setCursor((c) => (c !== null && c >= assets.length ? null : c));
  }, [assets]);

  useEffect(() => onSelectionChange?.(selected), [selected, onSelectionChange]);

  const inner = Math.max(0, width - 2 * GAP);
  const cols = Math.max(1, Math.floor((inner + GAP) / (tileSize + GAP)));
  const tile = cols > 0 ? (inner - GAP * (cols - 1)) / cols : tileSize;
  const thumbPx = tile * (window.devicePixelRatio || 1) > 300 ? 512 : 256;

  const rows: Row[] = useMemo(() => {
    const out: Row[] = [];
    const pushTiles = (from: number, to: number) => {
      for (let i = from; i < to; i += cols) {
        out.push({ type: "tiles", key: `t${i}`, start: i, end: Math.min(i + cols, to) });
      }
    };
    if (sectioning === "none") {
      pushTiles(0, assets.length);
      return out;
    }
    let i = 0;
    while (i < assets.length) {
      const k = monthKey(assets[i]);
      let j = i;
      while (j < assets.length && monthKey(assets[j]) === k) j++;
      out.push({
        type: "header",
        key: `h${k}`,
        year: assets[i].year,
        month: assets[i].month,
        count: j - i,
      });
      pushTiles(i, j);
      i = j;
    }
    return out;
  }, [assets, cols, sectioning]);

  // Row index of each asset, for keyboard scrolling.
  const rowOf = useMemo(() => {
    const m = new Map<number, number>();
    rows.forEach((r, ri) => {
      if (r.type === "tiles") for (let i = r.start; i < r.end; i++) m.set(i, ri);
    });
    return m;
  }, [rows]);

  const rowH = tile + GAP + (caption ? CAPTION_H : 0);
  const virt = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: (i) => (rows[i].type === "header" ? HEADER_H : rowH),
    overscan: 4,
  });
  // Tile size changes (zoom, resize) change every row's height.
  useEffect(() => virt.measure(), [rowH, virt]);

  useImperativeHandle(
    ref,
    () => ({
      scrollToMonth: (year, month) => {
        const i = rows.findIndex(
          (r) => r.type === "header" && r.year === year && r.month === month
        );
        if (i >= 0) virt.scrollToIndex(i, { align: "start" });
      },
      revealAsset: (id) => {
        const idx = assets.findIndex((a) => a.id === id);
        const ri = rowOf.get(idx);
        if (ri !== undefined) virt.scrollToIndex(ri, { align: "auto" });
        if (idx >= 0) {
          setCursor(idx);
          setSelected(new Set([id]));
          anchorRef.current = idx;
        }
      },
      focus: () => scrollRef.current?.focus({ preventScroll: true }),
    }),
    [rows, rowOf, assets, virt]
  );

  const selectedAssets = useCallback(
    () => assets.filter((a) => selected.has(a.id)),
    [assets, selected]
  );

  const moveCursor = (to: number, extend: boolean) => {
    const n = assets.length;
    if (n === 0) return;
    const i = Math.max(0, Math.min(n - 1, to));
    setCursor(i);
    if (extend && anchorRef.current !== null) {
      const [a, b] = [anchorRef.current, i].sort((x, y) => x - y);
      setSelected(new Set(assets.slice(a, b + 1).map((x) => x.id)));
    } else {
      anchorRef.current = i;
      setSelected(new Set([assets[i].id]));
    }
    const ri = rowOf.get(i);
    if (ri !== undefined) virt.scrollToIndex(ri, { align: "auto" });
  };

  const tileRect = (id: number) =>
    scrollRef.current
      ?.querySelector<HTMLElement>(`[data-id="${id}"]`)
      ?.getBoundingClientRect() ?? null;

  const onKeyDown = (e: React.KeyboardEvent) => {
    if ((e.target as HTMLElement).tagName === "INPUT") return;
    const n = assets.length;
    if (n === 0) return;
    const cur = cursor ?? -1;
    const mod = e.metaKey || e.ctrlKey;
    switch (e.key) {
      case "ArrowRight":
        e.preventDefault();
        moveCursor(cur < 0 ? 0 : cur + 1, e.shiftKey);
        break;
      case "ArrowLeft":
        e.preventDefault();
        moveCursor(cur < 0 ? 0 : cur - 1, e.shiftKey);
        break;
      case "ArrowDown":
        e.preventDefault();
        moveCursor(cur < 0 ? 0 : cur + cols, e.shiftKey);
        break;
      case "ArrowUp":
        e.preventDefault();
        moveCursor(cur < 0 ? 0 : cur - cols, e.shiftKey);
        break;
      case "Home":
        e.preventDefault();
        moveCursor(0, e.shiftKey);
        break;
      case "End":
        e.preventDefault();
        moveCursor(n - 1, e.shiftKey);
        break;
      case "Enter":
      case " ":
        if (cur >= 0) {
          e.preventDefault();
          // Keyboard opens skip the zoom: they repeat too often to animate.
          onOpen(assets[cur], null);
        }
        break;
      case "Escape":
        if (selected.size) {
          e.preventDefault();
          setSelected(new Set());
        }
        break;
      case "Backspace":
      case "Delete":
        if (!readOnly && selected.size) {
          e.preventDefault();
          onDelete(selectedAssets());
        }
        break;
      case "a":
        if (mod) {
          e.preventDefault();
          setSelected(new Set(assets.map((a) => a.id)));
        }
        break;
      case ".":
        // Photos' shortcut for favouriting the selection.
        if (!readOnly && selected.size) {
          e.preventDefault();
          const sel = selectedAssets();
          onToggleFavorite(sel, !sel.every((a) => a.favorite));
        }
        break;
    }
  };

  const onTileClick = (e: React.MouseEvent, index: number) => {
    const a = assets[index];
    setCursor(index);
    if (e.shiftKey && anchorRef.current !== null) {
      const [lo, hi] = [anchorRef.current, index].sort((x, y) => x - y);
      const range = assets.slice(lo, hi + 1).map((x) => x.id);
      setSelected((cur) => new Set([...(e.metaKey ? cur : []), ...range]));
      return;
    }
    anchorRef.current = index;
    if (e.metaKey || e.ctrlKey) {
      setSelected((cur) => {
        const n = new Set(cur);
        if (n.has(a.id)) n.delete(a.id);
        else n.add(a.id);
        return n;
      });
    } else {
      setSelected(new Set([a.id]));
    }
  };

  const onTileContext = (e: React.MouseEvent, index: number) => {
    e.preventDefault();
    const a = assets[index];
    if (!selected.has(a.id)) {
      setSelected(new Set([a.id]));
      anchorRef.current = index;
      setCursor(index);
    }
    setMenu({ x: e.clientX, y: e.clientY });
  };

  const menuItems = (): ContextMenuItem[] => {
    const sel = selectedAssets();
    if (sel.length === 0) return [];
    const one = sel.length === 1 ? sel[0] : null;
    const allFav = sel.every((a) => a.favorite);
    const noun = sel.length === 1 ? "Item" : `${sel.length.toLocaleString()} Items`;
    const items: ContextMenuItem[] = [];
    if (one) items.push({ label: "Open", onClick: () => onOpen(one, tileRect(one.id)) });
    if (!readOnly) {
      items.push({
        label: allFav ? "Remove from Favourites" : "Add to Favourites",
        onClick: () => onToggleFavorite(sel, !allFav),
      });
    }
    if (one) {
      items.push(
        { label: "Show in Finder", onClick: () => onReveal(one), separator: true },
        { label: "Copy Path", onClick: () => onCopyPath(one) }
      );
      if (!readOnly) items.push({ label: "Rename…", onClick: () => onRename(one) });
    }
    items.push(...(extraMenu?.(sel) ?? []));
    if (!readOnly) {
      items.push({
        label: `Delete ${noun}`,
        onClick: () => onDelete(sel),
        danger: true,
        separator: true,
      });
    }
    return items;
  };

  return (
    <div
      className="grid-scroll"
      ref={scrollRef}
      tabIndex={0}
      role="grid"
      aria-label="Photos"
      aria-multiselectable="true"
      onKeyDown={onKeyDown}
      onMouseDown={(e) => {
        // Clicking empty space clears the selection, like Finder and Photos.
        if (e.target === e.currentTarget || (e.target as HTMLElement).classList.contains("grid-row")) {
          setSelected(new Set());
        }
      }}
    >
      <div className="grid-inner" style={{ height: virt.getTotalSize() }}>
        {virt.getVirtualItems().map((vr) => {
          const row = rows[vr.index];
          if (row.type === "header") {
            return (
              <div
                key={row.key}
                className="grid-header"
                style={{ transform: `translateY(${vr.start}px)`, height: HEADER_H }}
              >
                <h3>
                  {MONTHS[row.month - 1]} <span className="grid-header-year">{row.year}</span>
                </h3>
                <span className="grid-header-count">{row.count.toLocaleString()}</span>
              </div>
            );
          }
          return (
            <div
              key={row.key}
              className="grid-row"
              role="row"
              style={{
                transform: `translateY(${vr.start}px)`,
                height: rowH,
                gridTemplateColumns: `repeat(${cols}, ${tile}px)`,
                gap: GAP,
                paddingInline: GAP,
              }}
            >
              {assets.slice(row.start, row.end).map((a, k) => {
                const index = row.start + k;
                const isSel = selected.has(a.id);
                return (
                  <div key={a.id} className="tile-cell" role="gridcell">
                    <button
                      data-id={a.id}
                      className={`tile${isSel ? " sel" : ""}${cursor === index ? " cursor" : ""}`}
                      style={{ width: tile, height: tile }}
                      tabIndex={-1}
                      aria-selected={isSel}
                      aria-label={a.name}
                      title={a.name}
                      onClick={(e) => onTileClick(e, index)}
                      onDoubleClick={(e) =>
                        onOpen(a, (e.currentTarget as HTMLElement).getBoundingClientRect())
                      }
                      onContextMenu={(e) => onTileContext(e, index)}
                    >
                      <AssetThumb path={a.path} kind={a.kind} size={thumbPx} />
                      {(a.kind === "audio" || a.kind === "pdf" || a.kind === "other") && (
                        <span className="tile-name">{a.name}</span>
                      )}
                      {(a.favorite || a.kind === "video") && (
                        <span className="tile-badges" aria-hidden="true">
                          {a.favorite && <Icon name="heartFill" size={13} />}
                          {a.kind === "video" && <Icon name="video" size={14} />}
                        </span>
                      )}
                    </button>
                    {caption && <div className="tile-caption">{caption(a)}</div>}
                  </div>
                );
              })}
            </div>
          );
        })}
      </div>

      {menu && (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          items={menuItems()}
          onClose={() => setMenu(null)}
        />
      )}
    </div>
  );
});
