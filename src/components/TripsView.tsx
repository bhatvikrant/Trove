import { useMemo } from "react";
import type { Trip, TripsOverview } from "../types";
import { dateRange, km, nights, plural, yearOf } from "../tripFormat";
import { AssetThumb } from "./AssetThumb";
import { Icon } from "./Icons";

interface Props {
  data: TripsOverview | null;
  onOpen: (trip: Trip) => void;
  onChangeHome: () => void;
}

/** The Trips page: where home is, the totals, and a card for every trip. */
export function TripsView({ data, onOpen, onChangeHome }: Props) {
  const byYear = useMemo(() => {
    const out: { year: number; trips: Trip[] }[] = [];
    for (const t of data?.trips ?? []) {
      const y = yearOf(t.startDate);
      const last = out[out.length - 1];
      if (last && last.year === y) last.trips.push(t);
      else out.push({ year: y, trips: [t] });
    }
    return out;
  }, [data]);

  if (!data) {
    return (
      <div className="empty">
        <span className="spinner" aria-label="Loading" />
      </div>
    );
  }

  if (data.located === 0) {
    return (
      <div className="empty">
        <Icon name="suitcase" size={40} className="empty-icon" />
        <h2>No trips yet</h2>
        <p>
          Trips are found from the location saved in your photos, and none of the photos in this
          folder have one. Photos from a phone camera usually do; ones saved from chats or
          screenshots don’t.
        </p>
      </div>
    );
  }

  const t = data.totals;
  const home = data.home;

  return (
    <div className="trips-view">
      <header className="trips-head">
        <div className="trips-home">
          <Icon name="home" size={15} />
          <span>
            Home: <strong>{home?.name ?? "Unknown"}</strong>
            {home && !home.chosen && <span className="trips-guess"> (guessed from your photos)</span>}
          </span>
          <button className="link-btn" onClick={onChangeHome}>
            Change
          </button>
        </div>
        {t.trips > 0 && (
          <dl className="trips-stats">
            <Stat label={t.trips === 1 ? "Trip" : "Trips"} value={t.trips.toLocaleString()} />
            <Stat label="Nights away" value={t.nights.toLocaleString()} />
            <Stat label="On the ground" value={km(t.kmGround)} />
            {t.kmAir > 0 && <Stat label={`In the air · ${plural(t.flights, "flight")}`} value={km(t.kmAir)} />}
            <Stat label={t.countries === 1 ? "Country" : "Countries"} value={t.countries.toLocaleString()} />
            <Stat label="States & regions" value={t.regions.toLocaleString()} />
          </dl>
        )}
      </header>

      {data.trips.length === 0 ? (
        <div className="empty trips-none">
          <Icon name="suitcase" size={40} className="empty-icon" />
          <h2>No trips found</h2>
          <p>
            Every located photo here was taken within 40 km of {home?.name ?? "home"}. If this
            folder is from a trip, set your real home and the trip will show up.
          </p>
          <button className="btn" onClick={onChangeHome}>
            Set Home…
          </button>
        </div>
      ) : (
        byYear.map((g) => (
          <section key={g.year} className="trips-year" aria-labelledby={`trips-${g.year}`}>
            <h2 id={`trips-${g.year}`}>{g.year}</h2>
            <div className="trips-grid">
              {g.trips.map((trip) => (
                <TripCard key={trip.id} trip={trip} onOpen={onOpen} />
              ))}
            </div>
          </section>
        ))
      )}
    </div>
  );
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div className="trips-stat">
      <dt>{label}</dt>
      <dd>{value}</dd>
    </div>
  );
}

function TripCard({ trip, onOpen }: { trip: Trip; onOpen: (t: Trip) => void }) {
  const total = trip.kmGround + trip.kmAir;
  const places = trip.cities.length;
  return (
    <button className="trip-card" onClick={() => onOpen(trip)}>
      <span className="trip-card-media">
        <AssetThumb path={trip.coverPath} kind={trip.coverKind} size={512} lazy className="trip-card-img" />
      </span>
      <span className="trip-card-body">
        <span className="trip-card-name">{trip.name}</span>
        <span className="trip-card-when">
          {dateRange(trip.startDate, trip.endDate)} · {nights(trip.nights)}
        </span>
        <span className="trip-card-facts">
          <span>{km(total)}</span>
          {trip.flights > 0 && (
            <span className="trip-card-fact">
              <Icon name="plane" size={12} />
              {trip.flights}
            </span>
          )}
          <span>{plural(places, "place")}</span>
          <span>{plural(trip.count, "photo")}</span>
        </span>
      </span>
    </button>
  );
}
