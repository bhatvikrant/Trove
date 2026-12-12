import { useEffect, useMemo, useRef, useState } from "react";
import type { TripDetail, TripHome } from "../types";
import { WORLD_LAND } from "../worldLand";

/** A box in map units: x = (lon + 180) · k, y = 90 − lat. */
interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

const reduceMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;
const easeInOut = (t: number) => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2);

/**
 * A trip's route on Trove's bundled world outline. Needs nothing from the
 * internet, so it is what every trip shows offline, before satellite maps are
 * allowed, and whenever they fail to load.
 */
export function OfflineTripMap({
  trip,
  home,
  selectedDay,
  onSelectDay,
}: {
  trip: TripDetail;
  home: TripHome | null;
  selectedDay: number | null;
  onSelectDay: (day: number | null) => void;
}) {
  const stageRef = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });

  // Squash longitude by the cosine of the trip's latitude, so a trip far from
  // the equator isn't stretched sideways.
  const k = useMemo(() => {
    const lats = trip.route.map((p) => p.lat);
    const mid = lats.length ? (Math.min(...lats) + Math.max(...lats)) / 2 : 0;
    return Math.max(0.35, Math.cos((mid * Math.PI) / 180));
  }, [trip.route]);
  const X = (lon: number) => (lon + 180) * k;
  const Y = (lat: number) => 90 - lat;

  const target = useMemo<Box | null>(() => {
    const pts = selectedDay === null ? trip.route : trip.route.filter((p) => p.day === selectedDay);
    if (!pts.length || !size.w || !size.h) return null;
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    for (const p of pts) {
      x0 = Math.min(x0, X(p.lon));
      x1 = Math.max(x1, X(p.lon));
      y0 = Math.min(y0, Y(p.lat));
      y1 = Math.max(y1, Y(p.lat));
    }
    // Pad, keep a minimum span (a one-street day isn't a blur of pixels),
    // then widen one side to the pane's shape.
    let w = Math.max((x1 - x0) * 1.35, 0.6);
    let h = Math.max((y1 - y0) * 1.35, 0.6);
    const aspect = size.w / size.h;
    if (w / h > aspect) h = w / aspect;
    else w = h * aspect;
    return { x: (x0 + x1) / 2 - w / 2, y: (y0 + y1) / 2 - h / 2, w, h };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [trip.route, selectedDay, size.w, size.h, k]);

  // Glide between framings; jump when motion is reduced or on first paint.
  const [box, setBox] = useState<Box | null>(null);
  const boxRef = useRef<Box | null>(null);
  useEffect(() => {
    if (!target) return;
    const from = boxRef.current;
    if (!from || reduceMotion()) {
      boxRef.current = target;
      setBox(target);
      return;
    }
    const t0 = performance.now();
    const DURATION = 600;
    let raf = 0;
    const step = (now: number) => {
      const t = Math.min(1, (now - t0) / DURATION);
      const e = easeInOut(t);
      const b = {
        x: from.x + (target.x - from.x) * e,
        y: from.y + (target.y - from.y) * e,
        w: from.w + (target.w - from.w) * e,
        h: from.h + (target.h - from.h) * e,
      };
      boxRef.current = b;
      setBox(b);
      if (t < 1) raf = requestAnimationFrame(step);
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [target]);

  useEffect(() => {
    const el = stageRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      const r = el.getBoundingClientRect();
      setSize({ w: Math.round(r.width), h: Math.round(r.height) });
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // The route as one path per day for ground hops, and an arc per flight.
  const segments = useMemo(() => {
    const out: { day: number; flight: boolean; d: string }[] = [];
    const r = trip.route;
    const f = (n: number) => n.toFixed(4);
    for (let i = 1; i < r.length; i++) {
      const [ax, ay, bx, by] = [X(r[i - 1].lon), Y(r[i - 1].lat), X(r[i].lon), Y(r[i].lat)];
      if (r[i].flight) {
        // Bow the flight to one side by a fifth of its length.
        const cx = (ax + bx) / 2 + (by - ay) * 0.2;
        const cy = (ay + by) / 2 - (bx - ax) * 0.2;
        out.push({ day: r[i].day, flight: true, d: `M${f(ax)} ${f(ay)}Q${f(cx)} ${f(cy)} ${f(bx)} ${f(by)}` });
        continue;
      }
      const last = out[out.length - 1];
      const piece = `L${f(bx)} ${f(by)}`;
      if (last && last.day === r[i].day && !last.flight) last.d += piece;
      else out.push({ day: r[i].day, flight: false, d: `M${f(ax)} ${f(ay)}${piece}` });
    }
    return out;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [trip.route, k]);

  // Each town once, where it was first photographed.
  const labels = useMemo(() => {
    const seen = new Set<string>();
    return trip.route.filter((p) => p.place && !seen.has(p.place) && (seen.add(p.place), true));
  }, [trip.route]);

  // Where each day starts, for a clickable marker.
  const starts = useMemo(() => {
    const seen = new Set<number>();
    return trip.route.filter((p) => !seen.has(p.day) && (seen.add(p.day), true));
  }, [trip.route]);

  // The route and its stops don't change while the view glides, so they are
  // built once per trip/day rather than on every animation frame.
  const layers = useMemo(() => {
    const dim = (day: number) => (selectedDay !== null && day !== selectedDay ? " dim" : "");
    return (
      <>
        {segments.map((s, i) =>
          s.flight ? (
            <path key={i} d={s.d} className={`om-flight${dim(s.day)}`} vectorEffect="non-scaling-stroke" />
          ) : (
            <g key={i} className={`om-route${dim(s.day)}`}>
              <path d={s.d} className="om-route-halo" vectorEffect="non-scaling-stroke" />
              <path d={s.d} className="om-route-glow" vectorEffect="non-scaling-stroke" />
              <path d={s.d} className="om-route-core" vectorEffect="non-scaling-stroke" />
            </g>
          )
        )}
        {trip.route.map((p, i) => (
          <path key={i} d={`M${X(p.lon)} ${Y(p.lat)}h0`} className={`om-stop${dim(p.day)}`} vectorEffect="non-scaling-stroke" />
        ))}
      </>
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [segments, trip.route, selectedDay, k]);

  // Map units per screen pixel, to size text in pixels.
  const unit = box && size.h ? Math.max(box.w / size.w, box.h / size.h) : 0;

  // A faint grid of latitude and longitude, about eight lines across the view.
  const grid = useMemo(() => {
    if (!box) return "";
    const span = box.w / k;
    const step = [0.25, 0.5, 1, 2, 5, 10, 15, 30].find((d) => span / d <= 10) ?? 30;
    let d = "";
    for (let lon = Math.floor(box.x / k / step) * step - 180; X(lon) <= box.x + box.w; lon += step)
      d += `M${X(lon).toFixed(3)} ${box.y}V${box.y + box.h}`;
    for (let lat = Math.ceil((90 - box.y) / step) * step; Y(lat) <= box.y + box.h; lat -= step)
      d += `M${box.x} ${Y(lat).toFixed(3)}H${box.x + box.w}`;
    return d;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [box, k]);

  return (
    <div className="offline-map" ref={stageRef} onClick={() => onSelectDay(null)}>
      {box && (
        <svg viewBox={`${box.x} ${box.y} ${box.w} ${box.h}`} preserveAspectRatio="xMidYMid meet" className="offline-map-svg">
          <rect x={-10} y={-10} width={400} height={200} className="world-ocean" />
          <path d={WORLD_LAND} transform={`scale(${k} 1)`} className="world-land-path" fillRule="evenodd" vectorEffect="non-scaling-stroke" />
          <path d={grid} className="om-grid" vectorEffect="non-scaling-stroke" />
          {layers}
          {labels.map((p) => (
            <text
              key={p.place}
              x={X(p.lon)}
              y={Y(p.lat)}
              dx={unit * 18}
              dy={unit * 4}
              fontSize={unit * 11}
              strokeWidth={unit * 3}
              className={`om-label${selectedDay !== null && p.day !== selectedDay ? " dim" : ""}`}
            >
              {p.place}
            </text>
          ))}
          {home && (
            <g className="om-home">
              <path d={`M${X(home.lon)} ${Y(home.lat)}h0`} className="om-home-dot" vectorEffect="non-scaling-stroke" />
              <text x={X(home.lon)} y={Y(home.lat)} dx={unit * 10} dy={unit * 4} fontSize={unit * 11} strokeWidth={unit * 3} className="om-label om-home-label">
                Home
              </text>
            </g>
          )}
          {/* Numbered day markers last, so they sit above routes and labels. */}
          {starts.map((p) => (
            <g
              key={p.day}
              className={`om-day${selectedDay === p.day ? " on" : ""}${selectedDay !== null && selectedDay !== p.day ? " dim" : ""}`}
              onClick={(e) => {
                e.stopPropagation();
                onSelectDay(selectedDay === p.day ? null : p.day);
              }}
            >
              <path d={`M${X(p.lon)} ${Y(p.lat)}h0`} className="om-day-hit" vectorEffect="non-scaling-stroke" />
              <path d={`M${X(p.lon)} ${Y(p.lat)}h0`} className="om-day-ring" vectorEffect="non-scaling-stroke" />
              <path d={`M${X(p.lon)} ${Y(p.lat)}h0`} className="om-day-dot" vectorEffect="non-scaling-stroke" />
              <text x={X(p.lon)} y={Y(p.lat)} dy={unit * 3.6} fontSize={unit * 10} className="om-day-num">
                {p.day + 1}
              </text>
              <title>Day {p.day + 1}</title>
            </g>
          ))}
        </svg>
      )}
    </div>
  );
}
