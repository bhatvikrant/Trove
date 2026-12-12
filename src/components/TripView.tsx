import { useEffect, useMemo, useRef, useState } from "react";
import { getTrip, listTripAssets } from "../api";
import type { Asset, TripDetail, TripHome } from "../types";
import { dateRange, dayLabel, km, metres, nights, plural } from "../tripFormat";
import { AssetThumb } from "./AssetThumb";
import { Icon } from "./Icons";
import { TripAltitude } from "./TripAltitude";
import { TripMap } from "./TripMap";

const pad = (n: number) => String(n).padStart(2, "0");

function Stat({ label, value, unit, sub }: { label: string; value: number; unit?: string; sub?: string | null }) {
  return (
    <div className="trip-stat">
      <dt className="trip-label">{label}</dt>
      <dd>
        <span className="trip-stat-value">
          {Math.round(value).toLocaleString()}
          {unit && <span className="trip-stat-unit">{unit}</span>}
        </span>
        {sub && <span className="trip-stat-sub">{sub}</span>}
      </dd>
    </div>
  );
}
const DAY_LIMIT = 48;

/**
 * One trip: its route on a map beside a day-by-day log. Picking a day flies
 * the map there and opens that day's photos.
 */
export function TripView({
  tripId,
  home,
  dataVersion,
  onOpenAsset,
  onMissing,
}: {
  tripId: string;
  home: TripHome | null;
  dataVersion: number;
  onOpenAsset: (a: Asset, from: DOMRect | null, list: Asset[]) => void;
  /** The trip no longer exists (home moved, photos removed). */
  onMissing: () => void;
}) {
  const [trip, setTrip] = useState<TripDetail | null>(null);
  const [assets, setAssets] = useState<Asset[] | null>(null);
  const [day, setDay] = useState<number | null>(null);
  // A busy day can have hundreds of photos; show a screenful, then the rest on ask.
  const [showAll, setShowAll] = useState(false);
  useEffect(() => setShowAll(false), [day]);
  const logRef = useRef<HTMLOListElement>(null);

  useEffect(() => {
    let alive = true;
    getTrip(tripId)
      .then((t) => {
        if (!alive) return;
        if (!t) onMissing();
        else setTrip(t);
      })
      .catch((e) => console.error("get_trip failed", e));
    listTripAssets(tripId)
      .then((a) => alive && setAssets(a))
      .catch(() => alive && setAssets([]));
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tripId, dataVersion]);

  // Each photo's day: its calendar date where it was taken, else the nearest day.
  const byDay = useMemo(() => {
    const out: Asset[][] = trip ? trip.days.map(() => []) : [];
    if (!trip || !assets) return out;
    const index = new Map(trip.days.map((d, i) => [d.date, i]));
    for (const a of assets) {
      let i = index.get(`${a.year}-${pad(a.month)}-${pad(a.day)}`);
      if (i === undefined) {
        let best = Infinity;
        trip.days.forEach((d, j) => {
          const gap = Math.min(Math.abs(a.captureTs - d.startTs), Math.abs(a.captureTs - d.endTs));
          if (gap < best) {
            best = gap;
            i = j;
          }
        });
      }
      if (i !== undefined) out[i].push(a);
    }
    return out;
  }, [trip, assets]);

  // Keep the chosen day's row in view when it's picked from the map.
  useEffect(() => {
    if (day === null) return;
    logRef.current
      ?.querySelector(`[data-day="${day}"]`)
      ?.scrollIntoView({ block: "nearest", behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
  }, [day]);

  if (!trip) {
    return (
      <div className="empty">
        <span className="spinner" aria-label="Loading" />
      </div>
    );
  }

  const total = trip.kmGround + trip.kmAir;
  // A no-break space before each dot, so a wrapped line never starts with one.
  const regions = [...trip.regions, ...trip.countries.filter((c) => c !== home?.country)].join("\u00a0· ");
  return (
    <div className="trip-view">
      <TripMap trip={trip} home={home} selectedDay={day} onSelectDay={setDay} />
      <aside className="trip-log" aria-label="Day by day">
        <header className="trip-hero">
          {trip.coverPath && <AssetThumb path={trip.coverPath} kind={trip.coverKind ?? "image"} size={512} />}
          <div className="trip-hero-text">
            <p className="trip-hero-when">
              {dateRange(trip.startDate, trip.endDate)} · {nights(trip.nights)}
            </p>
            <h2 className="trip-hero-name">{trip.name}</h2>
          </div>
        </header>

        <dl className="trip-stats">
          <Stat
            label="Travelled"
            value={total}
            unit="km"
            sub={trip.flights > 0 ? `${km(trip.kmAir)} in ${plural(trip.flights, "flight")}` : null}
          />
          <Stat label="Photos" value={trip.count} />
          <Stat label="Places" value={trip.cities.length} sub={regions || null} />
          {trip.highestM !== null ? (
            <Stat label="Highest" value={trip.highestM} unit="m" />
          ) : (
            <Stat label="Days" value={trip.days.length} />
          )}
        </dl>

        <TripAltitude route={trip.route} selectedDay={day} />

        <h3 className="trip-label trip-days-head">Day by Day</h3>
        <ol className="trip-days" ref={logRef}>
          {trip.days.map((d, i) => {
            const on = day === i;
            const list = byDay[i] ?? [];
            return (
              <li key={d.date} data-day={i} className={`trip-day${on ? " on" : ""}`}>
                <button className="trip-day-row" aria-expanded={on} onClick={() => setDay(on ? null : i)}>
                  <span className="trip-day-thumb">
                    {d.coverPath && <AssetThumb path={d.coverPath} kind={d.coverKind ?? "image"} size={256} lazy />}
                  </span>
                  <span className="trip-day-text">
                    <span className="trip-day-title">
                      <span className="trip-day-n">Day {i + 1}</span>
                      <span className="trip-day-date">{dayLabel(d.date)}</span>
                    </span>
                    <span className="trip-day-places">{d.places.join(" → ") || "Somewhere"}</span>
                    <span className="trip-day-meta">
                      {plural(list.length || d.count, "photo")}
                      {d.km >= 1 && ` · ${km(d.km)}`}
                      {d.highestM !== null && d.highestM >= 1000 && (
                        <>
                          {" · "}
                          <Icon name="mountain" size={11} /> {metres(d.highestM)}
                        </>
                      )}
                    </span>
                  </span>
                  <Icon name="chevronDown" size={12} className="trip-day-chev" />
                </button>
                {on && (
                  <div className="trip-day-photos">
                    {(showAll ? list : list.slice(0, DAY_LIMIT)).map((a) => (
                      <button
                        key={a.id}
                        className="trip-day-photo"
                        onClick={(e) => onOpenAsset(a, e.currentTarget.getBoundingClientRect(), list)}
                        aria-label={a.name}
                      >
                        <AssetThumb path={a.path} kind={a.kind} size={256} lazy />
                        {a.kind === "video" && <Icon name="play" size={10} className="trip-day-play" />}
                      </button>
                    ))}
                    {assets === null && <span className="spinner" aria-label="Loading" />}
                    {!showAll && list.length > DAY_LIMIT && (
                      <button className="btn trip-day-more" onClick={() => setShowAll(true)}>
                        Show {(list.length - DAY_LIMIT).toLocaleString()} More
                      </button>
                    )}
                  </div>
                )}
              </li>
            );
          })}
        </ol>
      </aside>
    </div>
  );
}
