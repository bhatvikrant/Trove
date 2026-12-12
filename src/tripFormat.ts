/** Formatting shared by the Trips list and a trip's page. */

const MONTH = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const WEEKDAY = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/** `YYYY-MM-DD` → its parts, without going through a time zone. */
function parts(d: string) {
  const [y, m, day] = d.split("-").map(Number);
  return { y, m, day };
}

/** "14–17 Mar 2026", "28 Feb – 3 Mar 2026", "30 Dec 2025 – 2 Jan 2026". */
export function dateRange(start: string, end: string): string {
  const a = parts(start);
  const b = parts(end);
  if (start === end) return `${a.day} ${MONTH[a.m - 1]} ${a.y}`;
  if (a.y !== b.y) return `${a.day} ${MONTH[a.m - 1]} ${a.y} – ${b.day} ${MONTH[b.m - 1]} ${b.y}`;
  if (a.m !== b.m) return `${a.day} ${MONTH[a.m - 1]} – ${b.day} ${MONTH[b.m - 1]} ${b.y}`;
  return `${a.day}–${b.day} ${MONTH[a.m - 1]} ${a.y}`;
}

/** "Sat 14 Mar". */
export function dayLabel(date: string): string {
  const { y, m, day } = parts(date);
  const wd = new Date(Date.UTC(y, m - 1, day)).getUTCDay();
  return `${WEEKDAY[wd]} ${day} ${MONTH[m - 1]}`;
}

export function km(n: number): string {
  if (n < 1) return "under 1 km";
  return `${Math.round(n).toLocaleString()} km`;
}

export function nights(n: number): string {
  if (n === 0) return "Day trip";
  return `${n} ${n === 1 ? "night" : "nights"}`;
}

export function metres(n: number): string {
  return `${Math.round(n).toLocaleString()} m`;
}

export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n.toLocaleString()} ${n === 1 ? one : many}`;
}

/** The year a trip started in, for grouping. */
export function yearOf(date: string): number {
  return parts(date).y;
}
