/**
 * The share card: a 1080×1920 poster of where the photos were taken, drawn
 * on a canvas. It carries no coordinates and no photos: places are lights on
 * NASA's night Earth, labelled with town names only, and nothing within
 * 40 km of home is drawn, so the card never shows where you live.
 */
import nightUrl from "./assets/night-earth.jpg";
// The PNG, not app-icon.svg: an SVG drawn to a canvas can taint it in older WebKit, which would break saving the card.
import iconUrl from "../src-tauri/icons/128x128@2x.png";
import type { GlobeRoute, TravelOverview } from "./types";

export const CARD_W = 1080;
export const CARD_H = 1920;

/** Nothing this close to home goes on the card (the trips' own home radius). */
const HOME_KM = 40;
const FONT = `-apple-system, BlinkMacSystemFont, "SF Pro Display", "Helvetica Neue", sans-serif`;
const INK = "#f4f1ea";
const DIM = "rgba(244, 241, 234, 0.58)";
const AMBER = "#ffbf69";
const MAP = { x: 60, y: 360, w: 960, h: 920, r: 36 };

const images = new Map<string, Promise<HTMLImageElement>>();
function loadImage(url: string) {
  let p = images.get(url);
  if (!p) {
    p = new Promise((resolve, reject) => {
      const img = new Image();
      img.onload = () => resolve(img);
      img.onerror = () => {
        images.delete(url);
        reject(new Error(`image ${url}`));
      };
      img.src = url;
    });
    images.set(url, p);
  }
  return p;
}

function km(a: { lat: number; lon: number }, b: { lat: number; lon: number }) {
  const r = Math.PI / 180;
  const h =
    Math.sin(((b.lat - a.lat) * r) / 2) ** 2 +
    Math.cos(a.lat * r) * Math.cos(b.lat * r) * Math.sin(((b.lon - a.lon) * r) / 2) ** 2;
  return 2 * 6371 * Math.asin(Math.sqrt(h));
}

/** Text with tracking, using the canvas property where the engine has it. */
function tracked(g: CanvasRenderingContext2D, text: string, x: number, y: number, em: number) {
  const px = parseFloat(g.font.match(/(\d+(?:\.\d+)?)px/)?.[1] ?? "16") * em;
  const spaced = g as CanvasRenderingContext2D & { letterSpacing?: string };
  if (typeof spaced.letterSpacing === "string") {
    spaced.letterSpacing = `${px}px`;
    g.fillText(text, x, y);
    spaced.letterSpacing = "0px";
    return;
  }
  for (const ch of text) {
    g.fillText(ch, x, y);
    x += g.measureText(ch).width + px;
  }
}

function roundRect(g: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number) {
  g.beginPath();
  g.moveTo(x + r, y);
  g.arcTo(x + w, y, x + w, y + h, r);
  g.arcTo(x + w, y + h, x, y + h, r);
  g.arcTo(x, y + h, x, y, r);
  g.arcTo(x, y, x + w, y, r);
  g.closePath();
}

const fmt = (n: number) => Math.round(n).toLocaleString();
/** "Leh, Jun 2025" → "Leh". */
const placeOf = (name: string) => name.split(/[,·(]/)[0].trim();

/** The part of the world the trips cover, as a crop of the equirectangular map. */
function frame(points: { lat: number; lon: number }[]) {
  let s = 90, n = -90, w = 180, e = -180;
  for (const p of points) {
    s = Math.min(s, p.lat);
    n = Math.max(n, p.lat);
    w = Math.min(w, p.lon);
    e = Math.max(e, p.lon);
  }
  if (!points.length) [s, n, w, e] = [-60, 75, -180, 180];
  const midLat = (s + n) / 2;
  const squash = Math.max(0.3, Math.cos((midLat * Math.PI) / 180));
  // Pad, keep a sensible minimum, then match the map box's shape (lon degrees
  // are narrower than lat degrees away from the equator).
  let latSpan = Math.max(10, (n - s) * 1.35);
  let lonSpan = Math.max(10 / squash, (e - w) * 1.35);
  const aspect = MAP.w / MAP.h;
  if (lonSpan * squash < latSpan * aspect) lonSpan = (latSpan * aspect) / squash;
  else latSpan = (lonSpan * squash) / aspect;
  latSpan = Math.min(latSpan, 170);
  lonSpan = Math.min(lonSpan, 360);
  const cLat = Math.max(-85 + latSpan / 2, Math.min(85 - latSpan / 2, midLat));
  const cLon = (w + e) / 2;
  return { north: cLat + latSpan / 2, west: cLon - lonSpan / 2, latSpan, lonSpan };
}

export interface CardInput {
  data: TravelOverview;
  year: number | null;
}

export async function drawShareCard(canvas: HTMLCanvasElement, { data, year }: CardInput) {
  canvas.width = CARD_W;
  canvas.height = CARD_H;
  const g = canvas.getContext("2d")!;
  const [img, icon] = await Promise.all([loadImage(nightUrl), loadImage(iconUrl)]);
  const home = data.home;
  const away = (p: { lat: number; lon: number }) => !home || km(p, home) > HOME_KM;

  // Background: near-black with a faint warm bloom behind the map.
  g.fillStyle = "#07080c";
  g.fillRect(0, 0, CARD_W, CARD_H);
  const bloom = g.createRadialGradient(540, 820, 40, 540, 820, 900);
  bloom.addColorStop(0, "rgba(255, 170, 70, 0.10)");
  bloom.addColorStop(1, "rgba(255, 170, 70, 0)");
  g.fillStyle = bloom;
  g.fillRect(0, 0, CARD_W, CARD_H);

  // Title.
  g.textBaseline = "alphabetic";
  g.fillStyle = DIM;
  g.font = `600 26px ${FONT}`;
  tracked(g, "WHERE I WENT", 72, 128, 0.16);
  g.fillStyle = INK;
  g.font = `700 150px ${FONT}`;
  tracked(g, year ? String(year) : "All Time", 64, 280, -0.03);

  // The map: the night Earth cropped to the trips, with the places lit.
  const glows = data.glows.filter(away);
  const routes: GlobeRoute[] = data.routes.map((r) => {
    const keep = r.points.map((p) => away({ lat: p[0], lon: p[1] }));
    return {
      ...r,
      points: r.points.filter((_, i) => keep[i]),
      flights: r.flights.filter((_, i) => keep[i]),
    };
  });
  const pts = [
    ...glows.map((g) => ({ lat: g.lat, lon: g.lon })),
    ...routes.flatMap((r) => r.points.map((p) => ({ lat: p[0], lon: p[1] }))),
  ];
  const f = frame(pts);
  const toXY = (lat: number, lon: number): [number, number] => [
    MAP.x + ((lon - f.west) / f.lonSpan) * MAP.w,
    MAP.y + ((f.north - lat) / f.latSpan) * MAP.h,
  ];

  g.save();
  roundRect(g, MAP.x, MAP.y, MAP.w, MAP.h, MAP.r);
  g.clip();
  g.fillStyle = "#05060a";
  g.fillRect(MAP.x, MAP.y, MAP.w, MAP.h);
  // Draw the crop; wrap across the date line when it runs past ±180°.
  const sx = (lon: number) => ((lon + 180) / 360) * img.width;
  const sy = ((90 - f.north) / 180) * img.height;
  const sh = (f.latSpan / 180) * img.height;
  for (const shift of [-360, 0, 360]) {
    const west = f.west + shift;
    const x0 = Math.max(-180, west);
    const x1 = Math.min(180, west + f.lonSpan);
    if (x1 <= x0) continue;
    const dx = MAP.x + ((x0 - west) / f.lonSpan) * MAP.w;
    const dw = ((x1 - x0) / f.lonSpan) * MAP.w;
    g.drawImage(img, sx(x0), sy, sx(x1) - sx(x0), sh, dx, MAP.y, dw, MAP.h);
  }
  // Calm the satellite lights so the photo lights stand out.
  g.fillStyle = "rgba(5, 7, 14, 0.42)";
  g.fillRect(MAP.x, MAP.y, MAP.w, MAP.h);

  g.globalCompositeOperation = "lighter";
  // Routes: ground as a warm thread, flights as dashed arcs.
  for (const r of routes) {
    for (let i = 1; i < r.points.length; i++) {
      const [ax, ay] = toXY(r.points[i - 1][0], r.points[i - 1][1]);
      const [bx, by] = toXY(r.points[i][0], r.points[i][1]);
      g.beginPath();
      g.moveTo(ax, ay);
      if (r.flights[i]) {
        const mx = (ax + bx) / 2;
        const my = (ay + by) / 2 - Math.hypot(bx - ax, by - ay) * 0.22;
        g.quadraticCurveTo(mx, my, bx, by);
        g.setLineDash([6, 10]);
        g.strokeStyle = "rgba(255, 210, 150, 0.55)";
        g.lineWidth = 2.5;
      } else {
        g.lineTo(bx, by);
        g.setLineDash([]);
        g.strokeStyle = "rgba(255, 180, 90, 0.75)";
        g.lineWidth = 3;
      }
      g.stroke();
    }
  }
  g.setLineDash([]);
  // Places: a soft halo and a hot core, sized by how many photos.
  for (const p of glows) {
    const [x, y] = toXY(p.lat, p.lon);
    const r = 16 + 7 * Math.log2(1 + p.n);
    const halo = g.createRadialGradient(x, y, 0, x, y, r);
    halo.addColorStop(0, "rgba(255, 236, 200, 0.95)");
    halo.addColorStop(0.18, "rgba(255, 190, 105, 0.7)");
    halo.addColorStop(0.5, "rgba(255, 140, 50, 0.16)");
    halo.addColorStop(1, "rgba(255, 140, 50, 0)");
    g.fillStyle = halo;
    g.beginPath();
    g.arc(x, y, r, 0, Math.PI * 2);
    g.fill();
  }
  g.globalCompositeOperation = "source-over";

  // Labels: each trip's place, at the point farthest from home, without overlaps.
  g.font = `600 28px ${FONT}`;
  g.textBaseline = "middle";
  const placed: { x: number; y: number; w: number }[] = [];
  for (const r of routes) {
    if (placed.length >= 7 || !r.points.length) continue;
    const far = home
      ? r.points.reduce((a, b) => (km({ lat: b[0], lon: b[1] }, home) > km({ lat: a[0], lon: a[1] }, home) ? b : a))
      : r.points[Math.floor(r.points.length / 2)];
    const text = placeOf(r.name).toUpperCase();
    const [x, y] = toXY(far[0], far[1]);
    const w = g.measureText(text).width + text.length * 2;
    // Clear of the brightest halo, on whichever side has room.
    const gap = 44;
    const lx = x + gap + w > MAP.x + MAP.w - 16 ? x - gap - w : x + gap;
    if (lx < MAP.x + 12 || y < MAP.y + 24 || y > MAP.y + MAP.h - 24) continue;
    if (placed.some((p) => Math.abs(p.y - y) < 40 && lx < p.x + p.w + 16 && lx + w > p.x - 16)) continue;
    g.fillStyle = "rgba(0, 0, 0, 0.55)";
    g.fillText(text, lx + 1, y + 2);
    g.fillStyle = INK;
    tracked(g, text, lx, y, 0.06);
    placed.push({ x: lx, y, w });
  }
  g.restore();
  // A hairline edge round the map.
  roundRect(g, MAP.x + 0.5, MAP.y + 0.5, MAP.w - 1, MAP.h - 1, MAP.r);
  g.strokeStyle = "rgba(255, 255, 255, 0.12)";
  g.lineWidth = 1;
  g.stroke();

  // Numbers: two by two under the map.
  const t = data.totals;
  const top = data.visited[0];
  const stats: [string, string, string?][] = [
    [fmt(t.kmGround + t.kmAir), "Travelled", "km"],
    [String(t.trips), t.trips === 1 ? "Trip" : "Trips"],
    t.countries === 1 && top && top.known.length > 1
      ? [`${top.regions.length}/${top.known.length}`, `States in ${top.country}`]
      : [String(t.countries), t.countries === 1 ? "Country" : "Countries"],
    data.highest
      ? [fmt(data.highest.value), "Highest photo", "m"]
      : [String(t.nights), t.nights === 1 ? "Night away" : "Nights away"],
  ];
  g.textBaseline = "alphabetic";
  stats.forEach(([value, label, unit], i) => {
    const x = 72 + (i % 2) * 480;
    const y = 1370 + Math.floor(i / 2) * 230;
    g.fillStyle = "rgba(255, 255, 255, 0.14)";
    g.fillRect(x, y, 420, 1);
    g.fillStyle = INK;
    g.font = `650 104px ${FONT}`;
    tracked(g, value, x - 4, y + 122, -0.02);
    if (unit) {
      const w = g.measureText(value).width - value.length * 2;
      g.fillStyle = AMBER;
      g.font = `600 40px ${FONT}`;
      g.fillText(unit, x + w + 10, y + 122);
    }
    g.fillStyle = DIM;
    g.font = `600 24px ${FONT}`;
    tracked(g, label.toUpperCase(), x, y + 172, 0.12);
  });

  // Footer, signed with the app icon. Its tile is the middle 80% of the image,
  // placed so it ends where the stat columns end and centres on the footer line.
  const ICON = 72;
  const right = 72 + 480 + 420;
  g.drawImage(icon, right - ICON * 0.9, 1848 - ICON / 2, ICON, ICON);
  g.fillStyle = "rgba(244, 241, 234, 0.4)";
  g.font = `500 24px ${FONT}`;
  tracked(g, `${fmt(t.located)} photos · made on my Mac with Trove · nothing uploaded`, 72, 1856, 0.02);
}
