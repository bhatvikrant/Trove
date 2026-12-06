import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { assetUrl, getPreview } from "../api";
import type { Asset } from "../types";
import { Icon } from "./Icons";
import { ZoomableImage } from "./ZoomableImage";

function humanSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = bytes / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(v >= 10 || i === 0 ? 0 : 1)} ${units[i]}`;
}

const fmtDay = (unix: number) =>
  new Date(unix * 1000).toLocaleDateString(undefined, {
    weekday: "long",
    day: "numeric",
    month: "long",
    year: "numeric",
  });
const fmtTime = (unix: number) =>
  new Date(unix * 1000).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });

// Resolved preview URLs by source path, and warm (decoded) <img> elements kept
// alive so stepping to a neighbour paints instantly from cache.
const previewUrlCache = new Map<string, string>();
const warmImages = new Map<string, HTMLImageElement>();

function warmImage(url: string) {
  if (warmImages.has(url)) return;
  const im = new Image();
  im.decoding = "async";
  im.src = url;
  im.decode?.().catch(() => {});
  warmImages.set(url, im);
  if (warmImages.size > 12) {
    const oldest = warmImages.keys().next().value as string | undefined;
    if (oldest) warmImages.delete(oldest);
  }
}

async function resolvePreview(asset: Asset): Promise<string> {
  const cached = previewUrlCache.get(asset.path);
  if (cached) return cached;
  const url = (await getPreview(asset.path)) ?? assetUrl(asset.path);
  previewUrlCache.set(asset.path, url);
  return url;
}

function prefetch(asset: Asset | null) {
  if (!asset || asset.kind !== "image") return;
  resolvePreview(asset).then(warmImage).catch(() => {});
}

const reducedMotion = () =>
  window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;

interface Props {
  asset: Asset;
  position: { index: number; total: number } | null;
  prevAsset: Asset | null;
  nextAsset: Asset | null;
  /** Where the asset's tile was, to zoom out of it. Null skips the zoom. */
  from: DOMRect | null;
  /** Open with the name field already editing (context menu ▸ Rename…). */
  startRenaming?: boolean;
  /** Extra line in the info panel — e.g. the text a search matched. */
  note?: React.ReactNode;
  onNavigate: (delta: number) => void;
  onClose: () => void;
  onRename: (asset: Asset, newName: string) => void;
  onDelete: (asset: Asset) => void;
  onToggleFavorite: (asset: Asset) => void;
  onReveal: (asset: Asset) => void;
  onCopyPath: (asset: Asset) => void;
}

const INFO_KEY = "trove.viewer.info";

export function Viewer({
  asset,
  position,
  prevAsset,
  nextAsset,
  from,
  startRenaming,
  note,
  onNavigate,
  onClose,
  onRename,
  onDelete,
  onToggleFavorite,
  onReveal,
  onCopyPath,
}: Props) {
  const rootRef = useRef<HTMLDivElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const [info, setInfo] = useState(() => localStorage.getItem(INFO_KEY) === "1" || !!startRenaming);
  const [renaming, setRenaming] = useState(!!startRenaming);
  const [nameValue, setNameValue] = useState(asset.name);
  const skipBlur = useRef(false);
  const canCycle = !!position && position.total > 1;

  useEffect(() => {
    localStorage.setItem(INFO_KEY, info ? "1" : "0");
  }, [info]);

  // A new asset cancels any half-typed rename.
  const firstId = useRef(asset.id);
  useEffect(() => {
    if (asset.id === firstId.current) return;
    setRenaming(false);
    setNameValue(asset.name);
  }, [asset.id, asset.name]);

  useEffect(() => {
    rootRef.current?.focus({ preventScroll: true });
  }, []);

  // Zoom out of the tile it was opened from: the stage starts sized and placed
  // over the tile and settles to fill. One entrance, then out of the way.
  useLayoutEffect(() => {
    const el = stageRef.current;
    if (!el || !from || reducedMotion()) return;
    const to = el.getBoundingClientRect();
    if (!to.width || !to.height) return;
    const s = Math.max(from.width / to.width, from.height / to.height);
    const dx = from.left + from.width / 2 - (to.left + to.width / 2);
    const dy = from.top + from.height / 2 - (to.top + to.height / 2);
    el.animate(
      [
        { transform: `translate(${dx}px, ${dy}px) scale(${s})`, opacity: 0.4 },
        { transform: "none", opacity: 1 },
      ],
      { duration: 280, easing: "cubic-bezier(0.19, 1, 0.22, 1)" }
    );
    // Only for the asset it opened on; stepping is instant.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const [imgUrl, setImgUrl] = useState<string | null>(
    () => previewUrlCache.get(asset.path) ?? null
  );
  const originalUrl = useMemo(() => assetUrl(asset.path), [asset.path]);

  useEffect(() => {
    if (asset.kind !== "image") {
      setImgUrl(null);
      return;
    }
    const cached = previewUrlCache.get(asset.path);
    if (cached) {
      setImgUrl(cached);
      return;
    }
    let alive = true;
    setImgUrl(null);
    resolvePreview(asset).then((url) => {
      warmImage(url);
      if (alive) setImgUrl(url);
    });
    return () => {
      alive = false;
    };
  }, [asset]);

  useEffect(() => {
    prefetch(prevAsset);
    prefetch(nextAsset);
  }, [prevAsset, nextAsset]);

  const commitRename = () => {
    onRename(asset, nameValue);
    setRenaming(false);
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    const tag = (e.target as HTMLElement).tagName;
    if (tag === "INPUT") return;
    if (tag === "VIDEO" || tag === "AUDIO") {
      if (e.key !== "Escape") return; // let media controls have the arrows
    }
    const mod = e.metaKey || e.ctrlKey;
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
      e.preventDefault();
      onNavigate(-1);
    } else if (e.key === "ArrowRight" || e.key === "ArrowDown") {
      e.preventDefault();
      onNavigate(1);
    } else if (e.key === "i" && mod) {
      e.preventDefault();
      setInfo((v) => !v);
    } else if (e.key === ".") {
      e.preventDefault();
      onToggleFavorite(asset);
    } else if (e.key === "Backspace" || e.key === "Delete") {
      e.preventDefault();
      onDelete(asset);
    }
  };

  return (
    <div className="viewer" ref={rootRef} tabIndex={-1} onKeyDown={onKeyDown}>
      <header className="viewer-bar" data-tauri-drag-region>
        <button className="tb-btn" onClick={onClose} title="Back (Esc)" aria-label="Back">
          <Icon name="chevronLeft" size={18} />
        </button>
        <div className="viewer-title" data-tauri-drag-region>
          <span className="viewer-day">{fmtDay(asset.captureTs)}</span>
          <span className="viewer-time">
            {fmtTime(asset.captureTs)}
            {position && canCycle && (
              <span className="viewer-pos">
                {" · "}
                {(position.index + 1).toLocaleString()} of {position.total.toLocaleString()}
              </span>
            )}
          </span>
        </div>
        <div className="tb-spacer" data-tauri-drag-region />
        <button
          className={`tb-btn${asset.favorite ? " fav" : ""}`}
          onClick={() => onToggleFavorite(asset)}
          title={asset.favorite ? "Remove from Favourites (.)" : "Add to Favourites (.)"}
          aria-label={asset.favorite ? "Remove from Favourites" : "Add to Favourites"}
          aria-pressed={asset.favorite}
        >
          <Icon name={asset.favorite ? "heartFill" : "heart"} size={18} />
        </button>
        <button
          className={`tb-btn${info ? " on" : ""}`}
          onClick={() => setInfo((v) => !v)}
          title="Info (⌘I)"
          aria-label="Info"
          aria-pressed={info}
        >
          <Icon name="info" size={18} />
        </button>
        <button
          className="tb-btn"
          onClick={() => onReveal(asset)}
          title="Show in Finder"
          aria-label="Show in Finder"
        >
          <Icon name="reveal" size={18} />
        </button>
        <button
          className="tb-btn"
          onClick={() => onDelete(asset)}
          title="Delete (⌫)"
          aria-label="Delete"
        >
          <Icon name="trash" size={18} />
        </button>
      </header>

      <div className="viewer-body">
        <div className="viewer-stage">
          {canCycle && (
            <>
              <button
                className="viewer-nav left"
                onClick={() => onNavigate(-1)}
                title="Previous (←)"
                aria-label="Previous"
              >
                <Icon name="chevronLeft" size={20} />
              </button>
              <button
                className="viewer-nav right"
                onClick={() => onNavigate(1)}
                title="Next (→)"
                aria-label="Next"
              >
                <Icon name="chevronRight" size={20} />
              </button>
            </>
          )}
          <div className="viewer-media" ref={stageRef} key={asset.id === firstId.current ? "first" : asset.id}>
            {asset.kind === "image" &&
              (imgUrl ? (
                <ZoomableImage src={imgUrl} alt={asset.name} />
              ) : (
                <span className="spinner" aria-label="Loading" />
              ))}
            {asset.kind === "video" && (
              <video src={originalUrl} controls preload="metadata" />
            )}
            {asset.kind === "audio" && (
              <div className="viewer-file">
                <Icon name="audio" size={48} />
                <span className="viewer-file-name">{asset.name}</span>
                <audio src={originalUrl} controls />
              </div>
            )}
            {asset.kind === "pdf" && (
              <iframe className="viewer-pdf" src={originalUrl} title={asset.name} />
            )}
            {asset.kind === "other" && (
              <div className="viewer-file">
                <Icon name="folder" size={48} />
                <span className="viewer-file-name">{asset.name}</span>
                <span className="viewer-file-hint">No preview for this kind of file.</span>
              </div>
            )}
          </div>
        </div>

        {info && (
          <aside className="viewer-info" aria-label="Info">
            {renaming ? (
              <input
                className="field viewer-rename"
                value={nameValue}
                autoFocus
                spellCheck={false}
                aria-label="File name"
                onFocus={(e) => {
                  // Select the stem, not the extension — the part you'd change.
                  const dot = e.currentTarget.value.lastIndexOf(".");
                  e.currentTarget.setSelectionRange(0, dot > 0 ? dot : e.currentTarget.value.length);
                }}
                onChange={(e) => setNameValue(e.target.value)}
                onKeyDown={(e) => {
                  e.stopPropagation();
                  if (e.key === "Enter") {
                    skipBlur.current = true;
                    commitRename();
                  } else if (e.key === "Escape") {
                    skipBlur.current = true;
                    setNameValue(asset.name);
                    setRenaming(false);
                  }
                }}
                onBlur={() => {
                  if (skipBlur.current) {
                    skipBlur.current = false;
                    return;
                  }
                  commitRename();
                }}
              />
            ) : (
              <button
                className="viewer-name"
                title="Rename"
                onClick={() => {
                  setNameValue(asset.name);
                  setRenaming(true);
                }}
              >
                {asset.name}
              </button>
            )}
            <dl className="viewer-meta">
              <dt>Captured</dt>
              <dd>
                {fmtDay(asset.captureTs)}, {fmtTime(asset.captureTs)}
              </dd>
              <dt>Size</dt>
              <dd className="num">{humanSize(asset.size)}</dd>
              {asset.ext && (
                <>
                  <dt>Format</dt>
                  <dd>{asset.ext.toUpperCase()}</dd>
                </>
              )}
              <dt>Location</dt>
              <dd className="viewer-path">
                <span title={asset.path}>{asset.path}</span>
                <button className="link-btn" onClick={() => onCopyPath(asset)}>
                  Copy
                </button>
              </dd>
              {note && (
                <>
                  <dt>Matched text</dt>
                  <dd>{note}</dd>
                </>
              )}
            </dl>
          </aside>
        )}
      </div>
    </div>
  );
}
