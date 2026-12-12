import { useEffect, useRef, useState } from "react";

/**
 * How long the current step of a run has left, from the pace it has kept.
 *
 * Progress arrives in batches (Vision reports every 128 photos), so the pace
 * is measured over the last couple of minutes rather than between two events,
 * and the answer counts down between events instead of sitting still until the
 * next batch lands. Nothing is guessed until there are 8 seconds and some
 * progress to go on: until then the answer is `null`, read as "Estimating".
 */
const WINDOW_MS = 120_000;
const MIN_SPAN_MS = 8_000;
const TICK_MS = 5_000;

interface Sample {
  t: number;
  done: number;
}

export function useRunEta(step: string | null, done: number, total: number | null): number | null {
  const samples = useRef<Sample[]>([]);
  const stepRef = useRef<string | null>(null);
  const [now, setNow] = useState(() => performance.now());

  // A new step, run or total starts the measurement again.
  if (stepRef.current !== step) {
    stepRef.current = step;
    samples.current = [];
  }

  useEffect(() => {
    if (step === null) return;
    const t = performance.now();
    const list = samples.current;
    const last = list[list.length - 1];
    if (!last || done !== last.done) list.push({ t, done });
    // Keep the window, plus the sample just before it so the span stays full.
    while (list.length > 2 && t - list[1].t > WINDOW_MS) list.shift();
    setNow(t);
  }, [step, done]);

  useEffect(() => {
    if (step === null) return;
    const id = window.setInterval(() => setNow(performance.now()), TICK_MS);
    return () => window.clearInterval(id);
  }, [step]);

  if (step === null || total === null || total <= 0) return null;
  const list = samples.current;
  if (list.length < 2) return null;
  const first = list[0];
  const last = list[list.length - 1];
  const span = last.t - first.t;
  const moved = last.done - first.done;
  if (span < MIN_SPAN_MS || moved <= 0) return null;
  const left = Math.max(0, total - last.done);
  const atLast = (left / moved) * span;
  // Count down since the last batch, but never claim it's done when it isn't.
  return Math.max(left > 0 ? 30_000 : 0, atLast - (now - last.t));
}

/** `25 min`, `1 hr 5 min`, `11 hr`, `2 days 3 hr`: coarse on purpose. */
export function formatLeft(ms: number): string {
  const exact = Math.ceil(ms / 60_000);
  if (exact <= 1) return "Under 1 min";
  if (exact < 10) return `${exact} min`;
  // Round first, then pick the unit, so 58 min reads "1 hr", not "60 min".
  const mins = exact < 600 ? Math.round(exact / 5) * 5 : Math.round(exact / 60) * 60;
  if (mins < 60) return `${mins} min`;
  const hrs = Math.floor(mins / 60);
  const m = mins % 60;
  if (hrs < 24) return m ? `${hrs} hr ${m} min` : `${hrs} hr`;
  const days = Math.floor(hrs / 24);
  const h = hrs % 24;
  return `${days} ${days === 1 ? "day" : "days"}${h ? ` ${h} hr` : ""}`;
}
