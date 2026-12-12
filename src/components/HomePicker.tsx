import { useMemo, useRef, useState } from "react";
import { useModalFocus } from "../useModalFocus";
import type { Places, TripHome } from "../types";
import { Icon } from "./Icons";
import { PlacesMap } from "./PlacesMap";

interface Props {
  home: TripHome | null;
  places: Places | null;
  onPick: (lat: number, lon: number) => void;
  /** Go back to guessing home from the photos. */
  onReset: () => void;
  onClose: () => void;
}

/**
 * Where home is. Trips are everything more than 40 km from it, so a folder of
 * one trip's photos needs this set: guessed, home would be wherever the trip was.
 * Pick one of the library's places, or click anywhere on the map.
 */
export function HomePicker({ home, places, onPick, onReset, onClose }: Props) {
  const ref = useRef<HTMLDivElement>(null);
  const [q, setQ] = useState("");

  const cities = useMemo(() => {
    const out: { label: string; lat: number; lon: number; count: number }[] = [];
    for (const co of places?.countries ?? [])
      for (const ci of co.cities) out.push({ label: `${ci.city}, ${co.country}`, lat: ci.lat, lon: ci.lon, count: ci.count });
    out.sort((a, b) => b.count - a.count);
    const needle = q.trim().toLowerCase();
    return (needle ? out.filter((c) => c.label.toLowerCase().includes(needle)) : out).slice(0, 40);
  }, [places, q]);

  useModalFocus(ref, onClose, "input");

  return (
    <div className="modal-overlay" onClick={onClose}>
      <div
        className="modal home-picker"
        ref={ref}
        role="dialog"
        aria-modal="true"
        aria-labelledby="home-title"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="modal-head">
          <h2 id="home-title">Where’s Home?</h2>
          <button className="btn icon" onClick={onClose} aria-label="Close">
            <Icon name="close" size={14} />
          </button>
        </div>
        <div className="home-picker-body">
          <div className="home-picker-list">
            <p className="home-picker-hint">
              Photos more than 40 km from home make up your trips. Pick a place, or click your
              home on the map.
            </p>
            <input
              type="text"
              className="field"
              placeholder="Filter places"
              value={q}
              onChange={(e) => setQ(e.target.value)}
              aria-label="Filter places"
            />
            <ul role="list">
              {cities.map((c) => (
                <li key={c.label}>
                  <button className="home-picker-place" onClick={() => onPick(c.lat, c.lon)}>
                    <Icon name="pin" size={14} />
                    <span>{c.label}</span>
                  </button>
                </li>
              ))}
              {cities.length === 0 && <li className="home-picker-none">No places match.</li>}
            </ul>
            {home?.chosen && (
              <button className="btn" onClick={onReset}>
                Guess From My Photos
              </button>
            )}
          </div>
          <div className="home-picker-map">
            <PlacesMap
              places={places}
              onFocusPlace={({ country, city }) => {
                const c = places?.countries.find((x) => x.country === country)?.cities.find((x) => x.city === city);
                if (c) onPick(c.lat, c.lon);
              }}
              onPickPoint={onPick}
              marker={home ? { lat: home.lat, lon: home.lon, label: `Home: ${home.name ?? ""}` } : null}
            />
          </div>
        </div>
      </div>
    </div>
  );
}
