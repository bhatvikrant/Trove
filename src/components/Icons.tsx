/**
 * One icon set for the whole app: 24-unit grid, 1.6 stroke, round joins —
 * drawn to sit next to SF text the way SF Symbols do. Colour comes from
 * `currentColor`, so a parent decides tint (the sidebar's accent blue, a
 * toolbar's secondary grey).
 */
import type { SVGProps } from "react";

export type IconName =
  | "library"
  | "heart"
  | "heartFill"
  | "recent"
  | "map"
  | "video"
  | "screenshot"
  | "people"
  | "paw"
  | "photo"
  | "audio"
  | "pdf"
  | "calendar"
  | "duplicates"
  | "sort"
  | "trash"
  | "folder"
  | "gear"
  | "search"
  | "play"
  | "filter"
  | "chevronLeft"
  | "chevronRight"
  | "chevronDown"
  | "info"
  | "close"
  | "copy"
  | "reveal"
  | "sidebar"
  | "refresh"
  | "minus"
  | "plus"
  | "globe"
  | "pause"
  | "fullscreen"
  | "person"
  | "camera"
  | "desktop"
  | "drive"
  | "download"
  | "file"
  | "check"
  | "recover"
  | "clock"
  | "home"
  | "pin"
  | "suitcase"
  | "plane"
  | "mountain"
  | "eyeOff"
  | "share";

const PATHS: Record<IconName, JSX.Element> = {
  library: (
    <>
      <rect x="3" y="6" width="15" height="14" rx="2.5" />
      <path d="M6.5 3.5h11A3 3 0 0 1 20.5 6.5v10" />
      <path d="m3.5 17 4-4 3.5 3.5 2.5-2.5 4 4" />
      <circle cx="13.2" cy="10" r="1.3" />
    </>
  ),
  heart: <path d="M12 20s-7.5-4.6-7.5-10.2A4.3 4.3 0 0 1 12 7.4a4.3 4.3 0 0 1 7.5 2.4C19.5 15.4 12 20 12 20Z" />,
  heartFill: (
    <path
      d="M12 20s-7.5-4.6-7.5-10.2A4.3 4.3 0 0 1 12 7.4a4.3 4.3 0 0 1 7.5 2.4C19.5 15.4 12 20 12 20Z"
      fill="currentColor"
    />
  ),
  recent: (
    <>
      <path d="M12 3.5v10" />
      <path d="m8 9.8 4 3.9 4-3.9" />
      <path d="M4.5 14.5v2.5a3 3 0 0 0 3 3h9a3 3 0 0 0 3-3v-2.5" />
    </>
  ),
  map: (
    <>
      <path d="m3.5 6.2 5.3-2.2 6.4 2.4 5.3-2.2v13.6l-5.3 2.2-6.4-2.4-5.3 2.2Z" />
      <path d="M8.8 4v13.6M15.2 6.4V20" />
    </>
  ),
  video: (
    <>
      <rect x="3" y="6" width="13" height="12" rx="2.5" />
      <path d="m16 10.5 5-3v9l-5-3" />
    </>
  ),
  screenshot: (
    <>
      <path d="M4 8V6.5A2.5 2.5 0 0 1 6.5 4H8M16 4h1.5A2.5 2.5 0 0 1 20 6.5V8M20 16v1.5a2.5 2.5 0 0 1-2.5 2.5H16M8 20H6.5A2.5 2.5 0 0 1 4 17.5V16" />
      <circle cx="12" cy="12" r="3" />
    </>
  ),
  people: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <circle cx="12" cy="10" r="3" />
      <path d="M6.5 18.2a6.5 6.5 0 0 1 11 0" />
    </>
  ),
  paw: (
    <>
      <ellipse cx="6.5" cy="10.5" rx="1.7" ry="2.2" />
      <ellipse cx="10" cy="6.5" rx="1.7" ry="2.2" />
      <ellipse cx="14" cy="6.5" rx="1.7" ry="2.2" />
      <ellipse cx="17.5" cy="10.5" rx="1.7" ry="2.2" />
      <path d="M12 12c-2.6 0-5 3.4-5 5.6 0 1.6 1.3 2.4 2.7 2.4 1 0 1.5-.5 2.3-.5s1.3.5 2.3.5c1.4 0 2.7-.8 2.7-2.4C17 15.4 14.6 12 12 12Z" />
    </>
  ),
  photo: (
    <>
      <rect x="3.5" y="4.5" width="17" height="15" rx="2.5" />
      <path d="m4 16.5 4.5-4.5 4 4 2.5-2.5 4.5 4.5" />
      <circle cx="15.5" cy="9" r="1.5" />
    </>
  ),
  audio: (
    <>
      <path d="M9 18V6l10-2v12" />
      <circle cx="6.5" cy="18" r="2.5" />
      <circle cx="16.5" cy="16" r="2.5" />
    </>
  ),
  pdf: (
    <>
      <path d="M14 3.5H7.5A2.5 2.5 0 0 0 5 6v12a2.5 2.5 0 0 0 2.5 2.5h9A2.5 2.5 0 0 0 19 18V8.5Z" />
      <path d="M14 3.5v5h5M8.5 13h7M8.5 16.5h5" />
    </>
  ),
  calendar: (
    <>
      <rect x="3.5" y="5" width="17" height="15.5" rx="2.5" />
      <path d="M3.5 10h17M8 3v4M16 3v4" />
    </>
  ),
  duplicates: (
    <>
      <rect x="8" y="8" width="12.5" height="12.5" rx="2.5" />
      <path d="M16 8V6a2.5 2.5 0 0 0-2.5-2.5H6A2.5 2.5 0 0 0 3.5 6v7.5A2.5 2.5 0 0 0 6 16h2" />
    </>
  ),
  trash: (
    <>
      <path d="M4 6.5h16M9.5 6.5V4.8c0-.7.6-1.3 1.3-1.3h2.4c.7 0 1.3.6 1.3 1.3v1.7" />
      <path d="m6 6.5.9 12a2.2 2.2 0 0 0 2.2 2h5.8a2.2 2.2 0 0 0 2.2-2l.9-12M10 11v5.5M14 11v5.5" />
    </>
  ),
  // A tray with an arrow into it: files sorted into the library.
  sort: (
    <>
      <path d="M3.5 14v3.5A2.5 2.5 0 0 0 6 20h12a2.5 2.5 0 0 0 2.5-2.5V14" />
      <path d="M3.5 14H8l1.3 2.2h5.4L16 14h4.5" />
      <path d="M12 3.5v8M8.5 8.2 12 11.7l3.5-3.5" />
    </>
  ),
  folder: <path d="M3.5 7.5A2.5 2.5 0 0 1 6 5h3.4a2 2 0 0 1 1.4.6l1.4 1.4H18a2.5 2.5 0 0 1 2.5 2.5v7.5A2.5 2.5 0 0 1 18 19.5H6A2.5 2.5 0 0 1 3.5 17Z" />,
  gear: (
    <>
      <circle cx="12" cy="12" r="3" />
      <path d="M19.4 15a1.6 1.6 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.6 1.6 0 0 0-1.8-.3 1.6 1.6 0 0 0-1 1.5V21a2 2 0 0 1-4 0v-.1a1.6 1.6 0 0 0-1-1.5 1.6 1.6 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.6 1.6 0 0 0 .3-1.8 1.6 1.6 0 0 0-1.5-1H3a2 2 0 0 1 0-4h.1a1.6 1.6 0 0 0 1.5-1 1.6 1.6 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.6 1.6 0 0 0 1.8.3H9a1.6 1.6 0 0 0 1-1.5V3a2 2 0 0 1 4 0v.1a1.6 1.6 0 0 0 1 1.5 1.6 1.6 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.6 1.6 0 0 0-.3 1.8V9a1.6 1.6 0 0 0 1.5 1H21a2 2 0 0 1 0 4h-.1a1.6 1.6 0 0 0-1.5 1Z" />
    </>
  ),
  search: (
    <>
      <circle cx="10.5" cy="10.5" r="6.5" />
      <path d="m15.5 15.5 5 5" />
    </>
  ),
  // Nudged 1px right of centre: a triangle's visual centre sits left of its box.
  play: <path d="M8.5 5.6v12.8a1 1 0 0 0 1.5.9l10-6.4a1 1 0 0 0 0-1.8l-10-6.4a1 1 0 0 0-1.5.9Z" fill="currentColor" stroke="none" />,
  filter: <path d="M4 6.5h16M7 12h10M10 17.5h4" />,
  chevronLeft: <path d="m14.5 5-7 7 7 7" />,
  chevronRight: <path d="m9.5 5 7 7-7 7" />,
  chevronDown: <path d="m6 9.5 6 6 6-6" />,
  info: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 11v5.5" />
      <circle cx="12" cy="7.8" r=".9" fill="currentColor" stroke="none" />
    </>
  ),
  close: <path d="M6.5 6.5l11 11M17.5 6.5l-11 11" />,
  copy: (
    <>
      <rect x="8.5" y="8.5" width="12" height="12" rx="2.5" />
      <path d="M15.5 8.5V6a2.5 2.5 0 0 0-2.5-2.5H6A2.5 2.5 0 0 0 3.5 6v7A2.5 2.5 0 0 0 6 15.5h2.5" />
    </>
  ),
  reveal: (
    <>
      <path d="M3.5 7.5A2.5 2.5 0 0 1 6 5h3.4a2 2 0 0 1 1.4.6l1.4 1.4H18a2.5 2.5 0 0 1 2.5 2.5v7.5A2.5 2.5 0 0 1 18 19.5H6A2.5 2.5 0 0 1 3.5 17Z" />
      <path d="m10.5 11 3 3-3 3" />
    </>
  ),
  sidebar: (
    <>
      <rect x="3" y="4.5" width="18" height="15" rx="3" />
      <path d="M9.5 4.5v15M5.5 8.5h1.5M5.5 11.5h1.5" />
    </>
  ),
  refresh: (
    <>
      <path d="M20 12a8 8 0 1 1-2.4-5.7" />
      <path d="M20 4v4.5h-4.5" />
    </>
  ),
  minus: <path d="M6 12h12" />,
  plus: <path d="M12 6v12M6 12h12" />,
  globe: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M3.5 12h17M12 3.5c2.3 2.4 3.5 5.2 3.5 8.5s-1.2 6.1-3.5 8.5c-2.3-2.4-3.5-5.2-3.5-8.5S9.7 5.9 12 3.5Z" />
    </>
  ),
  pause: <path d="M9 6.5v11M15 6.5v11" strokeWidth={2.2} />,
  fullscreen: <path d="M4.5 9V4.5H9M15 4.5h4.5V9M19.5 15v4.5H15M9 19.5H4.5V15" />,
  person: (
    <>
      <circle cx="12" cy="8.5" r="3.5" />
      <path d="M5 19.5c.8-3.4 3.7-5.5 7-5.5s6.2 2.1 7 5.5" />
    </>
  ),
  camera: (
    <>
      <path d="M4.5 8.5h2.2l1.1-2h8.4l1.1 2h2.2a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1h-15a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1Z" />
      <circle cx="12" cy="13" r="3.2" />
    </>
  ),
  desktop: (
    <>
      <rect x="3.5" y="4.5" width="17" height="11.5" rx="2" />
      <path d="M9 20h6M12 16v4" />
    </>
  ),
  drive: (
    <>
      <rect x="3.5" y="13" width="17" height="6.5" rx="2" />
      <path d="M5.5 13 8 5.5h8l2.5 7.5M16.5 16.25h.01" />
    </>
  ),
  download: <path d="M12 4.5v10m0 0-4-4m4 4 4-4M5 19.5h14" />,
  eyeOff: (
    <>
      <path d="M3.5 12s3-6 8.5-6 8.5 6 8.5 6-3 6-8.5 6-8.5-6-8.5-6Z" />
      <circle cx="12" cy="12" r="2.5" />
      <path d="m4.5 4.5 15 15" />
    </>
  ),
  share: (
    <path d="M12 14.5V4m0 0L8.5 7.5M12 4l3.5 3.5M8 10.5H7a2 2 0 0 0-2 2v5.5a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-5.5a2 2 0 0 0-2-2h-1" />
  ),
  file: (
    <>
      <path d="M13.5 3.5H7a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V9z" />
      <path d="M13.5 3.5V9H19" />
    </>
  ),
  check: <path d="m5.5 12.5 4 4 9-9" />,
  recover: (
    <>
      <path d="M9 14.5 4.5 10 9 5.5" />
      <path d="M4.5 10H15a5 5 0 0 1 0 10h-2.5" />
    </>
  ),
  clock: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 7.5V12l3 2" />
    </>
  ),
  home: (
    <>
      <path d="M4 10.5 12 4l8 6.5" />
      <path d="M6 9v9.5A1.5 1.5 0 0 0 7.5 20H10v-5.5h4V20h2.5a1.5 1.5 0 0 0 1.5-1.5V9" />
    </>
  ),
  pin: (
    <>
      <path d="M12 21s-6.5-6-6.5-11a6.5 6.5 0 0 1 13 0c0 5-6.5 11-6.5 11Z" />
      <circle cx="12" cy="10" r="2.3" />
    </>
  ),
  suitcase: (
    <>
      <rect x="4" y="7.5" width="16" height="12" rx="2.5" />
      <path d="M9 7.5V6a1.5 1.5 0 0 1 1.5-1.5h3A1.5 1.5 0 0 1 15 6v1.5M9 11v5M15 11v5" />
    </>
  ),
  plane: (
    <path d="M10.5 4.8a1.5 1.5 0 0 1 3 0V10l6.5 4v1.8l-6.5-2v4.4l2 1.5V21L12 20l-3.5 1v-1.3l2-1.5v-4.4l-6.5 2V14l6.5-4Z" />
  ),
  mountain: <path d="M3.5 19 10 8.5l3.3 5.2L15.5 11l5 8Z" />,
};

export function Icon({
  name,
  size = 16,
  ...rest
}: { name: IconName; size?: number } & Omit<SVGProps<SVGSVGElement>, "name">) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.6}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      {...rest}
    >
      {PATHS[name]}
    </svg>
  );
}
