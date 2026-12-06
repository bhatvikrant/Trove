import type { QueryChip } from "../types";
import { Icon, type IconName } from "./Icons";

/** Which icon stands for each kind of constraint the query was read as. */
function iconFor(c: QueryChip): IconName {
  switch (c.kind) {
    case "date":
      return "calendar";
    case "place":
      return "pin";
    case "person":
      return "person";
    case "camera":
      return "camera";
    case "favourite":
      return "heart";
    case "text":
      return "search";
    case "media":
      return c.label === "Videos"
        ? "video"
        : c.label === "Screenshots"
          ? "screenshot"
          : c.label === "Audio"
            ? "audio"
            : c.label === "PDFs"
              ? "pdf"
              : "photo";
  }
}

/**
 * What the search box made of a sentence.
 *
 * A natural-language query quietly turns into filters — "in Bangalore" cuts the
 * library to one city — and a grid that has been narrowed has to say what
 * narrowed it. These chips are a read-out, not controls: the query text is
 * where they came from and the only place to change them, so they carry no
 * remove buttons and aren't focusable.
 */
export function QueryReading({
  understood,
  phrase,
}: {
  understood: QueryChip[];
  phrase: string | null;
}) {
  // Nothing was read out of the query beyond the words themselves: the grid
  // needs no explanation, and a row saying so would be noise.
  if (understood.length === 0) return null;

  return (
    <div className="query-reading" aria-live="polite">
      <span className="qr-label">Searching</span>
      {understood.map((c, i) => (
        <span key={`${c.kind}:${c.label}:${i}`} className="qr-chip" data-kind={c.kind}>
          <Icon name={iconFor(c)} size={11} />
          {c.label}
        </span>
      ))}
      {phrase && <span className="qr-phrase">matching “{phrase}”</span>}
    </div>
  );
}
