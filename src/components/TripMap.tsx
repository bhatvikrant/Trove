import { Component, lazy, Suspense, useEffect, useState, type ReactNode } from "react";
import type { TripDetail, TripHome } from "../types";
import { OfflineTripMap } from "./OfflineTripMap";
import { Icon } from "./Icons";

const SatelliteMap = lazy(() => import("./SatelliteMap"));

/** "on" once the user allows online maps, "off" if they said no; unset asks. */
const PREF_KEY = "trove.satelliteMaps";
type Pref = "on" | "off" | null;

function readPref(): Pref {
  const v = localStorage.getItem(PREF_KEY);
  return v === "on" || v === "off" ? v : null;
}

/** Turns a crash inside the satellite map into the offline fallback. */
class Fallback extends Component<{ onError: () => void; children: ReactNode }, { failed: boolean }> {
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

/**
 * The trip's map: satellite imagery with 3D terrain when the user has allowed
 * online maps and they load, else Trove's offline map. Trove works offline
 * first, so online maps are asked for once, and every failure lands back on
 * the offline map rather than an empty box.
 */
export function TripMap({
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
  const [pref, setPrefState] = useState<Pref>(readPref);
  const [online, setOnline] = useState(() => navigator.onLine);
  const [failed, setFailed] = useState(false);

  const setPref = (p: Pref) => {
    if (p) localStorage.setItem(PREF_KEY, p);
    setPrefState(p);
    setFailed(false);
  };

  useEffect(() => {
    const up = () => {
      setOnline(true);
      setFailed(false);
    };
    const down = () => setOnline(false);
    window.addEventListener("online", up);
    window.addEventListener("offline", down);
    return () => {
      window.removeEventListener("online", up);
      window.removeEventListener("offline", down);
    };
  }, []);

  const satellite = pref === "on" && online && !failed;
  const offlineMap = <OfflineTripMap trip={trip} home={home} selectedDay={selectedDay} onSelectDay={onSelectDay} />;

  return (
    <div className="trip-map">
      {offlineMap}
      {satellite && (
        <Fallback key={trip.id} onError={() => setFailed(true)}>
          <Suspense fallback={null}>
            <SatelliteMap trip={trip} selectedDay={selectedDay} onSelectDay={onSelectDay} onFail={() => setFailed(true)} />
          </Suspense>
        </Fallback>
      )}

      <div className="seg trip-map-mode" role="radiogroup" aria-label="Map style">
        <button
          role="radio"
          aria-checked={pref === "on"}
          className={`seg-item${pref === "on" ? " on" : ""}`}
          onClick={() => setPref("on")}
        >
          Satellite
        </button>
        <button
          role="radio"
          aria-checked={pref !== "on"}
          className={`seg-item${pref !== "on" ? " on" : ""}`}
          onClick={() => setPref("off")}
        >
          Offline
        </button>
      </div>

      {pref === null && (
        <section className="trip-map-ask" aria-labelledby="sat-ask-title">
          <Icon name="globe" size={20} className="trip-map-ask-icon" />
          <div>
            <h3 id="sat-ask-title">See trips in 3D satellite?</h3>
            <p>
              The imagery loads from Esri and the terrain from AWS while you’re online, so they can
              tell roughly where your trips were. Your photos never leave this Mac, and the offline
              map is always there.
            </p>
            <div className="trip-map-ask-actions">
              <button className="btn primary" onClick={() => setPref("on")}>
                Use Satellite Maps
              </button>
              <button className="btn" onClick={() => setPref("off")}>
                Keep Offline
              </button>
            </div>
          </div>
        </section>
      )}

      {pref === "on" && !satellite && (
        <div className="trip-map-note" role="status">
          {online ? "Satellite maps didn’t load, so this is the offline map." : "You’re offline, so this is the offline map."}
          {online && (
            <button className="link-btn" onClick={() => setFailed(false)}>
              Try Again
            </button>
          )}
        </div>
      )}
    </div>
  );
}
