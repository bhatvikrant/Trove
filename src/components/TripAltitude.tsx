import { useId, useMemo } from "react";
import type { RoutePoint } from "../types";
import { metres } from "../tripFormat";

const W = 300;
const H = 64;

function hav(a: RoutePoint, b: RoutePoint): number {
  const r = Math.PI / 180;
  const h =
    Math.sin(((b.lat - a.lat) * r) / 2) ** 2 +
    Math.cos(a.lat * r) * Math.cos(b.lat * r) * Math.sin(((b.lon - a.lon) * r) / 2) ** 2;
  return 2 * 6371 * Math.asin(Math.sqrt(h));
}

/**
 * Altitude along the way, by distance travelled on the ground. Only shown when
 * the camera recorded altitude and the trip climbed enough to be worth a chart.
 */
export function TripAltitude({ route, selectedDay }: { route: RoutePoint[]; selectedDay: number | null }) {
  const clip = useId();
  const data = useMemo(() => {
    const pts: { x: number; alt: number; day: number; place: string | null }[] = [];
    let dist = 0;
    route.forEach((p, i) => {
      if (i > 0 && !p.flight) dist += hav(route[i - 1], p);
      if (p.alt !== null) pts.push({ x: dist, alt: p.alt, day: p.day, place: p.place });
    });
    if (pts.length < 3) return null;
    const alts = pts.map((p) => p.alt);
    const lo = Math.min(...alts);
    const hi = Math.max(...alts);
    if (hi - lo < 150) return null;
    // Spread points by index when they were all taken in one spot.
    const span = dist > 0 ? pts[pts.length - 1].x - pts[0].x : 0;
    const x = (p: (typeof pts)[number], i: number) =>
      span > 0 ? ((p.x - pts[0].x) / span) * W : (i / (pts.length - 1)) * W;
    const y = (alt: number) => H - 2 - ((alt - lo) / (hi - lo)) * (H - 10);
    const xy = pts.map((p, i) => [x(p, i), y(p.alt)] as const);
    const line = xy.map(([a, b], i) => `${i ? "L" : "M"}${a.toFixed(1)} ${b.toFixed(1)}`).join("");
    const peak = pts.reduce((best, p, i) => (p.alt > pts[best].alt ? i : best), 0);
    const days = new Map<number, [number, number]>();
    pts.forEach((p, i) => {
      const r = days.get(p.day);
      days.set(p.day, r ? [r[0], xy[i][0]] : [xy[i][0], xy[i][0]]);
    });
    return {
      line,
      area: `${line}L${W} ${H}L0 ${H}Z`,
      peak: { x: xy[peak][0], y: xy[peak][1], alt: pts[peak].alt, place: pts[peak].place },
      days,
    };
  }, [route]);

  if (!data) return null;
  const range = selectedDay !== null ? data.days.get(selectedDay) : undefined;
  return (
    <figure className="trip-alt">
      <figcaption className="trip-alt-head">
        <span className="trip-label">Altitude</span>
        <span className="trip-alt-peak">
          {metres(data.peak.alt)}
          {data.peak.place && <span> · {data.peak.place}</span>}
        </span>
      </figcaption>
      <div className="trip-alt-plot">
        <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" aria-hidden>
          <defs>
            <linearGradient id={`${clip}-fill`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" className="trip-alt-stop-top" />
              <stop offset="1" className="trip-alt-stop-bottom" />
            </linearGradient>
            {range && (
              <clipPath id={`${clip}-day`}>
                <rect x={range[0] - 1} y={0} width={Math.max(range[1] - range[0], 2) + 2} height={H} />
              </clipPath>
            )}
          </defs>
          <path d={data.area} fill={`url(#${clip}-fill)`} className={range ? "trip-alt-area dim" : "trip-alt-area"} />
          <path d={data.line} className={range ? "trip-alt-line dim" : "trip-alt-line"} vectorEffect="non-scaling-stroke" />
          {range && (
            <g clipPath={`url(#${clip}-day)`}>
              <path d={data.area} fill={`url(#${clip}-fill)`} className="trip-alt-area" />
              <path d={data.line} className="trip-alt-line" vectorEffect="non-scaling-stroke" />
            </g>
          )}
        </svg>
        <span className="trip-alt-dot" style={{ left: `${(data.peak.x / W) * 100}%`, top: `${(data.peak.y / H) * 100}%` }} />
      </div>
    </figure>
  );
}
