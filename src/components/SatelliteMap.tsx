/**
 * A trip on satellite imagery with 3D terrain. Loaded on demand (it pulls in
 * MapLibre GL), and only once the user has allowed online maps: the imagery
 * and elevation come from Esri and AWS, so those services learn roughly where
 * the trip was. Photos themselves never leave the Mac.
 *
 * Any sign that the map can't load — no WebGL, no imagery tile within a few
 * seconds, repeated tile errors — calls `onFail`, and the trip falls back to
 * the offline map.
 */
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import maplibregl, { type LngLatBoundsLike, type StyleSpecification } from "maplibre-gl";
import "maplibre-gl/dist/maplibre-gl.css";
import type { TripDetail } from "../types";
import { AssetThumb } from "./AssetThumb";

const STYLE: StyleSpecification = {
  version: 8,
  sources: {
    imagery: {
      type: "raster",
      tiles: ["https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}"],
      tileSize: 256,
      maxzoom: 18,
      attribution: "Imagery © Esri, Maxar, Earthstar Geographics",
    },
    labels: {
      type: "raster",
      tiles: [
        "https://server.arcgisonline.com/ArcGIS/rest/services/Reference/World_Boundaries_and_Places/MapServer/tile/{z}/{y}/{x}",
      ],
      tileSize: 256,
      maxzoom: 18,
    },
    dem: {
      type: "raster-dem",
      tiles: ["https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png"],
      tileSize: 256,
      maxzoom: 14,
      encoding: "terrarium",
      attribution: "Terrain: Mapzen, AWS Open Data",
    },
  },
  layers: [
    // Toned down a little, so the warm route and the photos carry the picture.
    {
      id: "imagery",
      type: "raster",
      source: "imagery",
      paint: { "raster-saturation": -0.25, "raster-contrast": 0.1, "raster-brightness-max": 0.78 },
    },
    { id: "labels", type: "raster", source: "labels", paint: { "raster-opacity": 0.6 } },
  ],
  // A night sky: the horizon fades into dark rather than a pale haze.
  sky: {
    "sky-color": "#04060b",
    "horizon-color": "#1a2a42",
    "fog-color": "#0b1322",
    "sky-horizon-blend": 0.5,
    "horizon-fog-blend": 0.5,
    "fog-ground-blend": 0.88,
    "atmosphere-blend": 0.7,
  },
};

// MapLibre parses hex, not oklch. Amber glow, a warm halo, a near-white core.
const GLOW = "#ff9a3c";
const AMBER = "#ffc46b";
const CORE = "#fff1d2";
const PITCH = 60;
const BEARING = -14;
/** Height of the line from a photo card down to its spot; matches `.sat-photo::after`. */
const STEM = 22;
const reduceMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/** A flight as a gentle arc rather than a ruler line: bowed to one side by a fifth of its length. */
export function arc(a: [number, number], b: [number, number], steps = 24): [number, number][] {
  const [dx, dy] = [b[0] - a[0], b[1] - a[1]];
  const c: [number, number] = [(a[0] + b[0]) / 2 - dy * 0.2, (a[1] + b[1]) / 2 + dx * 0.2];
  const out: [number, number][] = [];
  for (let i = 0; i <= steps; i++) {
    const t = i / steps;
    const u = 1 - t;
    out.push([u * u * a[0] + 2 * u * t * c[0] + t * t * b[0], u * u * a[1] + 2 * u * t * c[1] + t * t * b[1]]);
  }
  return out;
}

function routeData(trip: TripDetail): GeoJSON.FeatureCollection {
  const features: GeoJSON.Feature[] = [];
  const r = trip.route;
  for (let i = 1; i < r.length; i++) {
    const a: [number, number] = [r[i - 1].lon, r[i - 1].lat];
    const b: [number, number] = [r[i].lon, r[i].lat];
    features.push({
      type: "Feature",
      properties: { day: r[i].day, flight: r[i].flight },
      geometry: { type: "LineString", coordinates: r[i].flight ? arc(a, b) : [a, b] },
    });
  }
  for (const p of r) {
    features.push({ type: "Feature", properties: { day: p.day, stop: true }, geometry: { type: "Point", coordinates: [p.lon, p.lat] } });
  }
  return { type: "FeatureCollection", features };
}

function boundsOf(trip: TripDetail, day: number | null): LngLatBoundsLike | null {
  const pts = day === null ? trip.route : trip.route.filter((p) => p.day === day);
  if (!pts.length) return null;
  const lons = pts.map((p) => p.lon);
  const lats = pts.map((p) => p.lat);
  return [
    [Math.min(...lons), Math.min(...lats)],
    [Math.max(...lons), Math.max(...lats)],
  ];
}

/** Opacity for route features: the selected day bright, the rest faded. */
const dimmed = (day: number | null, on: number, off: number) =>
  (day === null ? on : ["case", ["==", ["get", "day"], day], on, off]) as maplibregl.ExpressionSpecification;

export default function SatelliteMap({
  trip,
  selectedDay,
  onSelectDay,
  onFail,
}: {
  trip: TripDetail;
  selectedDay: number | null;
  onSelectDay: (day: number | null) => void;
  onFail: () => void;
}) {
  const el = useRef<HTMLDivElement>(null);
  const mapRef = useRef<maplibregl.Map | null>(null);
  const [ready, setReady] = useState(false);
  // The offline map shows underneath until real imagery arrives.
  const [visible, setVisible] = useState(false);
  const [pins, setPins] = useState<{ day: number; el: HTMLElement }[]>([]);
  const failRef = useRef(onFail);
  failRef.current = onFail;
  const selectRef = useRef(onSelectDay);
  selectRef.current = onSelectDay;

  // One map per trip.
  useEffect(() => {
    const container = el.current;
    const bounds = boundsOf(trip, null);
    if (!container || !bounds) return;
    let map: maplibregl.Map;
    try {
      map = new maplibregl.Map({
        container,
        style: STYLE,
        bounds,
        fitBoundsOptions: { padding: 72, maxZoom: 13 },
        pitch: PITCH,
        bearing: BEARING,
        maxPitch: 80,
        attributionControl: { compact: true },
        fadeDuration: 150,
      });
    } catch {
      failRef.current();
      return;
    }
    mapRef.current = map;
    map.addControl(new maplibregl.NavigationControl({ visualizePitch: true }), "bottom-right");

    // Give up on the imagery quickly when it clearly isn't coming.
    let gotImagery = false;
    let errors = 0;
    const fail = () => {
      if (!gotImagery) failRef.current();
    };
    // Generous, because the offline map stays up meanwhile: on a slow
    // connection the first tiles can take a while.
    const timer = window.setTimeout(fail, 20000);
    map.on("sourcedata", (e) => {
      if (e.sourceId === "imagery" && e.tile && !gotImagery) {
        gotImagery = true;
        setVisible(true);
      }
    });
    map.on("error", () => {
      errors += 1;
      if (errors >= 4) fail();
    });

    map.on("load", () => {
      map.addSource("route", { type: "geojson", data: routeData(trip) });
      const lines = ["==", ["geometry-type"], "LineString"] as maplibregl.FilterSpecification;
      const ground = ["all", lines, ["!", ["get", "flight"]]] as maplibregl.FilterSpecification;
      const width = (lo: number, hi: number) =>
        ["interpolate", ["linear"], ["zoom"], 4, lo, 13, hi] as maplibregl.ExpressionSpecification;
      map.addLayer({
        id: "route-halo",
        type: "line",
        source: "route",
        filter: ground,
        layout: { "line-cap": "round", "line-join": "round" },
        paint: { "line-color": GLOW, "line-width": width(12, 24), "line-blur": width(8, 14), "line-opacity": 0.55 },
      });
      map.addLayer({
        id: "route-glow",
        type: "line",
        source: "route",
        filter: ground,
        layout: { "line-cap": "round", "line-join": "round" },
        paint: { "line-color": AMBER, "line-width": width(4, 6), "line-blur": 1, "line-opacity": 1 },
      });
      map.addLayer({
        id: "route",
        type: "line",
        source: "route",
        filter: ground,
        layout: { "line-cap": "round", "line-join": "round" },
        paint: { "line-color": CORE, "line-width": width(1.5, 2.5) },
      });
      map.addLayer({
        id: "route-flight",
        type: "line",
        source: "route",
        filter: ["all", lines, ["get", "flight"]] as maplibregl.FilterSpecification,
        layout: { "line-cap": "round" },
        paint: { "line-color": AMBER, "line-width": 1.6, "line-dasharray": [1, 2.5], "line-opacity": 0.85 },
      });
      map.addLayer({
        id: "stops-halo",
        type: "circle",
        source: "route",
        filter: ["==", ["geometry-type"], "Point"],
        paint: { "circle-radius": 8, "circle-color": GLOW, "circle-blur": 1, "circle-opacity": 0.5 },
      });
      map.addLayer({
        id: "stops",
        type: "circle",
        source: "route",
        filter: ["==", ["geometry-type"], "Point"],
        paint: { "circle-radius": 2.75, "circle-color": CORE },
      });
      try {
        map.setTerrain({ source: "dem", exaggeration: 1.4 });
      } catch {
        // Flat imagery is still a good map.
      }
      setReady(true);
    });

    // A photo from each day, standing where the day began.
    const firstOfDay = new Map<number, [number, number]>();
    for (const p of trip.route) if (!firstOfDay.has(p.day)) firstOfDay.set(p.day, [p.lon, p.lat]);
    const made: { day: number; el: HTMLElement }[] = [];
    const markers: maplibregl.Marker[] = [];
    trip.days.forEach((d, day) => {
      const at = firstOfDay.get(day);
      if (!at || !d.coverPath) return;
      const pin = document.createElement("button");
      pin.className = "sat-photo";
      pin.setAttribute("aria-label", `Day ${day + 1}${d.places[0] ? `, ${d.places[0]}` : ""}`);
      pin.addEventListener("click", (e) => {
        e.stopPropagation();
        selectRef.current(day);
      });
      markers.push(
        new maplibregl.Marker({
          element: pin,
          anchor: "bottom",
          // Lift the card by its stem's height so the stem ends on the spot.
          offset: [0, -STEM],
          // In valleys the terrain check marks nearly every photo as hidden
          // behind a ridge and fades it to 20%; the photos are the point.
          opacityWhenCovered: "1",
        })
          .setLngLat(at)
          .addTo(map)
      );
      made.push({ day, el: pin });
    });
    setPins(made);

    const ro = new ResizeObserver(() => map.resize());
    ro.observe(container);

    return () => {
      window.clearTimeout(timer);
      ro.disconnect();
      markers.forEach((m) => m.remove());
      map.remove();
      mapRef.current = null;
      setReady(false);
      setVisible(false);
      setPins([]);
    };
  }, [trip]);

  // Fly to the chosen day, or back out to the whole trip.
  const first = useRef(true);
  useEffect(() => {
    const map = mapRef.current;
    if (!map || !ready) return;
    for (const [id, on, off] of [
      ["route", 1, 0.35],
      ["route-flight", 0.85, 0.25],
      ["route-glow", 1, 0.2],
      ["route-halo", 0.55, 0.08],
    ] as const)
      map.setPaintProperty(id, "line-opacity", dimmed(selectedDay, on, off));
    map.setPaintProperty("stops", "circle-opacity", dimmed(selectedDay, 1, 0.3));
    map.setPaintProperty("stops-halo", "circle-opacity", dimmed(selectedDay, 0.5, 0.08));
    pins.forEach((p) => p.el.classList.toggle("on", p.day === selectedDay));

    if (first.current) {
      first.current = false;
      if (selectedDay === null) return;
    }
    const b = boundsOf(trip, selectedDay);
    if (!b) return;
    const cam = map.cameraForBounds(b, { padding: 90 });
    if (!cam) return;
    map.flyTo({
      center: cam.center,
      zoom: Math.min(cam.zoom ?? 12, selectedDay === null ? 13 : 14.5),
      pitch: PITCH,
      bearing: map.getBearing(),
      duration: reduceMotion() ? 0 : 1400,
      essential: false,
    });
  }, [selectedDay, ready, trip, pins]);

  const day = (i: number) => trip.days[i];
  return (
    // MapLibre adds its own classes to the element it draws in, so that is an
    // inner div React never re-renders a className onto.
    <div className={`sat-map${visible ? " shown" : ""}`} aria-hidden={!visible}>
      <div className="sat-map-canvas" ref={el} />
      {pins.map((p) =>
        createPortal(
          <>
            {/* MapLibre positions the button with an inline transform, so any
                scaling happens on this card inside it. */}
            <span className="sat-photo-card">
              <span className="sat-photo-frame">
                <AssetThumb path={day(p.day).coverPath!} kind={day(p.day).coverKind ?? "image"} size={256} className="sat-photo-img" />
                {day(p.day).places[0] && <span className="sat-photo-place">{day(p.day).places[0]}</span>}
              </span>
              <span className="sat-photo-day">{p.day + 1}</span>
            </span>
            <span className="sat-photo-spot" aria-hidden />
          </>,
          p.el,
          `pin-${p.day}`
        )
      )}
    </div>
  );
}
