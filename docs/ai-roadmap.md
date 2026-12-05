# AI in Trove — what's possible, what it costs, what to build first

Research notes, December 2026. Everything in the "verified" table below was compiled and
run on this Mac against the real SDK; everything else is marked as an estimate.

---

## The short version

Trove already does on-device AI (scenes, OCR, faces). The gap isn't analysis — it's that
**search barely uses what the app already knows**. `search_assets` is one `LIKE` over two
columns. Scene labels, people names, places, cameras and formats are all indexed and all
invisible to the search box.

So the plan is four layers, cheapest first:

| Layer | What it adds | Needs | Cost |
| --- | --- | --- | --- |
| **1. Structured + FTS5 search** | Search hits every column Trove already fills; ranked results | nothing new | free |
| **2. Local image embeddings** | "sunset at the beach" finds photos with no matching text | a Core ML model (~60 MB) | free, offline |
| **3. On-device LLM** | Plain-English queries → filters; captions; named occasions | macOS 26+, Apple Silicon | free, offline |
| **4. BYOK cloud** | Better captions, ask-your-library chat | user's own API key | ~$4 per 50k photos |

Layers 1–3 need **no API key and no network**, which keeps the README's promise intact.
Layer 4 is the BYOK part, and it should be off by default, per-feature, and never the only
way to do anything.

---

## What I verified on this Mac

macOS 27.0.1, Xcode SDK 27.2, Apple Silicon.

| Claim | Result |
| --- | --- |
| `FoundationModels` usable from a plain `swiftc` CLI (Trove's existing helper pattern) | ✅ works |
| On-device model availability | ✅ `available`; `vision`, `guidedGeneration`, `toolCalling` all true (`reasoning` false) |
| Natural-language query → JSON filters | ✅ 1.35–2.51 s per query |
| Image input to the on-device model (`Attachment(imageURL:)`) | ✅ exists and works |
| Structured captioning of a real photo (`@Generable` + `@Guide`) | ✅ 1.27–1.88 s per image, correct captions, correct `isDocument` on both screenshots |
| Captioning throughput, 5 images | serial **1.34 s/img**; concurrent **0.85 s/img** (1.59× speedup) |
| One binary targeting `arm64-apple-macos11.0` can still call the macOS 26 model behind `if #available` | ✅ compiles, runs, and `FoundationModels` is auto **weak-linked** (`LC_LOAD_WEAK_DYLIB`) |
| FTS5 compiled into Trove's bundled SQLite | ✅ unconditional `-DSQLITE_ENABLE_FTS5` in `libsqlite3-sys` 0.30.1; 581 FTS5 symbols in the built `libsqlite3.a` |
| Vision framework additions not yet used by Trove | ✅ `CalculateImageAestheticsScoresRequest`, `DetectLensSmudgeRequest`, `RecognizeDocumentsRequest`, `GenerateForegroundInstanceMaskRequest`, saliency requests |
| Text-aligned image embedding in Vision (for text→image search) | ❌ none — `GenerateImageFeaturePrintRequest` is image-to-image only. Needs CLIP. |

The weak-linking result matters most: **Trove can keep its macOS 11 floor** and still use
the on-device LLM on macOS 26+. One helper binary, `@available` gates, graceful fallback —
exactly how `build.rs` already degrades when `swiftc` is missing.

Test programs are in `/private/tmp/claude-501/s/161067829037/scratchpad/fmtest/` (scratch —
will be cleaned up; say the word and I'll move them into the repo as fixtures).

---

## Where search falls short today

From [`src-tauri/src/main.rs`](../src-tauri/src/main.rs):

```rust
conds.insert(0, "(name LIKE ? ESCAPE '\\' OR ocr LIKE ? ESCAPE '\\')".into());
// ... ORDER BY capture_ts DESC LIMIT ?
```

Consequences:

- **Scene labels are unsearchable.** `asset_labels` has them; only the Filters popover reads it. Typing `beach` finds nothing unless a filename or OCR string says "beach".
- **People are unsearchable.** `people.name` exists. Typing a person's name finds nothing.
- **Places are unsearchable.** `place_city` / `place_country` exist. Typing `Goa` finds nothing.
- **No ranking.** A filename match and a 2,000-character OCR match rank identically; order is purely by date.
- **No substring safety.** `%cat%` matches "scatter", "location", "delicate".
- **No dates in the query.** "last March" means nothing to the search box.

A fair amount of what looks like it needs AI is actually just **unused SQL**.

---

## Layer 1 — fix search with no AI at all

Do this first. It's the highest value per hour of work in the whole document, and it's the
foundation the other layers rank on top of.

1. **One FTS5 table over everything Trove knows.**

   ```sql
   CREATE VIRTUAL TABLE assets_fts USING fts5(
     name, ocr, labels, people, place, camera,
     content='', tokenize='unicode61 remove_diacritics 2'
   );
   ```

   Populated during indexing from the rows the indexer already writes. Gives prefix
   matching (`gos*`), phrase queries, boolean operators, BM25 ranking, and `snippet()`
   for highlighting the matched OCR text in results — which is a visible, satisfying
   feature on its own.

2. **Weighted ranking.** `bm25(assets_fts, 10.0, 1.0, 5.0, 8.0, 6.0, 2.0)` — name and
   people beat a stray OCR hit. Then date as the tiebreaker, not the only sort.

3. **Keep `LIKE` as the fallback** for folders indexed before the migration, so nothing
   regresses while the FTS table backfills.

No new dependencies. FTS5 is already compiled in (verified above).

---

## Layer 2 — local semantic search (the real "AI search")

The thing people mean by AI photo search: type `sunset at the beach`, get sunsets at
beaches, whether or not any text in the file says so.

This needs a **text-aligned** image embedding, which Vision doesn't provide. CLIP does.
Apple ships [MobileCLIP](https://huggingface.co/apple/coreml-mobileclip) as Core ML
packages — two models, an image encoder and a text encoder, mapping into a shared space.

**Why this fits Trove unusually well:**

- The Vision helper **already decodes every photo downsampled to 2560px** (`loadDownsampled`).
  The CLIP image encoder can run on that same `CGImage` in the same pass. Marginal cost is
  a few ms on top of OCR + face detection, which already dominate. No second pass over the
  library.
- Embeddings are stored exactly like `faces.embedding` already is — a BLOB. 512 dims × f16
  = 1 KB/photo, so **~50 MB for 50,000 photos** (half that at int8).
- Search is a brute-force cosine over 50k × 512 floats ≈ 26M multiply-accumulates — a few
  milliseconds in Rust. **No vector database needed.** Don't add one.
- It runs on the Neural Engine back to macOS 11, so unlike Layer 3 it works for every user.
- Reported ~1.4 ms/image and ~1.1 ms/text on an M1 ([community benchmark](https://huggingface.co/fguzman82/MobileCLIP), not independently verified).

**Design note:** blend, don't replace. Final score = normalized BM25 (Layer 1) + cosine
similarity (Layer 2). Exact text matches must still win for `IMG_4821.HEIC`, and semantic
hits fill in the long tail. Let the user see which signal fired — a small "matched: text" /
"matched: looks like" marker builds trust fast.

The best existing reference is [CLIP-Finder2](https://github.com/fguzman82/CLIP-Finder2)
(iOS, Apple Neural Engine, two Core ML models). The architecture ports to macOS; the UI
doesn't.

**Bonus the same embeddings unlock, free:**
- **"More like this"** from any photo in the preview pane.
- **Near-duplicate and burst detection** — 14 nearly identical shots collapse to one card
  with the best pick surfaced. For a photo library this is often the most-used feature in
  the app, and it needs no LLM.

---

## Layer 3 — the on-device LLM (free, offline, macOS 26+)

Verified working. Four features worth building, in order of value:

### 3a. Plain-English queries → visible filters ⭐ the one to build

`beach photos from last summer` → `{ scenes: ["beach"], kinds: ["image"], start: "2025-06-01", end: "2025-09-30" }`

The critical design decision: **the model produces filters, never results.** It emits a
structured `Filter` (the struct already exists in `main.rs`) plus a text term; SQL does the
rest. That means it cannot invent a photo, every interpretation is inspectable, and the
output lands in the existing FilterChips UI where the user can edit or delete any chip.

**Grounding is what makes it reliable.** In my test the ungrounded model produced
`"people": ["dog"]` and invented `2026-06-01 … 2026-06-30` for "the wedding". Both are
fixable:

- Build the schema at **runtime** with `DynamicGenerationSchema`, with the scene-label and
  people enums populated from `get_facets()` — the labels and names that actually exist in
  *this* folder. The model then physically cannot emit `dog` as a person or a scene label
  Trove has never seen.
- Pass the library's real date span, so it can't invent a range outside it.
- Make every field optional and drop low-confidence ones rather than guessing.

**Latency shapes the UX.** 1.3–2.5 s is too slow for per-keystroke search. So:

- Typing keeps doing instant FTS5 + embedding search, unchanged.
- The phrase is interpreted on an explicit gesture — `⌘↩`, or a subtle "interpret this"
  affordance that appears only when the query looks like a sentence (has a stopword, a
  month name, >3 words).
- `session.prewarm()` on focus of the search field hides part of the cost.
- Resulting chips animate in, so it's obvious what changed and reversible with one click.

### 3b. On-device captions and keywords

Verified: 1.27–1.88 s/image, structured output, usable quality. Feeds straight into the
FTS5 `labels` column, which lifts recall for every text query.

**But do the arithmetic before promising it.** At 0.85 s/image concurrent, 50,000 photos is
**~12 hours**. That's not a "click here and wait" feature. Make it:

- opt-in, per-folder, with the time estimate shown up front;
- resumable (an `ai_done` gate column, mirroring the existing `vision_done`);
- prioritized — favorites first, then the last 12 months, then the rest;
- idle-and-on-AC only, pausable, and cached into the portable `.trove` sidecar so it never
  runs twice for the same folder, and travels to another Mac like the rest of the analysis.

Apple's model also gives a quality ceiling: it captioned Trove's own screenshots correctly
but is literal and terse. That's fine for search keywords, weak for prose. Which is exactly
where Layer 4 earns its place.

### 3c. Named occasions

`OccasionsView` / `OccasionsSidebar` already exist. Cluster assets by gaps in time + place
(pure arithmetic, no AI), then have the model **name** each cluster from its dates, places
and labels: "Goa trip, January 2024", "Diwali at home".

This is the best cost/value ratio of any LLM feature here: **one call per cluster**, not per
photo. A 50,000-photo library might have 400 occasions — about 7 minutes of on-device work,
once.

### 3d. Ask-your-library

`toolCalling` is available on-device. Expose Trove's own commands as tools (`search_assets`,
`get_date_tree`, `get_places`, `get_people`) and the model can answer "how many photos did I
take in Japan?" by calling them. Nice, demo-friendly, genuinely useful — but build it last.
It's the feature most likely to feel slow and least likely to be used daily.

### Availability tiering

| | macOS 11–25 | macOS 26+ (Apple Silicon, Apple Intelligence on) |
| --- | --- | --- |
| FTS5 search | ✅ | ✅ |
| CLIP semantic search | ✅ | ✅ |
| LLM query parsing, captions, occasions | ❌ hidden | ✅ |

One helper binary covers both (verified). On older systems the features don't appear —
no error dialogs, no "upgrade your Mac" nags. Also check `availability` at runtime, since
the model can be absent while downloading or with Apple Intelligence switched off.

---

## Layer 4 — BYOK

### What BYOK is actually for

Be honest about this, because Trove's entire pitch is *"every feature runs on your Mac.
Nothing is uploaded, ever."* Adding a cloud path to a privacy-first app is a real tension,
not a feature checkbox. It's defensible only if:

1. **Nothing cloud happens without an explicit, per-feature opt-in.** Entering a key must
   not switch anything on.
2. **Every AI feature works without a key.** Cloud is a quality upgrade, never the only
   path. If a feature is cloud-only, it doesn't belong in Trove.
3. **The app says exactly what it would upload, before it uploads it**, with a count:
   "This will send 12,431 downscaled photos (no GPS, no originals) to api.anthropic.com."
4. **The README's claim gets amended, not quietly broken.** Something like: *offline by
   default; cloud analysis is opt-in and off unless you add your own key.*

Where cloud genuinely wins:

| Job | On-device | BYOK cloud |
| --- | --- | --- |
| Query → filters | 1.3–2.5 s, good enough once grounded | ~0.5 s, better on messy phrasing |
| Captions/keywords | literal, terse, 12 h for 50k | rich and specific, ~1 h for 50k with Batch |
| Occasion naming | fine | better |
| Ask-your-library | works, slow | much better multi-step reasoning |
| Faces, OCR, scenes, embeddings | Apple Vision / CLIP | **don't** — no reason to upload |

### Key storage

**Keychain, via the `keyring` crate, Rust side only.**

- ❌ Not `localStorage` — in a Tauri WebView that's an unencrypted file on disk.
- ❌ Not the Tauri store plugin — plain JSON.
- ❌ Not Stronghold — a full vault with key derivation is more than one API token needs.
- ✅ `keyring` ≥3 (note: v3 dropped the default feature set, so enable the Apple backend
  explicitly; macOS also rejects empty service/user names). The login keychain doesn't
  re-prompt for a password on every read.

The key **never crosses IPC**. The webview sends "caption these assets"; Rust reads the
key from the Keychain and makes the request. The frontend can ask *whether* a key is set
and see a masked `sk-ant-…4f2a`, never the value. `set_api_key` takes the secret one way
and returns nothing.

Non-secret settings (provider, model, enabled features, budget cap) go in the existing
`meta` table alongside `vision_quality` and `sidecar_enabled`.

### Providers

A small trait in Rust — `caption(image, prompt) -> CaptionResult` and
`parse_query(text, facets) -> Filter` — with four implementations:

1. **Anthropic** — `x-api-key`, `/v1/messages`
2. **OpenAI** — `Authorization: Bearer`, `/v1/responses`
3. **Google Gemini** — `/v1beta/models/…:generateContent`
4. **OpenAI-compatible base URL** — one text field. This covers **Ollama and LM Studio
   running locally**, plus OpenRouter and Azure. Worth building for its own sake: a local
   Ollama vision model is free, offline, unlimited, and ideologically perfect for Trove.
   Someone will ask for it within a week of shipping.

Needs `reqwest` (`rustls-tls`, `json`) — Trove has no HTTP client today.

### Suggested models and defaults

Per-feature defaults, because bulk captioning and interactive queries have opposite needs.

**Bulk captioning — default to the cheapest capable vision model.** Captioning is a
high-volume, low-difficulty job; a frontier model is 20–40× the price for marginally better
keywords.

| Provider | Suggested default | Price in/out per 1M |
| --- | --- | --- |
| Anthropic | **Claude Haiku 5.5** (`claude-haiku-5-5`) | $0.10 / $0.50 |
| OpenAI | `gpt-6-luna` | $0.10 / $0.50 |
| Google | `gemini-2.5-flash-lite` | $0.10 / $0.40 |
| Local | whatever the Ollama endpoint serves | free |

Offer a "better captions" toggle that switches to Claude Sonnet 5.5 ($2 / $10) or
Opus 5.5 ($4 / $20) for a selection rather than the whole library — "re-caption these
40 favorites with the good model" is a reasonable thing to want.

**Query parsing — on-device by default even when a key is set.** It's free, private, and
1.3 s is acceptable behind an explicit gesture. Use the cloud only where there's no
on-device model (macOS < 26), and there Haiku 5.5 costs effectively nothing: a few hundred
tokens per query is ~$0.00005, so **about 5¢ for a thousand searches**.

**Model list:** fetch it live (`GET /v1/models`) rather than hardcoding, with the suggested
default pre-selected and marked "Suggested", plus a free-text field for anything new. Model
IDs change faster than Trove will ship releases — a hardcoded dropdown is a bug with a
delay fuse.

### What bulk captioning costs

Assumptions: 512px long edge (~350 image tokens by Anthropic's `(w×h)/750`), ~120 tokens of
prompt, ~80 tokens of JSON out, no caching.

| Model | 1,000 photos | 50,000 photos | 50,000 with Batch API (−50%) |
| --- | --- | --- | --- |
| Claude Haiku 5.5 | **$0.09** | **$4.35** | **$2.20** |
| gemini-2.5-flash-lite | ~$0.07 | ~$3.50 | ~$1.75 |
| Claude Sonnet 5.5 | $1.74 | $87 | $43 |
| Claude Opus 5.5 | $3.48 | $174 | n/a |
| On-device (Apple) | $0, ~14 min | $0, ~12 h | — |

So the headline is: **captioning a 50,000-photo library costs about the price of a coffee**
and takes roughly an hour with the Batch API, versus free and overnight on-device. Both are
reasonable; let the user pick, and show them this number before they commit.

One genuinely interesting cloud option: **Gemini Embedding 2 is multimodal** (text and
image into one space) at $0.45/1M image tokens ≈ **$0.00012 per image**, so ~$6 for 50,000
photos with true semantic search and no Core ML model to ship. Tempting — but it means
uploading every single photo, where local CLIP is free, offline and about as good. **Ship
local CLIP; don't make cloud embeddings the primary index.** Re-indexing would re-bill, and
it quietly inverts the app's privacy story.

### Guardrails that have to ship with it

- **Hard budget cap** in Settings (default $5), checked before every batch, with a running
  spend counter. Stop at the cap; don't warn and continue.
- **Estimate before any bulk job**, with the photo count and dollar figure, and a Cancel
  that actually cancels mid-run.
- **Downscale to 512px and strip EXIF/GPS before upload.** Never send originals. This is
  both a privacy and a cost win.
- **Batch API** for bulk captioning — 50% off, and nobody needs captions in real time.
- **Prompt caching** on the system prompt for the interactive path.
- **Resumable and idempotent** — an `ai_source` column recording which model wrote each
  caption, so a crash mid-run doesn't re-bill work already done and you can tell Haiku
  captions from Opus ones later.
- **Typed error handling**, with the 401/429/529 cases surfaced in plain language:
  "Your key was rejected", "Rate limited, retrying in 30s", not a raw JSON dump.
- **A visible indicator while any network call is in flight**, and a log the user can read
  of what was sent when.

---

## Other AI wins that aren't search

From the Vision requests in macOS 26/27 that Trove doesn't use yet (verified present):

| Feature | Request | Why it's worth it |
| --- | --- | --- |
| **Near-duplicate / burst collapse** | `GenerateImageFeaturePrintRequest` (whole image) | Probably the most-wanted feature in any photo app. Already have the plumbing for faces. |
| **"Best of" picks** | `CalculateImageAestheticsScoresRequest` | Auto cover photo per day/place/person; smarter slideshow ordering; "best shot" in a burst |
| **Flag bad photos** | `DetectLensSmudgeRequest` + aesthetics | A "needs review" filter for blurry/smudged shots |
| **Better thumbnail crops** | saliency + `GenerateForegroundInstanceMaskRequest` | Centre thumbnails on the subject instead of the geometric middle — a quiet, constant quality lift across the whole grid |
| **Structured documents** | `RecognizeDocumentsRequest` | Receipts and invoices as fields, not a flat OCR blob. Makes "invoices from March" actually work. |

Near-duplicate detection and better crops are, honestly, likely to be more loved than any
LLM feature here.

---

## Changes this implies

**Schema** (all additive, in `db.rs`'s existing idempotent `ALTER TABLE` style):

```sql
ALTER TABLE assets ADD COLUMN caption TEXT;        -- on-device or cloud
ALTER TABLE assets ADD COLUMN ai_keywords TEXT;
ALTER TABLE assets ADD COLUMN ai_source TEXT;      -- 'apple' | 'claude-haiku-5-5' | …
ALTER TABLE assets ADD COLUMN ai_done INTEGER DEFAULT 0;
ALTER TABLE assets ADD COLUMN clip_embedding BLOB; -- 512 × f16
ALTER TABLE assets ADD COLUMN aesthetics REAL;
CREATE VIRTUAL TABLE assets_fts USING fts5(…);
CREATE TABLE occasions (id INTEGER PK, name TEXT, start_ts INT, end_ts INT, place TEXT);
```

Bump `INDEX_VER` to re-derive. Captions and embeddings go into the portable `.trove`
sidecar like the rest of the analysis cache, so they survive re-indexing and travel.

**New Rust modules:** `ai.rs` (provider trait + three HTTP clients), `embed.rs` (CLIP via
Core ML, or extend `vision.rs`), `search.rs` (FTS5 + vector blend — `search_assets` is
outgrowing `main.rs`).

**New deps:** `reqwest`, `keyring`. The Core ML model (~60 MB for MobileCLIP-S0) ships as a
bundle resource alongside `bin/vision-helper`, which means the DMG roughly triples in size —
worth a conscious decision, and worth checking whether it can download on first use instead.

**Swift helper:** extend `vision-helper.swift` with `@available(macOS 26, *)` paths and a
third mode (`vision-helper --llm`), reusing the existing stdin/stdout JSON-lines protocol
and the writer/reader thread pattern in `vision.rs` that already avoids pipe deadlock.
Keep the single-binary, weak-linked approach — verified working at the `macos11.0` target.

**UI:** a Settings → AI panel (provider, key, model, per-feature toggles, budget, spend),
search-field affordances, and filter chips for interpreted queries. I'll run the
`emil-*` and animation skills over that when we build it, per your standing instructions —
nothing in this document is UI code yet.

---

## What I'd build, in order

1. **FTS5 over the columns Trove already fills** + weighted ranking + OCR snippets.
   No AI, no dependencies, and it fixes the most common complaint. Start here.
2. **MobileCLIP embeddings** inside the existing Vision pass + blended ranking +
   "more like this". This is the feature people will call magic.
3. **Near-duplicate detection** from those same embeddings. Nearly free once (2) lands.
4. **On-device query → filters**, grounded in real facets via `DynamicGenerationSchema`.
5. **On-device captions**, opt-in, prioritized, resumable.
6. **Named occasions** (cheapest LLM feature per unit of value).
7. **BYOK**: Keychain + provider trait + Settings panel + budget caps, with Haiku 5.5 as
   the suggested default and cloud captioning as the first feature to use it.
8. **Ask-your-library** with tool calling, on-device first.

Steps 1–3 need no API key, no network, and no macOS 26. They're also the ones most likely
to make the app feel different to use. BYOK is worth building — but it's step 7, not step 1.

---

## What not to do

- **Don't put cloud embeddings in the main index.** Re-indexing re-bills, and it makes an
  offline app depend on a network to search.
- **Don't add a vector database.** 50k × 512 floats is a few ms of brute force in Rust.
- **Don't send faces or face embeddings anywhere.** Biometric data; Vision handles it
  locally and well enough.
- **Don't make any feature cloud-only.** The moment one is, "100% offline" is false.
- **Don't hardcode a model dropdown.** Fetch it live with a suggested default.
- **Don't let the key touch the webview or `localStorage`.**
- **Don't caption 50,000 photos without showing the time or the price first.**

---

## Sources

- [What's new in macOS (Apple Developer)](https://developer.apple.com/macos/whats-new/) · [Meet Core AI (WWDC26)](https://developer.apple.com/videos/play/wwdc2026/324/) · [Core AI model authoring and optimization (WWDC26)](https://developer.apple.com/videos/play/wwdc2026/325/) · [Apple newsroom: new intelligence frameworks](https://www.apple.com/newsroom/2026/06/apple-aids-app-development-with-new-intelligence-frameworks-and-advanced-tools/)
- [Exploring the Foundation Models framework](https://www.createwithswift.com/exploring-the-foundation-models-framework/) · [Foundation Models explained](https://blakecrosley.com/blog/apple-foundation-models-framework)
- [Apple MobileCLIP Core ML models](https://huggingface.co/apple/coreml-mobileclip) · [MobileCLIP paper](https://arxiv.org/pdf/2311.17049) · [CLIP-Finder2 reference app](https://github.com/fguzman82/CLIP-Finder2) · [MobileCLIP Core ML benchmarks](https://huggingface.co/fguzman82/MobileCLIP)
- [OpenAI API pricing](https://developers.openai.com/api/docs/pricing) · [Gemini API pricing](https://aistudio.google.com/docs/pricing) · Anthropic pricing per the bundled `claude-api` reference (Nov 2026)
- [`keyring` crate](https://docs.rs/crate/keyring/3.6.3/source/README.md) · [`tauri-plugin-keyring-store`](https://docs.rs/tauri-plugin-keyring-store) · [Storing API keys safely in Tauri](https://dev.to/hiyoyok/storing-api-keys-safely-in-a-tauri-app-dont-just-use-localstorage-2i71)

Prices were read from the providers' own pages in December 2026 and will drift — re-check
before quoting them in the UI.
