import { useEffect, useMemo, useRef, useState } from "react";
import type { Asset } from "../types";
import { AssetThumb } from "./AssetThumb";

const MONTHS = [
  "January", "February", "March", "April", "May", "June",
  "July", "August", "September", "October", "November", "December",
];

interface Group {
  key: string;
  year: number;
  month: number; // 0 for a year group
  count: number;
  /** The photo on the card: a favourite if there is one, else the newest. */
  cover: Asset;
  /** Up to three more, for the year cards' strip. */
  extras: Asset[];
}

function pickCover(items: Asset[]): Asset {
  return (
    items.find((a) => a.favorite && a.kind === "image") ??
    items.find((a) => a.kind === "image" || a.kind === "video") ??
    items[0]
  );
}

function group(assets: Asset[], by: "year" | "month"): Group[] {
  const out: Group[] = [];
  let i = 0;
  while (i < assets.length) {
    const y = assets[i].year;
    const m = by === "month" ? assets[i].month : 0;
    let j = i;
    while (j < assets.length && assets[j].year === y && (by === "year" || assets[j].month === m)) j++;
    const items = assets.slice(i, j);
    const cover = pickCover(items);
    const extras = items
      .filter((a) => a.id !== cover.id && (a.kind === "image" || a.kind === "video"))
      .filter((_, k, arr) => k % Math.max(1, Math.floor(arr.length / 3)) === 0)
      .slice(0, 3);
    out.push({ key: `${y}-${m}`, year: y, month: m, count: j - i, cover, extras });
    i = j;
  }
  return out;
}

/** Mount children only once the card nears the viewport. */
function useNearView<T extends Element>() {
  const ref = useRef<T>(null);
  const [seen, setSeen] = useState(false);
  useEffect(() => {
    const el = ref.current;
    if (!el || seen) return;
    const io = new IntersectionObserver(
      (es) => es.some((e) => e.isIntersecting) && setSeen(true),
      { rootMargin: "400px" }
    );
    io.observe(el);
    return () => io.disconnect();
  }, [seen]);
  return [ref, seen] as const;
}

function Card({
  g,
  big,
  onPick,
}: {
  g: Group;
  big: boolean;
  onPick: (g: Group) => void;
}) {
  const [ref, seen] = useNearView<HTMLButtonElement>();
  const title = g.month ? `${MONTHS[g.month - 1]} ${g.year}` : String(g.year);
  const count = `${g.count.toLocaleString()} ${g.count === 1 ? "item" : "items"}`;
  return (
    <button
      ref={ref}
      className={`moment${big ? " year" : ""}`}
      onClick={() => onPick(g)}
      aria-label={`${title}, ${count}`}
    >
      <span className="moment-media">
        {seen && <AssetThumb path={g.cover.path} kind={g.cover.kind} size={512} />}
        {big && g.extras.length > 0 && (
          <span className="moment-strip">
            {g.extras.map((a) => (
              <span key={a.id}>
                {seen && <AssetThumb path={a.path} kind={a.kind} size={256} />}
              </span>
            ))}
          </span>
        )}
      </span>
      <span className="moment-text">
        <span className="moment-title">{title}</span>
        <span className="moment-count">{count}</span>
      </span>
    </button>
  );
}

/**
 * The Years and Months views: one card per period, each opening the next finer
 * view scrolled to it — Years → Months → All Photos, the way Photos drills.
 */
export function Moments({
  assets,
  by,
  onPickMonth,
  onPickYear,
  scrollToYear,
}: {
  assets: Asset[];
  by: "year" | "month";
  onPickMonth: (year: number, month: number) => void;
  onPickYear: (year: number) => void;
  /** When set (Years → Months), start scrolled to this year's first month. */
  scrollToYear?: number | null;
}) {
  const groups = useMemo(() => group(assets, by), [assets, by]);
  const wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!scrollToYear || by !== "month") return;
    const el = wrapRef.current?.querySelector<HTMLElement>(`[data-year="${scrollToYear}"]`);
    el?.scrollIntoView({ block: "start" });
  }, [scrollToYear, by, groups]);

  let lastYear: number | null = null;
  return (
    <div className="moments-scroll" ref={wrapRef}>
      <div className={`moments ${by === "year" ? "by-year" : "by-month"}`}>
        {groups.map((g) => {
          const yearBreak = by === "month" && g.year !== lastYear;
          lastYear = g.year;
          return [
            yearBreak ? (
              <h2 key={`y${g.year}`} className="moments-year" data-year={g.year}>
                {g.year}
              </h2>
            ) : null,
            <Card
              key={g.key}
              g={g}
              big={by === "year"}
              onPick={(x) => (by === "year" ? onPickYear(x.year) : onPickMonth(x.year, x.month))}
            />,
          ];
        })}
      </div>
    </div>
  );
}
