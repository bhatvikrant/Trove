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

> **Correction (2026-12-05).** An earlier version of this document recommended Apple's
> [MobileCLIP](https://huggingface.co/apple/coreml-mobileclip) Core ML packages. **Trove
> cannot use them.** The weights are not under the repo's MIT code licence; they are under
> [`LICENSE_MODELS`](https://github.com/apple/ml-mobileclip/blob/main/LICENSE_MODELS), the
> Apple Machine Learning Research Model License, which grants rights *"exclusively for
> Research Purposes"* and says in terms that this **"does not include any commercial
> exploitation, product development or use in any commercial product or service."**
> Shipping them in an app is product development, free and open-source or not; the licence
> is also revocable and non-transferable. The same licence covers MobileCLIP2, which in any
> case has no Core ML export. Easy to miss, and I did: the model card's `license_link`
> points at `LICENSE_weights_data`, which 404s because the file was renamed, and the repo's
> top-level `LICENSE` is a plain MIT for the code.

### Licence-clean options

Sizes are the fp32 checkpoints as published (measured from the Hugging Face blob API);
fp16/int8 figures are projections for a Core ML conversion, not measured. Accuracy is
IN-1k zero-shot top-1 from each model card, not independently verified.

| Model | Licence | IN-1k | fp32 | ~fp16 | ~int8 |
| --- | --- | --- | --- | --- | --- |
| [SigLIP base/16-224](https://huggingface.co/google/siglip-base-patch16-224) | Apache-2.0 | 76% | 813 MB | ~406 MB | ~200 MB |
| [OpenCLIP ViT-B/32 LAION-2B](https://huggingface.co/laion/CLIP-ViT-B-32-laion2B-s34B-b79K) | MIT | 66.6% | 1210 MB | ~605 MB | ~300 MB |
| [TinyCLIP 40M/32 + Text 19M](https://huggingface.co/wkcn/TinyCLIP-ViT-40M-32-Text-19M-LAION400M) | MIT | 60% | 337 MB | ~168 MB | ~85 MB |
| ~~MobileCLIP-S0~~ | research only | 67.8% | 108 MB | — | — |
| ~~MetaCLIP B/32~~ | CC-BY-NC-4.0 | — | — | — | — |

MobileCLIP's row is why its licence stings: it was both the smallest and among the most
accurate. Every usable replacement is several times its size, so **model delivery stops
being a footnote and becomes a product decision** — the current DMG is 5.4 MB.

Third-party Core ML conversions of SigLIP exist on the Hub but all have near-zero
downloads and no provenance worth trusting in a shipped app. Convert from the official
Apache-2.0 weights with `coremltools` instead, and check the conversion into the repo's
build process so it is reproducible.

### Measured, not assumed (2026-12-06)

SigLIP base is converted, wired into the Vision helper, and validated against the real
library. `tools/convert-siglip.py` reproduces the model; `src-tauri/vision/clip.swift` runs it.

| | result |
| --- | --- |
| Embedding dim | **768**, not the 512 assumed above — 1.5 KB/photo, ~75 MB per 50k |
| Text input | fixed **64** int32 token ids; Rust tokenises from the shipped `tokenizer.json` |
| Image input | 224×224, mean/std 0.5, folded into the Core ML input as `scale=1/127.5, bias=-1` |
| fp16 vs PyTorch, 24 real photos | image **0.999910** mean / 0.999704 min · text **0.999992** / 0.999981 |
| int8 vs PyTorch, same photos | image **0.967762** / 0.923168 · text 0.999524 / 0.998785 — **both rejected** |
| Download size | image 184.7 MB + text 220.7 MB = **405.4 MB**, both fp16 |
| Minimum macOS | **13**, above the app's 11 floor (the feature is opt-in; the app still runs on 11) |
| Cost per photo | **~36 ms** for OCR + faces + scenes + embedding together (130 photos in 4.7 s, 8 cores) |
| Retrieval vs reference | top-1 **7/8**, top-5 overlap **80%**, top-10 **88%** over 110 photos |

### A second library says the floor was never a detector (2026-12-06)

`MATCH_FLOOR` was set from 130 photos where present concepts scored 0.068-0.080
and absent ones 0.000-0.009, and the note under it said to re-measure before
trusting that. Re-measured over a different 321-photo library, it does not hold:

| query | present? | top cosine |
| --- | --- | --- |
| "a group photo of people in team shirts" | yes | 0.133 |
| "a formula one racing car" | yes | 0.098 |
| "a photo of a snow covered mountain" | **no** | 0.060 |
| "wedding cake" | **no** | 0.050 |
| "food" | yes | 0.048 |
| "a cat" | no | 0.024 |
| "a dog running in a park" | no | 0.011 |
| "a sandy beach with palm trees" | no | 0.002 |

The distributions overlap, so no absolute cutoff tells a concept the library has
from one it lacks. The floor still earns its place at the bottom of that range —
it stops a query that is nowhere near the library from returning its least-bad
photo — but nothing more. Ask for a wedding cake and the nearest white-tablecloth
shot comes back; the honest answer to that is the UI saying what it matched on,
not a number.

Two things also measured and rejected:

- **A higher floor.** Any cutoff that rejects "wedding cake" at 0.050 also
  rejects every hit for "food", whose best is 0.048.
- **Standard deviations instead of an absolute scale.** Over all 321 scores the
  absent "wedding cake" reaches mean + 3.15 sd and the present "a formula one
  racing car" only 2.20. Worse than the raw cosine, and more machinery.

What did work is `TAIL_RATIO`: keep what is within 70% of the score this query
itself achieved. The absolute scale of a true match moves with the wording —
"food" tops out at 0.048 where "racing car" reaches 0.080 over the same photos —
but a query the library answers decays slowly, and the stragglers under one it
half-answers are the nearest thing left rather than more answers. The prompt
template usually recommended for CLIP does not rescue the bare noun here:
"a photo of food" scores 0.032 against the same library where "food" scores
0.048.

It is a trade and not a classifier. "food" loses the logo sculpture and the
empty restaurant it should never have shown, and "in front of the Atlassian
logo" drops from 35 semantic hits to 11, two of which were real.

Five things worth keeping, three of them mistakes:

**Validate compression on real photographs, never on noise.** Weight-only int8 scored
**0.999042** against PyTorch on uniform random noise and **0.967762 (worst case 0.923168)**
on real photos from the library. Random noise has activation statistics nothing like natural
images and hides quantisation damage almost completely. On the strength of the noise number
I had already accepted int8 for the image tower and written it into this document. The
converter now refuses to approve any compression unless `--sample-images` points at real
photographs. Random *token ids* misled in the opposite direction — they made the text tower
look worse (0.9947) than real phrases do (0.99879).

**Compare like with like.** An earlier fidelity run reported 0.979 for the image tower and
nearly condemned a good conversion: the harness fed PyTorch float32 noise and Core ML the
same noise rounded to 8 bits, measuring input quantisation amplified through a ViT.

**Apply EXIF orientation, and check that your baseline does too.** 52 of 110 photos in this
library carry an orientation tag. `CGImageSourceCreateThumbnailAtIndex` with
`kCGImageSourceCreateThumbnailWithTransform` applies it; `PIL.Image.open` does not. A
reference built on PIL therefore fed half the library to the model sideways, which showed up
as the app's own pipeline scoring a worrying 0.9050 mean cosine against it. Correcting the
*baseline* moved that to **0.9857** and lifted top-5 retrieval agreement from 65% to 80%.
The app was right and the yardstick was wrong.

**Resample anisotropically, with a filter that actually antialiases.** SigLIP is trained on
images squashed to a square, so the resize must reduce each axis at its own factor (25.5×
and 19.1× for a 5712×4284 photo). Measured against `SiglipImageProcessor` on one such photo:

| approach | cosine |
| --- | --- |
| aspect-preserving downsample, then stretch | 0.9056 |
| `MLFeatureValue` default scaling | 0.9479 |
| `vImageScale_ARGB8888`, high quality | 0.9725 |
| ImageIO 448 then stretch | 0.9821 |
| `CGContext` `.high` draw | 0.9873 |
| exact area averaging (what ships) | 0.9857 mean over 110 photos |

No Apple scaler antialiases well at an 11× reduction, and the aspect-preserving variants are
worst of all. `clip.swift` does its own separable area average, which is the ideal filter for
a reduction this large and depends on no framework behaviour.

**Don't chase bit-parity with a Python reference.** The model is genuinely sensitive at the
pixel level: ±1 level of uniform noise (mean |Δ| 0.67/255) costs 0.9970 cosine, ±4 costs
0.9809, ±8 costs 0.9651. Two correct resamplers differ by about that much, so ~0.98–0.99
against PIL is the *expected* agreement, not a defect — and inside the app every photo goes
through one pipeline, so internal consistency is exact. Judge a preprocessing change by
retrieval agreement, not by cosine against someone else's resizer.

**SigLIP's scores are not calibrated probabilities, and its sigmoid doesn't fix that.**
Raw text↔image cosine on real photos peaks around 0.08, and applying the learned
`logit_scale` 117.33 / `logit_bias` −12.93 puts even correct matches at p≈0.03, because that
bias is tuned for a training batch that is overwhelmingly negative pairs. Do not threshold
or blend on the sigmoid. An absolute cosine floor does work: over 130 photos, concepts that
are present top out at 0.068–0.080 ("a crowd of people" 0.0804, "people in an office"
0.0796, "a city skyline at night" 0.0692, "a racing car" 0.0681) while concepts that are
absent top out at 0.000–0.009 ("a beach with the sea" 0.0002, "a document or screenshot of
text" 0.0085). A floor near **0.03** separates them. That is one library and one model;
re-measure before trusting the constant.

So the blend is: show semantic hits only above the floor, rank-normalise within the matched
set, then combine with normalised BM25 — never add raw cosine to a BM25 score directly.

### What's built (2026-12-06)

The whole Rust side is in. `asset_embeddings` stores one f16 vector per image with the model
id that produced it; the indexer stores them in the pass it already runs, backfills photos
analysed before the model arrived, and the `.trove` sidecar carries them across a rescan.
`search_assets` fuses the two rankings. With no model installed every one of these paths is
inert and search behaves exactly as it did.

| | result |
| --- | --- |
| Vectors stored by the real app | **321/321** images, correct model and width, all unit-norm |
| App pipeline vs PyTorch reference, same 110 photos | cosine mean **0.9857** · min 0.9686 · p10 0.9785 |
| Image→image nearest-neighbour agreement | **86%** @1 · 89% @5 · 93% @10 |
| Text query ranking vs reference | top-1 **4/5** · overlap@5 **0.80** · @10 **0.93** |
| f16 storage cost | **2.2×10⁻⁸** cosine — free, and it quarters the disk against f32 |
| Embedding throughput | 110 photos in **4.0 s** (37 ms each, with OCR/faces/scenes) |
| Query encode | **358 ms** first (loads the graph), **3 ms** after |
| Cosine scan, 50k vectors | **35 ms** release · 1,423 ms debug (76.8 MB of blobs) |

The floor earns its keep: over a library of racing and office photos, "a group of people
posing for a photo" returns 10 hits topping out at 0.109 and "a racing car on a track" 6 at
0.066, while "a dog", "a plate of food", "the beach at sunset" and "snow on a mountain"
return **nothing at all**. Absent concepts produce no results rather than the nearest
mediocre guess, which is the behaviour that makes semantic search feel trustworthy instead
of random.

Three more lessons, all from running it rather than reasoning about it:

**Brute force is the right answer here, and now it's measured.** 35 ms to score 50,000
vectors means no index, no cached matrix and no vector database — all of which would have
added cache-invalidation bugs to buy nothing. The 40× debug/release gap is worth knowing
though: the inner loop is 38 million f16 conversions and multiplies, exactly what an
unoptimised build ruins, so this will feel slow under `tauri dev` and fine when shipped.

**Buffered stdout deadlocks a persistent helper.** Encoding a query through a fresh process
costs the full Core ML load every keystroke, so the helper is kept alive across queries —
3 ms instead of 358. That turned a latent bug into a hang: `emit` used `print` and never
flushed, and stdout is block-buffered on a pipe, so the reply sat in the helper's buffer
while Rust blocked on the read. It was invisible for a year because every other mode exits
immediately afterwards, and exiting flushes. The reply now flushes per line, and a watchdog
kills a helper that doesn't answer in 10 s — a pipe read can't time out, so without one
there is no way back from a wedged child.

**Existence is not completeness.** An `.mlpackage` is a directory, so a download interrupted
halfway leaves one that exists and is useless; the readiness check now compares each part
against the byte sizes in `manifest.json`. Hashing all 405 MB would be the strict version and
belongs in the installer, once, not in a check that runs on every keystroke.

Still open, and both are product questions rather than code: the compiled `.mlmodelc` lands
*beside* the `.mlpackage` rather than replacing it, so the real steady-state footprint is
**776 MB, not 405** — and the model has to stay, because its timestamp is what stops a
replaced encoder from quietly serving old vectors into an index that already holds new ones.
At that size the model wants to live somewhere the user chooses. An int8 text tower would cut
roughly 220 MB of it at a fidelity cost measured at 0.9995, but that number came from random
token ids, the same method that already fooled this document once in both directions, so it
needs re-measuring on real phrases before anyone acts on it.

### What this doesn't change

The rest of the Layer 2 design stands, and none of it depended on which CLIP:

- The Vision helper **already decodes every photo downsampled to 2560px**
  (`loadDownsampled`). The image encoder can run on that same `CGImage` in the same pass.
  No second pass over the library.
- Embeddings store exactly like `faces.embedding` already does — a BLOB. 512 dims × f16
  = 1 KB/photo, so **~50 MB for 50,000 photos**.
- Search is a brute-force cosine over 50k × 512 floats ≈ 26M multiply-accumulates — a few
  milliseconds in Rust. **No vector database needed.** Don't add one.
- **Blend, don't replace.** Final score = normalized BM25 (Layer 1) + cosine similarity.
  Exact text matches must still win for `IMG_4821.HEIC`, and semantic hits fill the long
  tail. Show which signal fired — a small "matched: text" / "matched: looks like" marker
  builds trust fast.

**Bonus the same embeddings unlock, free:**
- **"More like this"** from any photo in the preview pane.
- **Near-duplicate and burst detection** — 14 nearly identical shots collapse to one card
  with the best pick surfaced. Needs no LLM, and for a photo library it is often the
  most-used feature in the app.

**Licence lesson worth generalising:** for any model this app ships, read the licence that
covers the *weights*, not the repo's code licence, and fetch it rather than trusting the
model card's link. Permissive code with research-only weights is a common pairing.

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

**New deps:** `tokenizers` (to turn a query into the 64 token ids `clip.swift` expects),
`reqwest` and `keyring`, plus `coremltools` as a build-time-only Python tool for the model
conversion. The chosen model is **405 MB** — int8 was measured and rejected, so there is no
shrinking it without a different compression scheme (6-bit palettization is the obvious next
thing to try). Against a 5.4 MB DMG that settles the delivery method: it is **fetched once,
when the user turns semantic search on**, and the DMG stays small. "Nothing is uploaded,
ever" survives untouched — a model download sends nothing out — but the README's flat
"100% offline" needs qualifying to something like "no account, no telemetry, one optional
model download".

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
2. **CLIP embeddings** inside the existing Vision pass + blended ranking + "more like
   this". This is the feature people will call magic. Pick the model on licence first
   (see Layer 2) — the obvious candidate is unusable.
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
- Embedding models: [SigLIP](https://huggingface.co/google/siglip-base-patch16-224) (Apache-2.0) · [OpenCLIP ViT-B/32 LAION-2B](https://huggingface.co/laion/CLIP-ViT-B-32-laion2B-s34B-b79K) (MIT) · [TinyCLIP](https://huggingface.co/wkcn/TinyCLIP-ViT-40M-32-Text-19M-LAION400M) (MIT)
- Ruled out on licence: [Apple MobileCLIP Core ML](https://huggingface.co/apple/coreml-mobileclip) and [MobileCLIP2](https://huggingface.co/apple/MobileCLIP2-S0), both under [`LICENSE_MODELS`](https://github.com/apple/ml-mobileclip/blob/main/LICENSE_MODELS) (research only) · [MetaCLIP](https://huggingface.co/facebook/metaclip-b32-400m) (CC-BY-NC-4.0). Background: [MobileCLIP paper](https://arxiv.org/pdf/2311.17049) · [CLIP-Finder2 reference app](https://github.com/fguzman82/CLIP-Finder2), whose architecture still ports even though its model does not
- [OpenAI API pricing](https://developers.openai.com/api/docs/pricing) · [Gemini API pricing](https://aistudio.google.com/docs/pricing) · Anthropic pricing per the bundled `claude-api` reference (Nov 2026)
- [`keyring` crate](https://docs.rs/crate/keyring/3.6.3/source/README.md) · [`tauri-plugin-keyring-store`](https://docs.rs/tauri-plugin-keyring-store) · [Storing API keys safely in Tauri](https://dev.to/hiyoyok/storing-api-keys-safely-in-a-tauri-app-dont-just-use-localstorage-2i71)

Prices were read from the providers' own pages in December 2026 and will drift — re-check
before quoting them in the UI.
