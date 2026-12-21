# Library performance at scale

Status: measured on 2026-12-21; scale benchmark and regression budgets added the same day. Refs #22 (cover delivery), #23 (benchmarks), #24 (server-side paging decision).

This page records what Folio measures for large libraries, the decisions taken from those numbers, and the budget that would reopen server-side projection and paging (#24). It replaces the open questions in the older Dutch proposal, [performance-library-scale-proposal.md](performance-library-scale-proposal.md), for the parts it covers.

## How to reproduce

```sh
pnpm bench:library                                    # webview side, 1k, 5k, 20k items, 30 iterations
pnpm bench:library -- --sizes 1000,5000,20000 --iterations 30 --json
pnpm bench:check                                      # webview + backend, 1k/5k/20k, compared with the budgets
pnpm bench:check -- --sizes 1000,5000                 # what CI runs
pnpm bench:check -- --release                         # backend in the release profile (the product numbers)
pnpm bench:check -- --json-out /tmp/folio-bench.json  # keep the raw results
```

The webview script is `apps/desktop/scripts/bench-library.ts` (fixtures in `scripts/bench/fixtures.ts`, scale measurements in `scripts/bench/scale.ts`). It generates deterministic synthetic libraries and synthetic cover bytes, so it uses no personal data. It runs the same pure functions the app runs: `filterLibraryBooks`, `sortLibraryBooks`, `mergeLibraryItemFacets`, `libraryItemToBookDisplay`, the grid virtualizer, `BookCard`, the cover payload decoder, `CoverCache` and `CoverLoader`.

The backend benchmark is the ignored Rust test `library_bench::measure_library_scale` (`apps/desktop/src-tauri/src/library_bench.rs`). `pnpm bench:check` runs both, then compares them with `apps/desktop/scripts/bench-budgets.json` and exits 1 when a budget is exceeded. It needs no display, GPU or Tauri window.

## Library model (filter, search, sort)

These are the numbers from PR #42 (base `9b81966`, Node 22.22.3, 30 iterations). Each cell is median / p95 in ms.

| scenario | 1k | 5k | 20k |
|---|---|---|---|
| no criteria | 0.01/0.08 | 0.08/0.12 | 0.34/1.24 |
| search 'shadow' | 0.11/0.21 | 0.57/0.65 | 2.43/2.52 |
| search 1 char | 0.05/0.06 | 0.27/0.33 | 1.19/1.31 |
| exact ISBN | 0.16/0.25 | 0.81/0.86 | 3.52/3.89 |
| EPUB + needs metadata | 0.03/0.06 | 0.17/0.17 | 0.69/0.79 |
| 2 tags AND + author | 0.08/0.14 | 0.28/0.33 | 1.16/1.24 |
| sort title A–Z | 0.46/0.53 | 3.09/3.22 | 14.58/15.74 |
| sort author A–Z | 0.42/0.49 | 3.32/3.95 | 15.98/17.07 |
| sort year | 0.16/0.17 | 0.94/1.02 | 4.08/4.89 |
| search + EPUB + sort title | 0.11/0.11 | 0.59/0.66 | 2.51/2.63 |
| prune 200 selected | 0.05/0.07 | 0.26/0.33 | 1.13/1.34 |

Before the shared `Intl.Collator` fix in PR #42, text sorts took about 17 ms at 1k, 105 ms at 5k and 490–510 ms at 20k. The cause was `localeCompare` with options, which builds a collator on every comparison.

The final rerun on 2026-12-21 matched these numbers within noise. At 20k, title sort took 15.4/17.3 ms and author sort 16.2/17.4 ms. An earlier rerun under heavy load from parallel builds (load average 8–18) measured title sort at 20.1/37.8 ms. Text sorts at 20k sit near one frame, so they are the first numbers to watch.

## Cover delivery (#22)

### Decision: raw IPC response, not the asset protocol

`get_cover_blob` now returns a `tauri::ipc::Response` that carries the image bytes. The webview receives an `ArrayBuffer`. An empty body means "no cover", and the frontend sniffs the MIME type from the bytes (`features/covers/cover-payload.ts`). The command reads the file on a blocking worker (`spawn_blocking`), not on the main thread.

The asset protocol (`convertFileSrc`) was rejected for these reasons:

- **Security scope.** Covers are resolved from `covers.local_path` rows, and embedded covers are seeded on demand. Those paths are not guaranteed to sit under `$APPDATA`. To serve them, `assetProtocol.scope` would have to grow beyond the app-data directory, and that is exactly the "whole disk" exposure to avoid. The raw response keeps path resolution and file access in Rust, behind one command that takes an item id rather than a path.
- **Domain plan.** A *Cover asset* is an immutable, content-addressed image that the Library references (CONTEXT.md; ADR-0002/0004). Delivery by item id through the domain host fits that model. A file URL would tie the webview to today's on-disk layout.
- **Backwards safety.** The command name and arguments are unchanged. The decoder still accepts the legacy `{ mime, bytes: number[] }` shape, so an older backend or a test double keeps working.

The other cover commands (`get_author_photo_blob`, `get_pending_cover_preview`, `get_embedded_cover_preview`) still use `CoverBlob` JSON. They load one image per user action, not one per grid cell, so they are out of scope here.

### Frontend cache and loading policy

| policy | value | where |
|---|---|---|
| Cache maximum | **400 covers or 96 MiB of encoded bytes**, whichever comes first | `COVER_CACHE_MAX_ENTRIES`, `COVER_CACHE_MAX_BYTES` in `features/covers/cover-cache.ts` |
| Eviction | Least recently used first. Visible covers are evicted last; if the viewport alone exceeds the limit, the cache overflows until the viewport changes | `CoverCache` |
| Object URLs | Revoked on eviction, replacement, removal of the book, refresh and unmount | `CoverCache` |
| Concurrency | 4 requests in flight | `CoverLoader` |
| Cancellation | Queued requests and scheduled retries for covers that left the viewport are dropped before they reach the backend. A request already in flight cannot be aborted over IPC: its result is cached once, but it is not retried | `CoverLoader.setVisible` |
| Retry | 3 attempts in total, with backoff of 250 ms then 500 ms (capped at 4 s). After that the cover is `failed` and scrolling does not retry it; only an explicit refresh (Inspector/Edit) does | `DEFAULT_COVER_RETRY_POLICY` |

Pure tests: `pnpm test:covers` (31 tests covering eviction order, limits, revoke, protection, retry limits and cancellation).

### Cover measurements

These numbers come from `pnpm bench:library` on 2026-12-21 (Node 22.22.3, Apple Silicon, final run on the rebased branch; load average about 7 from parallel work). Times are median / p95 / max in ms.

The decode rows cover only the webview side: for the legacy path, `JSON.parse` of the number array plus the `Uint8Array` copy and `Blob` creation. They leave out Rust serialization and IPC transfer, which scale with the payload size column.

| scenario | ms (median / p95 / max) | IPC payload |
|---|---|---|
| 50 KB cover, legacy JSON number array | 0.57 / 0.59 / 0.59 | 179 KB (3.57×) |
| 50 KB cover, raw ArrayBuffer | 0.01 / 0.01 / 0.03 | 50 KB |
| 200 KB cover, legacy JSON number array | 2.21 / 2.72 / 2.74 | 714 KB (3.57×) |
| 200 KB cover, raw ArrayBuffer | 0.01 / 0.02 / 0.03 | 200 KB |
| 500 KB cover, legacy JSON number array | 5.62 / 6.37 / 6.65 | 1785 KB (3.57×) |
| 500 KB cover, raw ArrayBuffer | 0.04 / 0.05 / 0.05 | 500 KB |

The scroll simulation moves a 60-cover viewport from top to bottom in steps of 20 through the real loader and cache, using 200 KB covers and instant loads. It reports the synchronous cost of each viewport update:

| library | per update (median / p95 / max) | started | cancelled | peak cache |
|---|---|---|---|---|
| 1k | 0.02 / 0.02 / 0.16 | 252 | 748 | 252 entries / 49 MiB |
| 5k | 0.01 / 0.02 / 0.03 | 1052 | 3948 | 400 entries / 78 MiB |
| 20k | 0.01 / 0.01 / 0.63 | 4052 | 15948 | 400 entries / 78 MiB |

In summary, the raw path removes about 99% of the webview decode cost and 72% of the IPC payload per cover. In a fast scroll, most requests are cancelled before they reach the backend. Cover memory is bounded no matter how large the library is.

## Scale benchmark (#23)

### Fixtures

Both halves build the same kind of Library from a fixed seed (23, mulberry32), at 1k, 5k and 20k books:

- **Backend** (`library_bench::build_fixture`): a fresh SQLite database in a temp directory, opened through `open_db_at`, so every migration runs. Each book has one active file (5% have a second format), one or two authors from a pool of `max(50, n/8)`, tags from a pool of 12 (12% chance each), a 13-digit ISBN for 70%, a genre for 60%, a series for 35% and a cover row for 90%. The cover rows point round-robin at 200 synthetic JPEG-like files of 30–120 KB, so a 20k fixture stays near 30 MB on disk instead of gigabytes. The directory is removed when the fixture is dropped. Nothing touches the real app-data directory.
- **Webview** (`scripts/bench/fixtures.ts`): the same distributions as book rows, plus IPC payloads shaped like the Rust serialization of `get_library_items_light` and `get_library_item_facets`.

Nothing generated is committed; only the generators are. `fixture_is_deterministic_and_loads_through_the_command_queries` (part of `cargo test`) checks that two builds with the same seed give the same payload and that the temp directory is removed.

### What each metric measures

| metric | path | headless proxy for |
|---|---|---|
| Startup, backend | `open_db_at`, `library_items_light_from_conn`, `library_item_facets_from_conn`, `serde_json::to_vec` of both. These are the two calls `useLibraryData` makes before the first paint, with the same SQL as the commands | the backend half of startup |
| Query, items / facets | each SQL query alone, on an open connection | the database query cost |
| Startup, webview: parse + model | `JSON.parse` of both payloads, `mergeLibraryItemFacets`, `libraryItemToBookDisplay`, then filter and sort with no criteria (the first Result set) | the webview half of startup up to React state |
| Startup, webview: first viewport | mount the grid virtualizer (`@tanstack/react-virtual`, 1120×760 grid, 6 lanes) and render the first rows of `BookCard` to a string. Timed in its own loop on an already built model, after a forced GC and a warm-up of at least 10 runs and 250 ms, with at least 60 samples | the first render (warm JIT; see [CI flakiness](#ci-flakiness-and-the-measurement-fix)) |
| Startup, headless total | the three startup numbers added up (medians summed; worst cases summed) | startup without Tauri boot, webview boot or IPC transfer |
| Filter/search per keystroke | the worst of the search, format, status, tag, author and prune scenarios in the table above | filtering |
| Full re-sort | the worst of the title, author and year sorts | sorting |
| Scroll frame, headless | per step of one row, top to bottom (at most 400 steps): virtualizer range update through its offset observer, visible ids, `CoverCache.setProtected`, `CoverLoader.setVisible`, and rendering the visible cards (about 66) with `renderToStaticMarkup`. After a forced GC, one full pass (and at least 250 ms) is discarded as warm-up; then passes repeat, each with a fresh grid, cache and loader, until at least 400 frames are timed. The worst case gated is the **p95**, not the max | scrolling and rendering, without layout, paint or image decode |
| Cover cache/loader viewport update | the #22 scroll simulation (60 visible, steps of 20) | cover scheduling cost |
| Cover load, one / viewport | the stored-cover branch of `get_cover_blob_sync`: `open_db_at`, `latest_cover_path`, `cover_blob_from_path`, `cover_response_body`. A viewport is 60 covers spread over the Library, read one after another (the app runs 4 in flight, so a real viewport finishes sooner). Files are in the OS page cache after warm-up | cover loading on a warm disk |
| IPC payload | bytes of the two JSON responses | data volume across IPC |
| Memory: JS heap retained | heap held by the merged items plus book rows after a forced GC (`--expose-gc`) | webview memory of the Library model |
| Memory: backend RSS | process RSS (`ps`) right after a load, for the whole test process | backend memory, as a leak guard only |

### Measured numbers

Machine: Apple M3 Pro, 12 cores, 36 GiB, macOS 27.3 (Darwin 27.3.0, arm64), Node 22.22.3, rustc 1.93.0. 20 iterations per metric after warm-up. Other agents were building on the same machine (1-minute load average 3–4, 5-minute 10–11), so treat small differences as noise. Run: `pnpm bench:check -- --release` on 2026-12-21. Each cell is median / worst case (max); single numbers are deterministic or single readings.

| metric | unit | 1k | 5k | 20k | budget 1k | budget 5k | budget 20k |
|---|---|---|---|---|---|---|---|
| Startup, backend: open DB + items + facets + JSON | ms | 5.68 / 6.93 | 28.9 / 31.2 | 120 / 177 | 25 / 50 | 120 / 250 | 500 / 1000 |
| Query: `get_library_items_light` SQL | ms | 2.68 / 3.38 | 14.9 / 16.6 | 61.4 / 66.3 | 12 / 25 | 60 / 120 | 300 / 600 |
| Query: `get_library_item_facets` SQL | ms | 2.03 / 2.11 | 11.0 / 11.6 | 49.0 / 55.7 | 10 / 25 | 50 / 100 | 200 / 400 |
| Startup, webview: parse + book rows + first Result set | ms | 1.10 / 1.81 | 6.50 / 7.95 | 30.4 / 49.7 | 5 / 25 | 30 / 60 | 150 / 300 |
| Startup, webview: mount virtualizer + first viewport ¹ | ms | 1.44 / 1.80 | 1.41 / 1.65 | 1.44 / 1.74 | 10 / 60 | 10 / 50 | 10 / 50 |
| **Startup, headless total** | ms | 8.48 / 21.0 | 37.2 / 49.7 | 152 / 242 | 40 / 100 | 150 / 300 | 800 / 1000 |
| Filter/search per keystroke (worst scenario) | ms | 0.15 / 1.30 | 0.76 / 1.03 | 3.39 / 4.19 | 0.8 / 25 | 4 / 25 | 15 / 30 |
| Full re-sort (worst of title/author/year) | ms | 0.45 / 0.53 | 3.26 / 4.74 | 15.6 / 18.6 | 2 / 25 | 15 / 30 | 80 / 200 |
| Scroll frame, headless ¹ (median / **p95**) | ms | 2.60 / 3.46 | 2.55 / 3.01 | 2.76 / 4.02 | 12 / 25 p95 | 12 / 25 p95 | 12 / 25 p95 |
| Cover cache/loader viewport update | ms | 0.02 / 0.07 | 0.01 / 0.04 | 0.01 / 1.21 | 0.5 / 25 | 0.5 / 25 | 0.5 / 25 |
| Cover load: one stored cover | ms | 0.23 / 0.58 | 0.24 / 0.30 | 0.22 / 0.51 | 1 / 25 | 1 / 25 | 1 / 25 |
| Cover load: 60-cover viewport, sequential | ms | 13.7 / 15.7 | 14.3 / 15.0 | 13.5 / 14.4 | 60 / 120 | 60 / 120 | 60 / 120 |
| IPC payload: items + facets JSON | MiB | 0.46 | 2.30 | 9.29 | 0.6 | 3 | 12 |
| Memory: JS heap retained by the Library model | MiB | 0.94 | 4.78 | 19.2 | 2 | 12 | 40 |
| Memory: backend process RSS after load | MiB | 12.4 | 22.1 | 108 | 80 | 80 | 512 |

¹ Remeasured with the warm-up and sample changes from the [CI flakiness fix](#ci-flakiness-and-the-measurement-fix) (`pnpm bench:check`, same machine, same day; the webview numbers do not depend on the Rust profile). With the old method these rows read 1.70 / 12.2, 1.80 / 10.5 and 1.75 / 15.7 (first viewport, median / max) and 2.59 / 3.24, 2.59 / 14.9 and 2.57 / 15.0 (scroll, median / max). The scroll max is still 14–16 ms with the new method; it is printed but no longer gated. The headless total row was not remeasured.

The backend in the `test` profile (the unoptimized debug binary that `cargo test` builds, which is what CI measures) is 2.5–4× slower. In the same session it measured: startup, backend 24.2 / 25.4, 115 / 120 and 483 / 511 ms; items query 7.17 / 10.3, 41.5 / 43.7 and 164 / 185 ms; one cover 0.44 / 0.67, 0.41 / 0.48 and 0.41 / 0.55 ms; headless total 27.1 / 39.2, 124 / 135 and 513 / 569 ms (1k, 5k, 20k). The webview numbers do not depend on the Rust profile. The `test` budgets are in `bench-budgets.json`.

What the numbers say:

- Startup scales linearly and is dominated by the two SQL queries and the JSON round trip. At 20k the headless total is about 150 ms, well inside the 1 s budget below. Tauri and webview boot are not included.
- The worst-case scroll frame (about 15 ms at 5k and 20k) comes from a GC window during the run, not a per-step cost. The median frame stays at about 2.6 ms at every size, because virtualization bounds the work to about 66 cards. Since the CI flakiness fix the scroll worst case is gated on the p95 (see below).
- Backend RSS at 20k varied between 76 and 237 MiB across identical runs. It measures the whole test process, including allocator memory kept from earlier sizes, so it serves only as a leak guard.

### Regression budgets and headroom

`apps/desktop/scripts/bench-budgets.json` holds a median and a worst-case budget per metric and size. Webview metrics have one set (`node`); backend metrics have one for the `test` profile and one for `release`. `pnpm bench:check` fails when either the median or the worst case is over. The worst case is the slowest sample (`max`) unless the metric sets `"worst": "p95"`; only the headless scroll frame does. The check prints median, p95 and max for every metric, and the budget column names the statistic that is gated.

How the budgets were set, from the worst median and worst max seen across four runs on the machine above (two per Rust profile):

- **Timing medians: about 4×, rounded up**, with a floor of 0.5 ms. GitHub's `ubuntu-latest` runners have 4 vCPUs and are slower per core than an M3 Pro (an estimate of 1.5–2.5× for single-threaded JS, SQLite and Rust). They also share hardware with other jobs. 4× leaves room for both, so a run fails only on a real regression of roughly 1.6× or more on CI, or about 4× on a dev machine. Medians barely moved between runs (well under 10%), so the median is the signal to trust.
- **Timing worst cases: about 4× the worst max, at least 2× the median budget, and never under 25 ms.** One GC pause or scheduler hiccup can cost 10–20 ms at any size, so a single sample must not fail CI on its own.
- **IPC payload: 1.25×.** The payload is deterministic, so 25% growth means the response shape changed.
- **JS heap retained: 2×.** This is nearly deterministic; doubling means the row model grew.
- **Backend RSS: 80 MiB at 1k/5k, 512 MiB at 20k.** A loose leak guard because the reading is process-wide and noisy (see above).
- One exception to the rule: the release headless total at 20k has a worst-case budget of 1000 ms, not 2000 ms, so it matches the 1 s product budget below.

These are **regression** budgets. They catch a change that makes things clearly slower. They are not the user-facing targets. Those are the product budgets in the next section, judged on an Apple Silicon machine in the release profile. Once CI has a few runs, read the real runner numbers from the `Library scale budgets` step log and tighten the budgets if they turn out loose.

### CI flakiness and the measurement fix

The `Library scale budgets` step failed on GitHub runners for identical code. Two webview metrics decided it: the first-viewport median and the 1k scroll-frame max. All other metrics, backend included, passed with wide margins in every run. Numbers from the step logs (ms; median / max; "fail" marks an exceeded budget):

| run | machine (4 vCPU, 16 GiB) | first viewport 1k | first viewport 5k | scroll 1k | scroll 5k | parse + model 5k | result |
|---|---|---|---|---|---|---|---|
| PR #52 `50906016311` | Intel Xeon Platinum 8573C, Azure | 3.02 / 21.7 | 3.68 / 16.2 | 4.40 / 22.1 | 4.30 / 25.3 | 10.3 / 13.4 | pass |
| main `50907016020` | AMD EPYC 9V74, Azure | 4.24 / 26.5 | **16.1** / 18.6 | 6.02 / **29.1** | 5.91 / 29.3 | 17.1 / 19.9 | fail |
| PR #53 `50908971928` | AMD EPYC 9V74, Azure | 5.01 / 21.3 | 5.28 / 16.3 | 4.75 / 23.8 | 4.59 / 22.9 | 11.6 / 18.2 | pass |
| main `50909910616` | AMD EPYC 9V74, Azure | 4.43 / 27.6 | **15.8** / 18.8 | 5.85 / **30.2** | 5.73 / 28.3 | 15.9 / 16.6 | fail |
| PR #54 `50912283773` attempt 1 | AMD EPYC 9V74, Azure | **16.8** / 27.3 | **16.2** / 18.5 | 5.98 / **29.5** | 5.93 / 30.1 | 17.1 / 18.7 | fail |
| PR #54 `50912283773` attempt 2 | Intel Xeon 6975P-C, AWS | 2.59 / 19.3 | **11.2** / 14.4 | 3.73 / 20.1 | 3.64 / 19.9 | 9.23 / 10.4 | fail |

Budgets at the time: first viewport median 10 (max 60 at 1k, 50 at 5k); scroll max 25 at 1k, 80 at 5k, median 12. Backend metrics in the same runs stayed at 25–50% of their `test` budgets (for example, startup backend at 5k was 202–297 ms against 500).

**Cause.** Two problems in how the two metrics were measured, not in the code being measured:

- *First viewport* was timed straight after the parse in the same loop, with only 3 warm-up runs. The parse allocates the whole payload and model, and the render ran inside the heap work that followed. With `--trace-gc` locally, every run of slow samples (3–6× steady state, 8–16 ms instead of 1.5–2.5 ms, several in a row) started right after a mark-compact GC, and no GC pause fell inside them: the cost is the heap settling after the collection, on top of a JIT that was not yet warm. On a 4-vCPU runner, that window covers enough of the 20 samples to move the median, so the median flipped between two modes (about 3–5 ms or about 11–17 ms). A 1-CPU Linux container (`docker run --cpus=1`, Node 22) reproduced it with the old code: in one of two runs the median rose to 6.1 ms (1k) and 8.0 ms (5k), against about 2 ms in the other.
- *Scroll frame worst case* was the raw max of one pass (about 165 frames at 1k), so a single GC window decided the result. The max is 14–17 ms locally and 20–30 ms on runners at every size, and the median is flat, so the max says nothing about the per-frame cost.

**Change** (`scripts/bench/scale.ts`, `scripts/bench-check.ts`):

- First viewport is timed in its own loop on an already built model, after a forced GC (`--expose-gc`) and a warm-up of at least 10 runs **and** 250 ms, with at least 60 samples. In the app the parse and the first render are separate tasks too, so the render no longer pays for the parse's garbage.
- Scroll runs after a forced GC and one discarded full pass (at least 250 ms), so cards with covers and cache eviction are warm. Measured passes then repeat with a fresh grid, cache and loader until at least 400 frames are timed (3 passes at 1k, 1 at 5k and 20k).
- The scroll worst case is gated on the **p95** (`"worst": "p95"` in `bench-budgets.json`) instead of the max. A regression in per-frame work moves the median and the p95 together; a single GC window moves only the max. `pnpm bench:check` now prints median, p95 and max for every metric.

**Budgets.** No CI-specific profile was added; the strict budgets stay as they were for every backend metric and for every other webview metric:

- First viewport: unchanged (median 10, max 60/50/50). The new median is 1.4–1.5 ms locally and 1.5–2.0 ms in three 1-CPU container runs (old method: up to 6–8 ms there). CI ran at 2.6–5.3 ms in its fast mode with the old method, which is the steady state the new method measures, so 10 ms leaves about 2× headroom over the slowest runner and 6× locally.
- Scroll worst case: **p95 ≤ 25 ms at every size** (was max ≤ 25 at 1k and ≤ 80 at 5k/20k). Median budget unchanged at 12. The p95 is 2.9–4.0 ms locally and 3.5–6.3 ms in three 1-CPU container runs; the CI p95 has not been measured yet, but the CI median was 3.6–6.0 ms, so 25 ms (1.5 frames) leaves at least 3× over an expected runner p95. This is tighter than before at 5k and 20k.

If the first CI runs with this change show a scroll p95 above about 12 ms or a first-viewport median above about 6 ms, revisit these numbers with the logs, not by raising the budget blindly.

**Verification** (2026-12-21, the M3 Pro machine above, load average 8–11 from other work): five runs of `pnpm bench:check -- --sizes 1000,5000` all passed, with first viewport 1.45–1.50 / 1.68–1.99 ms at 1k and 1.41–1.54 / 1.68–1.96 ms at 5k (median / max), and scroll 2.59–2.67 / 3.00–3.56 ms at 1k and 2.61–2.85 / 2.92–3.61 ms at 5k (median / p95). Negative checks: a 0.2 ms busy-wait injected into `BookCard` (about +13 ms per scroll frame) failed the scroll budget at 1k and 5k (median 15.9, p95 27.4–27.6); a backend items-query budget tightened to 2 ms at 1k failed with median 7.30. Neither change was committed.

### What runs in CI and what runs by hand

- **CI** (`.github/workflows/ci.yml`, step `Library scale budgets`): `pnpm bench:check -- --sizes 1000,5000`. It runs after `pnpm check`, so the Rust benchmark reuses the debug test binary that `cargo test` already built and adds no compile time. It takes about 12 s on the machine above; expect under a minute on a runner.
- **By hand**: 20k (`pnpm bench:check`), and the release profile (`pnpm bench:check -- --release`, about 2 minutes of extra build the first time). Leaving 20k out keeps CI fast: the 20k debug backend alone takes about 25 s locally. Leaving release out avoids a second full Rust build on every push.

### Not measured headless (needs the Tauri window)

These need the mounted Tauri window, a webview with layout and a GPU, so they stay out of CI. They have not been measured; no numbers are claimed for them:

- **Real startup**: process launch, Tauri and webview boot, splash screen, IPC transfer time of the 2–9 MiB payloads, and React commit into the DOM.
- **Real scrolling and rendering**: layout, paint, compositing and image decode per frame. The headless scroll frame above covers only the JavaScript part.
- **Real cover loading**: a cold disk, the 4-in-flight concurrency over real IPC, and embedded-cover seeding (`maybe_seed_embedded_cover_for_item`, which opens the EPUB).
- **Webview process memory** (WKWebView or WebKitGTK RSS) and the backend process RSS in the running app.

How to measure them by hand, with a scratch app-data directory and never the real Library:

1. Build a release app: `pnpm -C apps/desktop build:tauri`.
2. Keep a fixture: `FOLIO_BENCH_FIXTURE_DIR=/tmp/folio-fixtures FOLIO_BENCH_SIZES=20000 cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --lib library_bench::measure_library_scale -- --ignored --nocapture`. This leaves `/tmp/folio-fixtures/library-20000/folio.db` and its `covers/`; the directory must not exist yet. The files that books point to do not exist, so leave the Library Health and Organizer views alone. Put the database at `folio.db` in the app-data directory of a separate macOS user account, or of a copy of the app with a different bundle identifier, so the real Library is never opened or overwritten.
3. Launch the app and read the `[perf] initialLoad quick lightItems=… durationMs=…` and `[perf] hydrateLibraryFacets …` lines in the webview console (Safari Web Inspector on macOS). Also read the `perf:get_library_items_light` and `perf:get_library_item_facets` lines in the Rust log.
4. For frames, record a timeline in Web Inspector while you scroll the grid from top to bottom, and note the median and worst frame.
5. For memory, read the RSS of the app process and the WebContent process in Activity Monitor after the first load and after a full scroll.

Report those numbers here next to the headless ones, with the machine.

## Server-side projection and paging (#24): not now

**Decision:** keep filtering, sorting and projection in the webview. Every per-keystroke scenario at 20k books stays under 4 ms at p95, and a full text re-sort at 20k takes about one frame at the median (14.6–16.2 ms; about 20 ms under heavy load) and stays well inside the 50 ms reorder budget, even under load. Cover memory no longer grows with library size. Moving these across the backend boundary would add IPC round trips, and would make Batch selection and facet correctness across pages harder (see CONTEXT.md: *Batch selection* may include books outside the Result set). Nothing measured justifies that cost.

### Budget that reopens #24

Use `pnpm bench:library` (and `pnpm bench:check -- --release` for startup) on an Apple Silicon development machine with no other builds running. Reopen #24 when **any** of these is exceeded in two consecutive runs:

| budget | threshold | today at 20k |
|---|---|---|
| Per-keystroke criteria change (search, format, status, tags, entities, prune), p95 | **> 8 ms** (half a 60 Hz frame) at the largest supported size | ≤ 3.9 ms |
| One-off reorder (any sort over all books), p95 | **> 50 ms** at the largest supported size | 15.7–17.4 ms; up to 37.8 ms under heavy load |
| Supported library size | The supported target grows beyond **20k books** and either budget above fails at the new size | 20k |
| Cover cache | Peak exceeds `COVER_CACHE_MAX_ENTRIES`/`COVER_CACHE_MAX_BYTES` outside the documented viewport overflow | 400 entries / 78 MiB |
| Initial library load (`get_library_items_light` + `get_library_item_facets` plus first render), measured in the app | **> 1 s** at 20k books | not measured in the app; headless proxy 152 / 242 ms (median / max, release) |

If a budget fails, first try a client-side fix, as PR #42 did with the collator. Reach for backend paging only when the bottleneck is data volume across IPC rather than an algorithm.

### Not yet measured

The scale benchmark above covers startup, query, filtering, a scroll proxy, cover loading and memory headlessly. What still needs the running app is listed under [Not measured headless](#not-measured-headless-needs-the-tauri-window).
