# Logo

Trove's logo is **Snapshot**: an instant print taped to a night-blue tile. The photo on the print shows a keyhole with a sunset behind it, and "trove" is handwritten on the print's bottom edge.

- `app-icon.svg` is the master. `node scripts/gen-icon.mjs` renders it to `app-icon.png` with headless Chrome, and `npx tauri icon app-icon.png` makes every platform size in `src-tauri/icons/`.
- The welcome screen (`src/components/EmptyState.tsx`) and the browser favicon use `app-icon.svg` itself, so they can't drift from the Dock.
- The share card (`src/shareCard.ts`) signs its footer with `src-tauri/icons/128x128@2x.png`. It uses the PNG because an SVG drawn to a canvas can taint it in older WebKit, which would break saving the card.
- `docs/social-preview.png` is the repo's GitHub social preview, rendered from `scripts/social-preview.html` by the same script. GitHub has no API for it: upload it under Settings → General → Social preview.
- The README's "offline & private" badge uses the tile navy, `#1A3453`.
- The artwork sits on the macOS icon grid: a 100-unit canvas with the tile at 10–90, corner radius 18. The PNG has the drop shadow baked in, as macOS icons do.
- The handwriting is Bradley Hand Bold converted to outlines, so it doesn't depend on any font being installed.

## Colours

| Role | Value |
| --- | --- |
| Tile (top → bottom) | `oklch(0.32 0.065 255)` → `oklch(0.21 0.05 258)` |
| Print paper | `oklch(0.97 0.015 85)` |
| Keyhole rim | `oklch(0.84 0.13 82)` |
| Sky (top → bottom) | `oklch(0.82 0.11 70)` → `oklch(0.69 0.17 28)` |
| Sun | `oklch(0.96 0.07 95)` |
| Tape | `oklch(0.84 0.12 75 / 0.85)` |

## How it was chosen

Decided on 12 December 2026, over three rounds of side-by-side prototypes.

1. **Round 1** compared five directions: the old icon, a treasure chest, a keyhole with a sunset, a gem with facets in photo colours, and a lowercase "t" with a strip of photos as its crossbar. The keyhole won because it says "private, on your Mac" and matches the night palette of the Travel globe.
2. **Round 2** tried variations on the keyhole: the original, the keyhole cut into a photo print (Polaroid), an inverted one (sunset tile with a moonlit keyhole), a large doorway onto a sea sunset (Horizon), and a light papercut. Polaroid won because it says "photos" as well as "private".
3. **Round 3** tried variations on Polaroid: a fanned stack of prints, the taped print with a handwritten caption (Snapshot), a print with a key on a ring, and an instant camera pushing out the print. Snapshot won.

## Rejected, and why

- **Old icon** (two frames on a violet-to-pink gradient): it could be any gallery app, and it was drawn larger than the macOS grid, so it looked oversized in the Dock.
- **Treasure chest, gem and film-strip "t"**: they lost to the keyhole, which says something none of them did (private, on your Mac).
- **Night inside**: lost the gold "lock" look, so it read less as private.
- **Horizon**: the boldest shape, but loud, with little calm night around the keyhole.
- **Papercut**: too quiet in the Dock.
- **Stack**: busy; at 32 px only the top print reads.
- **Keychain**: the key turns into a gold speck at small sizes.
- **Camera**: moves too far from a plain photo, and the print gets small.

The handwriting on Snapshot can't be read below about 64 px. At small sizes the icon still reads as a taped-up photo with a keyhole, so this was accepted.
