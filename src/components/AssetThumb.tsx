import { useEffect, useRef, useState } from "react";
import { assetThumbKey, peekThumb, requestAssetThumb } from "../thumbQueue";
import type { Kind } from "../types";
import { Icon, type IconName } from "./Icons";

const FALLBACK: Record<Kind, IconName> = {
  image: "photo",
  video: "video",
  audio: "audio",
  pdf: "pdf",
  other: "folder",
};

/**
 * A cover-cropped thumbnail for a file. Generation is queued (see thumbQueue)
 * so a fast scroll can't stampede the machine; a tile that scrolls away before
 * its turn takes itself back out of the queue.
 */
export function AssetThumb({
  path,
  kind,
  size = 256,
  className,
  lazy = false,
}: {
  path: string;
  kind: Kind;
  /** Requested long edge in device pixels: 256 for small tiles, 512 for big. */
  size?: number;
  className?: string;
  /** Wait until near the viewport before asking for the thumbnail. For long
   *  lists that aren't virtualised; the grid already mounts only what's near. */
  lazy?: boolean;
}) {
  const key = assetThumbKey(path, size);
  const [url, setUrl] = useState<string | null>(() => peekThumb(key) ?? null);
  // "Still loading" vs "resolved, no thumbnail", so the kind glyph doesn't
  // flash for a frame before the image paints.
  const [resolved, setResolved] = useState(() => peekThumb(key) !== undefined);
  const [failed, setFailed] = useState(false);
  // Only thumbnails generated while you watch fade in. Cached ones paint at
  // once, so switching views or scrolling back doesn't make tiles shimmer.
  const [fade, setFade] = useState(() => peekThumb(key) === undefined);
  const [loaded, setLoaded] = useState(false);

  // Ask for a thumbnail only once the tile is near the viewport. The queue
  // serves the newest request first, so in a long, non-virtualised list
  // (Duplicates, Recently Deleted) eager requests would make the tiles at the
  // bottom generate before the ones you're looking at.
  const ref = useRef<HTMLSpanElement>(null);
  const [near, setNear] = useState(!lazy);
  useEffect(() => {
    const el = ref.current;
    if (!el || near) return;
    const io = new IntersectionObserver(
      (es) => es.some((e) => e.isIntersecting) && setNear(true),
      { rootMargin: "600px" }
    );
    io.observe(el);
    return () => io.disconnect();
  }, [near]);

  useEffect(() => {
    const hit = peekThumb(key);
    setFailed(false);
    if (hit !== undefined) {
      setUrl(hit);
      setResolved(true);
      setFade(false);
      return;
    }
    setUrl(null);
    setResolved(false);
    setLoaded(false);
    setFade(true);
    if (!near) return;
    return requestAssetThumb(path, size, (u) => {
      setUrl(u);
      setResolved(true);
    });
  }, [key, near]); // eslint-disable-line react-hooks/exhaustive-deps

  return (
    <span ref={ref} className={`thumb${className ? ` ${className}` : ""}`}>
      {url && !failed ? (
        <img
          src={url}
          alt=""
          draggable={false}
          decoding="async"
          className={fade ? (loaded ? "in" : "pending") : undefined}
          onLoad={() => setLoaded(true)}
          onError={() => setFailed(true)}
        />
      ) : resolved ? (
        <span className="thumb-glyph">
          <Icon name={FALLBACK[kind]} size={28} />
        </span>
      ) : null}
    </span>
  );
}
