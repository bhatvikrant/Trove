/**
 * Play My Year: the year's trips as one slideshow. An opening card, then for
 * each trip a title card over its cover and a handful of its photos, then a
 * closing card with the totals.
 */
import type { PlayerItem, TitleCard } from "./components/SlideshowPlayer";
import { dateRange, plural } from "./tripFormat";
import { DEFAULT_SLIDESHOW_CONFIG, type Asset, type ReelTrip, type SlideshowConfig, type TravelOverview } from "./types";

export const REEL_CONFIG: SlideshowConfig = {
  ...DEFAULT_SLIDESHOW_CONFIG,
  kinds: ["image"],
  durationSec: 3.5,
  shuffle: false,
  loop: false,
  crossfade: true,
  kenBurns: true,
  captions: true,
};

const TITLE_HOLD = 3.4;
const fmt = (n: number) => Math.round(n).toLocaleString();

let nextId = -1;
/** A title card: a slide of its own, over a photo when there is one. */
function card(title: TitleCard, cover: Asset | null, hold = TITLE_HOLD): PlayerItem {
  const base: Asset = cover ?? {
    id: 0,
    path: "",
    name: "",
    ext: null,
    kind: "other",
    size: 0,
    mtime: 0,
    captureTs: 0,
    year: 0,
    month: 0,
    day: 0,
    favorite: false,
  };
  // Title cards get their own ids so they never collide with a photo's.
  return { ...base, id: nextId--, people: [], place: null, title, hold };
}

export function buildReel(trips: ReelTrip[], data: TravelOverview, year: number | null): PlayerItem[] {
  const label = year ? String(year) : "All Time";
  const t = data.totals;
  const km = `${fmt(t.kmGround + t.kmAir)} km`;
  const out: PlayerItem[] = [
    card(
      {
        eyebrow: year ? "My Year in Photos" : "My Travels in Photos",
        heading: label,
        meta: `${plural(trips.length, "trip")} · ${km}`,
      },
      trips[0]?.cover ?? null,
      3
    ),
  ];
  trips.forEach((trip, i) => {
    out.push(
      card(
        {
          eyebrow: `Trip ${i + 1} of ${trips.length} · ${dateRange(trip.startDate, trip.endDate)}`,
          heading: trip.name,
          meta: [
            trip.nights > 0 ? plural(trip.nights, "night") : "A day out",
            `${fmt(trip.km)} km`,
            plural(trip.count, "photo"),
          ].join(" · "),
        },
        trip.cover
      )
    );
    out.push(...trip.photos);
  });
  const last = trips[trips.length - 1];
  out.push(
    card(
      {
        eyebrow: year ? `That Was ${year}` : "So Far",
        heading: `${km}`,
        meta: [
          plural(t.countries, "country", "countries"),
          plural(t.regions, "state or region", "states and regions"),
          plural(t.nights, "night") + " away",
        ].join(" · "),
      },
      last?.photos[last.photos.length - 1] ?? last?.cover ?? null,
      4.5
    )
  );
  return out;
}
