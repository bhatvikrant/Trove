# Collections, filters & places

Trove shows the library through a Photos-style sidebar of **collections**, and narrows any of
them with a combinable **filter**. The collection is *which slice* you're looking at; the filter
is *what else is in scope*.

## Collections

`Sidebar.tsx` lists them; `gridScope()` in `App.tsx` turns each one into a `Filter`, so every
collection is the same grid query with one more condition.

| Collection | What's in it | Backed by |
| --- | --- | --- |
| **Library** | everything, as Years / Months / All Photos | `list_library` |
| **Favourites** | hearted assets | `favorite = 1` |
| **Recently Saved** | files added or changed in the last 30 days | `collection: "recent"` → `COALESCE(saved_ts, mtime)` |
| **Map** | geotagged photos on an offline world map | `get_places`, `list_place_assets` |
| **Videos** / **Photos** / **Audio** / **PDFs** | one media type | `kinds` |
| **Screenshots** | `Screenshot…`/`Screen Shot…`/`CleanShot…` names, iPhone screenshots (`IMG_…` PNGs with no camera), or Vision's `screenshot` label | `collection: "screenshots"` |
| **People & Pets** | named/merged face clusters, then pets by kind | `get_people`, `get_pets` |
| **Occasions** / **On This Day** | saved dates and today's date across years | `list_special_dates`, slideshow queries |
| **Duplicates** | exact copies and same-day near-identical photos | `find_duplicates` |
| **Recently Deleted** | what Trove deleted in the last 30 days | `list_deleted`, `recover_deleted`, `purge_deleted` |

The smart collections live in `src-tauri/src/library.rs` (`collection_condition`).

### Duplicates

Exact copies are found by size first, then a sampled fingerprint (cached in `content_hash`),
then a byte-for-byte check. Similar photos are same-day images whose SigLIP embeddings have a
cosine of 0.95 or more. Each group lists its best copy first (a favourite, else the largest).

### Recently Deleted

macOS won't let an app read `~/.Trash`, so Trove keeps its own bin: a deleted file moves to
`<folder>/.trove-deleted/` (hidden, and skipped by the indexer) and is listed for 30 days. Recover
moves it back; after 30 days, or when you delete it from Recently Deleted, it goes to the macOS
Trash. If the move fails (for example across volumes) the file goes straight to the Trash.

## The filter

One `Filter` struct (`main.rs`) drives every query. `filter_conditions()` compiles it into
SQL `AND` conditions + bound params, so a single code path scopes the grid, collections, search,
places, and people identically.

| Facet | Field | How it's matched |
| --- | --- | --- |
| Date range | `start` / `end` | `capture_ts` between local day bounds |
| Media type | `kinds` | `kind IN (…)` |
| Favorites | `favorite` | `favorite = 1` |
| Collection | `collection` | see [Collections](#collections) |
| Camera | `cameras` | `camera IN (…)` (EXIF make+model) |
| Format | `formats` | `ext IN (…)` |
| Orientation | `orientation` | portrait/landscape/square from `width`/`height` |
| Scene | `scenes` | `id IN (SELECT asset_id FROM asset_labels WHERE label IN (…))` |

Everything combines with `AND`. The UI presents it as:

- a **calendar range picker** with smart presets (Today, Yesterday, Last 7/30 days,
  This/Last month, This/Last year, All time) plus a two-month range calendar;
- a **Filters popover** (`FiltersMenu.tsx`) whose choices come from `get_facets` (distinct
  cameras, formats, and Vision scene labels in the current folder);
- an **active-filter chip bar** (`FilterChips.tsx`) to see and clear what's applied.

## Places — offline geocoding

Photos with EXIF GPS are reverse-geocoded entirely **offline** in `places.rs` using
[`reverse_geocoder`](https://docs.rs/reverse_geocoder) (a bundled nearest-city dataset) plus
[`isocountry`](https://docs.rs/isocountry) to turn a country code into a name. Results are
cached in `assets.place_city` / `place_country`, so geocoding runs once per photo.

`get_places` rolls those up into Country → City counts with representative coordinates; the
right pane renders them on an offline SVG world map.

### The map

The map isn't a tile service — it's a single self-contained SVG path generated from
[Natural Earth](https://www.naturalearthdata.com/) 50m country outlines by
`scripts/gen-world.mjs` into `src/worldLand.ts`, projected equirectangularly
(`x = lon + 180`, `y = 90 − lat`). `PlacesMap.tsx` adds pointer-based pan/zoom, marker-icon
pins sized by count, and a hover tooltip. Fully offline, no external requests.

## Search

Search (`search_assets`) matches the query against **file names and OCR text**
(`assets.ocr`, populated by the [Vision pass](analysis.md)), constrained to the active
filter — so a word from a screenshot or document finds the photo, within whatever date
range and facets you've set.
