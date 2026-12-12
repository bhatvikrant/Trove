import { Component, lazy, memo, Suspense, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { getTravel, getYearReel } from "../api";
import nightUrl from "../assets/night-earth.jpg";
import type { Asset, CountryVisit, GlobeGlow, TravelOverview } from "../types";
import { dateRange, plural } from "../tripFormat";
import { AssetThumb } from "./AssetThumb";
import { Icon } from "./Icons";
import { Segmented } from "./Segmented";
import { ShareCard } from "./ShareCard";
import type { PlayerItem } from "./SlideshowPlayer";
import { buildReel } from "../yearReel";
import { showToast } from "../toast";
import type { GlobeFocus } from "./NightGlobe";

const NightGlobe = lazy(() => import("./NightGlobe"));
const MONTH = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const n0 = (n: number) => Math.round(n).toLocaleString();
/** A single day, kept on one line. */
const on = (d: string) => dateRange(d, d).replace(/ /g, "\u00a0");

function hav(a: [number, number], b: [number, number]) {
  const r = Math.PI / 180;
  const h =
    Math.sin(((b[0] - a[0]) * r) / 2) ** 2 +
    Math.cos(a[0] * r) * Math.cos(b[0] * r) * Math.sin(((b[1] - a[1]) * r) / 2) ** 2;
  return 2 * 6371 * Math.asin(Math.sqrt(h));
}

/** WebGL failing at runtime falls back to the flat night map. */
class GlobeBoundary extends Component<{ onError: () => void; children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  componentDidCatch() {
    this.props.onError();
  }
  render() {
    return this.state.failed ? null : this.props.children;
  }
}

/** The night image laid flat, for Macs where WebGL isn't available. */
function FlatNight({ glows }: { glows: GlobeGlow[] }) {
  return (
    <div className="flat-night">
      <div className="flat-night-map">
        <img src={nightUrl} alt="" draggable={false} data-chrome />
        {glows.map((g, i) => (
          <span
            key={i}
            className="flat-night-dot"
            style={{
              left: `${((g.lon + 180) / 360) * 100}%`,
              top: `${((90 - g.lat) / 180) * 100}%`,
              width: 4 + 2 * Math.log2(1 + g.n),
              height: 4 + 2 * Math.log2(1 + g.n),
            }}
          />
        ))}
      </div>
    </div>
  );
}

/** The globe with the headline numbers, the year picker and the replay. */
const GlobeStage = memo(function GlobeStage({
  data,
  year,
  onYear,
  onShare,
  onPlayYear,
  reelLoading,
}: {
  data: TravelOverview;
  year: number | null;
  onYear: (y: number | null) => void;
  onShare: () => void;
  onPlayYear: () => void;
  reelLoading: boolean;
}) {
  const { totals, glows, routes, home } = data;
  const stageRef = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: 1000, h: 500 });
  const [failed, setFailed] = useState(false);
  const [time, setTime] = useState<number | null>(null);
  const raf = useRef(0);
  const hold = useRef(0);
  const [announced, setAnnounced] = useState(false);

  useEffect(() => {
    const el = stageRef.current;
    if (!el) return;
    const ro = new ResizeObserver(([e]) => setSize({ w: e.contentRect.width, h: e.contentRect.height }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // Every hop of every trip, for the replay's distance counter and camera.
  const hops = useMemo(() => {
    const out: { a: [number, number, number]; b: [number, number, number]; km: number }[] = [];
    for (const r of routes)
      for (let i = 1; i < r.points.length; i++) {
        const a = r.points[i - 1];
        const b = r.points[i];
        out.push({ a, b, km: hav([a[0], a[1]], [b[0], b[1]]) });
      }
    return out;
  }, [routes]);
  const span = useMemo(() => {
    let lo = Infinity;
    let hi = -Infinity;
    for (const g of glows) (lo = Math.min(lo, g.ts)), (hi = Math.max(hi, g.ts));
    for (const r of routes) for (const p of r.points) (lo = Math.min(lo, p[2])), (hi = Math.max(hi, p[2]));
    return lo <= hi ? ([lo, hi] as const) : null;
  }, [glows, routes]);

  const stop = useCallback(() => {
    cancelAnimationFrame(raf.current);
    window.clearTimeout(hold.current);
    raf.current = 0;
    setTime(null);
  }, []);
  const play = useCallback(() => {
    if (!span) return;
    setAnnounced(true);
    cancelAnimationFrame(raf.current);
    window.clearTimeout(hold.current);
    const [t0, t1] = span;
    const months = (t1 - t0) / (30 * 86400);
    const duration = Math.min(16000, Math.max(6000, months * 700));
    const start = performance.now();
    const tick = (now: number) => {
      const p = Math.min(1, (now - start) / duration);
      setTime(t0 + (t1 - t0) * p);
      if (p < 1) raf.current = requestAnimationFrame(tick);
      // Rest on the finished picture for a beat before handing back the controls.
      else hold.current = window.setTimeout(stop, 1400);
    };
    raf.current = requestAnimationFrame(tick);
  }, [span, stop]);
  useEffect(
    () => () => {
      cancelAnimationFrame(raf.current);
      window.clearTimeout(hold.current);
    },
    []
  );
  useEffect(stop, [data, stop]);
  useEffect(() => {
    if (time === null) return;
    const key = (e: KeyboardEvent) => e.key === "Escape" && stop();
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [time, stop]);

  // Where the replay is: the hop in progress, and the distance so far.
  const live = useMemo(() => {
    if (time === null) return null;
    const total = totals.kmGround + totals.kmAir;
    const hopSum = hops.reduce((n, h) => n + h.km, 0) || 1;
    let km = 0;
    let focus: GlobeFocus | null = null;
    for (const h of hops) {
      const f = h.b[2] > h.a[2] ? Math.min(1, Math.max(0, (time - h.a[2]) / (h.b[2] - h.a[2]))) : time >= h.b[2] ? 1 : 0;
      km += h.km * f;
      if (f > 0 && f < 1) focus = { lat: h.a[0] + (h.b[0] - h.a[0]) * f, lon: h.a[1] + (h.b[1] - h.a[1]) * f };
    }
    const d = new Date(time * 1000);
    return { km: (km / hopSum) * total, focus, month: `${MONTH[d.getUTCMonth()]} ${d.getUTCFullYear()}` };
  }, [time, hops, totals]);
  // Hold the last place the replay passed, so the camera doesn't drop it between trips.
  const lastFocus = useRef<GlobeFocus | null>(null);
  if (live?.focus) lastFocus.current = live.focus;
  if (time === null) lastFocus.current = null;

  // Side by side when there's room: push the globe right until it clears the
  // cards (20px inset + 264px wide + a 24px gap), but no further than needed.
  const wide = size.w >= 780;
  const fill = wide ? 0.84 : 0.66;
  const offsetX = wide ? Math.min(0.34, Math.max(0.2, (2 * (308 + (fill * size.h) / 2)) / size.w - 1)) : 0;

  const years = data.years;
  const label = `A night globe with ${plural(glows.length, "place")} you photographed${home ? `, home in ${home.name ?? "your home town"}` : ""}.`;

  return (
    <section className={`travel-stage${wide ? "" : " narrow"}`} ref={stageRef} aria-label="Globe">
      {failed ? (
        <FlatNight glows={glows} />
      ) : (
        <GlobeBoundary onError={() => setFailed(true)}>
          <Suspense fallback={null}>
            <NightGlobe
              glows={glows}
              routes={routes}
              home={home}
              time={time}
              focus={lastFocus.current}
              offsetX={offsetX}
              offsetY={wide ? 0 : 0.17}
              fill={fill}
              label={label}
              onFail={() => setFailed(true)}
            />
          </Suspense>
        </GlobeBoundary>
      )}

      <dl className="travel-cards">
        <div className="travel-card">
          <dt>Travelled</dt>
          <dd>
            <span className="travel-card-value">
              {n0(totals.kmGround + totals.kmAir)}
              <span className="travel-card-unit">km</span>
            </span>
            <span className="travel-card-sub">
              {n0(totals.kmGround)} km on the ground
              {totals.flights > 0 && ` · ${n0(totals.kmAir)} km in ${plural(totals.flights, "flight")}`}
            </span>
          </dd>
        </div>
        <div className="travel-card">
          <dt>Countries</dt>
          <dd>
            <span className="travel-card-value">{totals.countries}</span>
            <span className="travel-card-sub">
              {plural(totals.regions, "state or region", "states and regions")} · {plural(totals.cities, "town")}
            </span>
          </dd>
        </div>
        <div className="travel-card">
          <dt>Trips</dt>
          <dd>
            <span className="travel-card-value">{totals.trips}</span>
            <span className="travel-card-sub">{plural(totals.nights, "night")} away</span>
          </dd>
        </div>
      </dl>

      <Segmented
        className="on-dark travel-years"
        label="Year"
        value={year}
        onChange={onYear}
        options={[null, ...years.slice(0, 5)].map((y) => ({ value: y, label: y ?? "All Time" }))}
      />

      {live ? (
        <div className="travel-replay">
          <span className="travel-replay-month">{live.month}</span>
          <span className="travel-replay-km">{n0(live.km)} km</span>
          <button className="travel-replay-btn" onClick={stop}>
            Stop
          </button>
        </div>
      ) : (
        glows.length > 0 && (
          <div className="travel-actions">
            {span && (
              <button className="travel-replay-btn" onClick={play} title="Replay the year on the globe">
                <Icon name="globe" size={13} />
                <span className="travel-btn-label">Replay</span>
              </button>
            )}
            <button className="travel-replay-btn" onClick={onShare} title="A poster of the year to save and post">
              <Icon name="share" size={13} />
              <span className="travel-btn-label">Share Card</span>
            </button>
            {totals.trips > 0 && (
              <button
                className="travel-replay-btn primary"
                onClick={onPlayYear}
                disabled={reelLoading}
                aria-busy={reelLoading}
                title="Every trip, full screen: made for screen recording"
              >
                <Icon name="play" size={11} />
                {year ? `Play ${year}` : "Play My Travels"}
              </button>
            )}
          </div>
        )
      )}

      <span className="sr-only" role="status">
        {time !== null ? `Replaying ${year ?? "all time"}.` : announced ? "Replay finished." : ""}
      </span>

      {totals.located === 0 && (
        <p className="travel-none">No photos with a location {year ? `in ${year}` : "yet"}. They glow here once there are some.</p>
      )}
    </section>
  );
});

function Record({
  label,
  value,
  unit,
  caption,
  asset,
  onOpen,
}: {
  label: string;
  value: string;
  unit?: string;
  caption: string;
  asset: Asset | undefined;
  onOpen: ((from: DOMRect) => void) | null;
}) {
  const body = (
    <>
      <span className="record-photo">
        {asset ? <AssetThumb path={asset.path} kind={asset.kind} size={512} lazy /> : <span className="record-swatch" />}
      </span>
      <span className="record-text">
        <span className="trip-label">{label}</span>
        <span className="record-value">
          {value}
          {unit && <span className="record-unit">{unit}</span>}
        </span>
        <span className="record-caption">{caption}</span>
      </span>
    </>
  );
  return onOpen ? (
    <button className="record" onClick={(e) => onOpen(e.currentTarget.getBoundingClientRect())}>
      {body}
    </button>
  ) : (
    <div className="record">{body}</div>
  );
}

const CHIP_LIMIT = 40;

function Country({ v }: { v: CountryVisit }) {
  const [all, setAll] = useState(false);
  const been = new Map(v.regions.map((r) => [r.name, r.photos]));
  const names = [...new Set([...v.known, ...v.regions.map((r) => r.name)])].sort((a, b) => a.localeCompare(b));
  const shown = all ? names : names.filter((n, i) => been.has(n) || i < CHIP_LIMIT);
  const hidden = names.length - shown.length;
  return (
    <article className="visit">
      <header className="visit-head">
        <h3>{v.country}</h3>
        <span className="visit-count">
          {v.regions.length} of {names.length}
        </span>
      </header>
      <div
        className="visit-bar"
        role="meter"
        aria-label={`${v.country}: ${v.regions.length} of ${names.length} regions visited`}
        aria-valuemin={0}
        aria-valuemax={names.length}
        aria-valuenow={v.regions.length}
      >
        <span style={{ transform: `scaleX(${names.length ? v.regions.length / names.length : 0})` }} />
      </div>
      <ul className="visit-chips">
        {shown.map((n) => (
          <li key={n} className={been.has(n) ? "on" : undefined} title={been.has(n) ? plural(been.get(n)!, "photo") : undefined}>
            {n}
          </li>
        ))}
        {hidden > 0 && (
          <li>
            <button className="visit-more" onClick={() => setAll(true)}>
              {hidden} More
            </button>
          </li>
        )}
      </ul>
    </article>
  );
}

/**
 * Travel: a night globe with every place photographed glowing on it, the
 * headline numbers, records that open their photo, and the states and
 * regions visited per country. For all time or one year.
 */
export function TravelView({
  dataVersion,
  onOpenAsset,
  onOpenTrip,
  onPlayYear,
}: {
  dataVersion: number;
  onOpenAsset: (a: Asset, from: DOMRect | null, list: Asset[]) => void;
  onOpenTrip: (id: string, name: string) => void;
  /** Play these slides full screen. */
  onPlayYear: (items: PlayerItem[]) => void;
}) {
  const [year, setYear] = useState<number | null>(null);
  const [sharing, setSharing] = useState(false);
  const [reelLoading, setReelLoading] = useState(false);
  const [data, setData] = useState<TravelOverview | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const openShare = useCallback(() => setSharing(true), []);
  const closeShare = useCallback(() => setSharing(false), []);
  const dataRef = useRef(data);
  dataRef.current = data;
  const playYear = useCallback(async () => {
    const d = dataRef.current;
    if (!d) return;
    setReelLoading(true);
    try {
      const trips = await getYearReel(year);
      if (!trips.length) showToast(year ? `No trips in ${year} to play` : "No trips to play");
      else onPlayYear(buildReel(trips, d, year));
    } catch (e) {
      showToast(`Couldn’t gather the photos: ${String(e)}`, { kind: "error" });
    } finally {
      setReelLoading(false);
    }
  }, [year, onPlayYear]);

  useEffect(() => {
    let alive = true;
    setFailed(false);
    getTravel(year)
      .then((d) => alive && setData(d))
      .catch((e) => {
        console.error("get_travel failed", e);
        if (alive) setFailed(true);
      });
    return () => {
      alive = false;
    };
  }, [year, dataVersion, attempt]);

  if (failed && !data) {
    return (
      <div className="empty">
        <p>Travel stats couldn’t be worked out.</p>
        <button className="btn" onClick={() => setAttempt((n) => n + 1)}>
          Try Again
        </button>
      </div>
    );
  }

  if (!data) {
    return (
      <div className="empty">
        <span className="spinner" aria-label="Loading" />
      </div>
    );
  }

  const byId = new Map(data.assets.map((a) => [a.id, a]));
  const open = (id: number | null | undefined) => {
    const a = id != null ? byId.get(id) : undefined;
    return a ? (from: DOMRect) => onOpenAsset(a, from, [a]) : null;
  };
  const place = (p: string | null, c: string | null) => [p, c].filter(Boolean).join(", ");
  const { highest, farthest, busiestDay, longestDay, topPlace, golden } = data;

  return (
    <div className="travel-view">
      <GlobeStage
        data={data}
        year={year}
        onYear={setYear}
        onShare={openShare}
        onPlayYear={playYear}
        reelLoading={reelLoading}
      />
      {sharing && <ShareCard data={data} year={year} onClose={closeShare} />}

      <div className="travel-body">
        {(highest || farthest || busiestDay || longestDay || topPlace || golden) && (
          <section aria-labelledby="records-title">
            <h2 className="travel-h" id="records-title">
              Records
            </h2>
            <div className="records">
              {highest && (
                <Record
                  label="Highest Photo"
                  value={n0(highest.value)}
                  unit="m"
                  caption={`${place(highest.place, highest.country)} · ${on(highest.date)}`}
                  asset={byId.get(highest.id)}
                  onOpen={open(highest.id)}
                />
              )}
              {farthest && (
                <Record
                  label="Farthest From Home"
                  value={n0(farthest.value)}
                  unit="km"
                  caption={`${place(farthest.place, farthest.country)} · ${on(farthest.date)}`}
                  asset={byId.get(farthest.id)}
                  onOpen={open(farthest.id)}
                />
              )}
              {busiestDay && (
                <Record
                  label="Busiest Day"
                  value={n0(busiestDay.count)}
                  unit={busiestDay.count === 1 ? "photo" : "photos"}
                  caption={[busiestDay.place, on(busiestDay.date)].filter(Boolean).join(" · ")}
                  asset={busiestDay.coverId != null ? byId.get(busiestDay.coverId) : undefined}
                  onOpen={open(busiestDay.coverId)}
                />
              )}
              {longestDay && (
                <Record
                  label="Longest Day on the Road"
                  value={n0(longestDay.km)}
                  unit="km"
                  caption={`${longestDay.places.join(" → ") || longestDay.tripName} · ${on(longestDay.date)}`}
                  asset={longestDay.coverId != null ? byId.get(longestDay.coverId) : undefined}
                  onOpen={() => onOpenTrip(longestDay.tripId, longestDay.tripName)}
                />
              )}
              {topPlace && (
                <Record
                  label="Most Photographed Place"
                  value={topPlace.city}
                  caption={`${plural(topPlace.count, "photo")}${topPlace.country ? ` · ${topPlace.country}` : ""}`}
                  asset={byId.get(topPlace.coverId)}
                  onOpen={open(topPlace.coverId)}
                />
              )}
              {golden && golden.of > 0 && (
                <Record
                  label="Golden Hour"
                  value={`${Math.round((golden.count / golden.of) * 100)}`}
                  unit="%"
                  caption={`${plural(golden.count, "photo")} near sunrise or sunset`}
                  asset={golden.coverId != null ? byId.get(golden.coverId) : undefined}
                  onOpen={open(golden.coverId)}
                />
              )}
            </div>
          </section>
        )}

        {data.visited.length > 0 && (
          <section aria-labelledby="visited-title">
            <h2 className="travel-h" id="visited-title">
              Where You’ve Been
            </h2>
            <div className="visits">
              {data.visited.map((v) => (
                <Country key={v.country} v={v} />
              ))}
            </div>
          </section>
        )}
      </div>
    </div>
  );
}

