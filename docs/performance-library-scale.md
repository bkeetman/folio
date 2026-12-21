# Library performance at scale

Status: measured on 2026-12-21. Refs #22 (cover delivery), #23 (benchmarks), #24 (server-side paging decision).

This page records what Folio measures for large libraries, the decisions taken from those numbers, and the budget that would reopen server-side projection and paging (#24). It replaces the open questions in the older Dutch proposal, [performance-library-scale-proposal.md](performance-library-scale-proposal.md), for the parts it covers.

## How to reproduce

```sh
pnpm bench:library                                    # 1k, 5k, 20k items, 30 iterations
pnpm bench:library -- --sizes 1000,5000,20000 --iterations 30 --json
```

The script is `apps/desktop/scripts/bench-library.ts`. It generates deterministic synthetic libraries and synthetic cover bytes, so it uses no personal data. It runs the same pure functions the app runs: `filterLibraryBooks`, `sortLibraryBooks`, the cover payload decoder, `CoverCache` and `CoverLoader`.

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

## Server-side projection and paging (#24): not now

**Decision:** keep filtering, sorting and projection in the webview. Every per-keystroke scenario at 20k books stays under 4 ms at p95, and a full text re-sort at 20k takes about one frame at the median (14.6–16.2 ms; about 20 ms under heavy load) and stays well inside the 50 ms reorder budget, even under load. Cover memory no longer grows with library size. Moving these across the backend boundary would add IPC round trips, and would make Batch selection and facet correctness across pages harder (see CONTEXT.md: *Batch selection* may include books outside the Result set). Nothing measured justifies that cost.

### Budget that reopens #24

Use `pnpm bench:library` on an Apple Silicon development machine with no other builds running. Reopen #24 when **any** of these is exceeded in two consecutive runs:

| budget | threshold | today at 20k |
|---|---|---|
| Per-keystroke criteria change (search, format, status, tags, entities, prune), p95 | **> 8 ms** (half a 60 Hz frame) at the largest supported size | ≤ 3.9 ms |
| One-off reorder (any sort over all books), p95 | **> 50 ms** at the largest supported size | 15.7–17.4 ms; up to 37.8 ms under heavy load |
| Supported library size | The supported target grows beyond **20k books** and either budget above fails at the new size | 20k |
| Cover cache | Peak exceeds `COVER_CACHE_MAX_ENTRIES`/`COVER_CACHE_MAX_BYTES` outside the documented viewport overflow | 400 entries / 78 MiB |
| Initial library load (`get_library_items` plus first render), measured in the app | **> 1 s** at 20k books | not yet measured (see below) |

If a budget fails, first try a client-side fix, as PR #42 did with the collator. Reach for backend paging only when the bottleneck is data volume across IPC rather than an algorithm.

### Not yet measured (#23 remainder)

- Startup and `get_library_items` payload size and parse time at 1k/5k/20k. This needs a synthetic SQLite fixture and the Tauri runtime.
- Real scrolling, rendering and image decode in the webview. The grid and list are virtualised, so DOM work is bounded by the viewport, but frame times need a browser with layout.
- Process memory (RSS). The cover cache bound above is the only memory number measured so far.
