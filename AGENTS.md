# AGENTS
# Folio repository guide for agentic coding.
# Keep this file up to date as the repo evolves.

## Workspace overview
- Monorepo with pnpm workspaces.
- apps/desktop: Tauri + React (Vite) desktop app.
- packages/core: Node/TS core services (scanner, metadata, enrichment, organizer).
- apps/desktop/src-tauri: Rust backend for Tauri.
- docs/: GitHub Pages download site (static).
- scripts/: release helper scripts (latest.json generation).

## Tooling versions
- Node: 22.x (see README).
- pnpm: 10.28.2 (root packageManager).
- Tauri CLI: 2.9.6.
- TypeScript: 5.9.x.

## Install
- From repo root: `pnpm install`.

## Common commands (root)
- Dev (desktop): `pnpm dev` (runs the complete Tauri app).
- Dev (web only): `pnpm dev:web` (runs Vite in apps/desktop).
- Build (desktop): `pnpm build`.
- Lint (desktop): `pnpm lint`.
- Full verification: `pnpm check`.

## Desktop app commands (apps/desktop)
- Dev: `pnpm -C apps/desktop dev`.
- Tauri dev: `pnpm -C apps/desktop dev:tauri`.
- Build: `pnpm -C apps/desktop build`.
- Tauri build: `pnpm -C apps/desktop build:tauri`.
- Lint: `pnpm -C apps/desktop lint`.

## Core package commands (packages/core)
- Build: `pnpm -C packages/core build`.
- DB generate: `pnpm -C packages/core db:generate`.
- DB migrate: `pnpm -C packages/core db:migrate`.
- CLI scan: `pnpm -C packages/core scan "<path>" --db "./folio.db"`.
- CLI enrich: `pnpm -C packages/core enrich --item <id> --isbn <isbn> --db "./folio.db"`.
- CLI list: `pnpm -C packages/core list --db "./folio.db"`.

## Tests
- Frontend platform tests use Node's test runner through `tsx`; no general UI test runner is configured.
- If adding tests, document the single-test command here.
- Apple Books provider tests: `pnpm -C packages/core exec tsx --test src/enrichment/providers/apple-books.test.ts`.
- Folio CLI/MCP shared interface tests: `pnpm -C packages/core test:folio`.
- Folio desktop metadata proposal tests: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml folio_metadata_changes::tests`.
- Platform adapter tests: `pnpm -C apps/desktop test:platform`.
- Changes model tests: `pnpm -C apps/desktop test:changes`.
- eReader route tests (state model, controller, route render): `pnpm test:ereader`. Single test: `pnpm -C apps/desktop exec tsx --tsconfig tsconfig.app.json --test src/features/ereader/<name>.test.ts` (`ereader-model`, `ereader-controller`, `ereader-route`); `--tsconfig tsconfig.app.json` gives tsx the automatic JSX runtime for the imported route components.
- Route-aware toolbar tests (issue #17: every route titled, Books-only search and Covers/Details controls, focus order equals visual order): `pnpm test:toolbar`. Single test: `pnpm -C apps/desktop exec tsx --tsconfig tsconfig.app.json --test src/sections/route-toolbar.test.ts`.
- Background operation model tests: `pnpm -C apps/desktop test:operations`.
- Sidebar navigation tests (issue #18: per-route aria-current, groups, pinned Settings, scroll region, token contrast): `pnpm test:sidebar`. Single file: `pnpm -C apps/desktop exec tsx --tsconfig tsconfig.app.json --test src/features/sidebar/<name>.test.ts` (`sidebar-nav`, `sidebar-contrast`).
- Library route model tests: `pnpm -C apps/desktop test:library`.
- Organizer and Settings route tests (route render without the shell, outcome messages, Library preferences mapping): `pnpm test:organizer-settings`. Single test: `pnpm -C apps/desktop exec tsx --tsconfig tsconfig.app.json --test src/features/organizer/organizer-route.test.ts` (or `src/features/settings/settings-route.test.ts`, `src/preferences/library-preferences.test.ts`). Preference ownership: `docs/preferences-ownership.md`.
- Operation feedback helper test: `pnpm -C apps/desktop exec tsx --test src/operations/operation-feedback.test.ts` (part of `pnpm test:operations`).
- Locale tests (every locale resolves every en key, placeholders match, Library workspace strings translated, plural forms present): `pnpm test:i18n` (or `pnpm -C apps/desktop exec tsx --test src/locales/locales.test.ts`). de/es/fr/it/pl/pt spread `enTranslation` and override a translated subset; nl is a full translation; `fallbackLng` is `en`.
- Library filter/active-filter/saved-view/workspace single tests: `pnpm -C apps/desktop exec tsx --test src/features/library/<name>.test.ts` (e.g. `active-filters`, `saved-views`, `library-workspace`, `library-model`).
- Library model benchmark (issues #22/#23; includes cover delivery): `pnpm bench:library` (options: `-- --sizes 1000,5000,20000 --iterations 30 --json`).
- Library scale regression check (issue #23; webview + Rust backend against `apps/desktop/scripts/bench-budgets.json`, exits 1 over budget): `pnpm bench:check` (1k/5k/20k, Rust test profile). CI runs `pnpm bench:check -- --sizes 1000,5000`; product numbers: `pnpm bench:check -- --release`; other options `--skip-rust`, `--iterations N`, `--json-out <file>`.
- Rust scale benchmark alone (ignored test, temp SQLite fixture): `FOLIO_BENCH_SIZES=1000,5000 cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --lib library_bench::measure_library_scale -- --ignored --nocapture`. Fixture determinism test: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml library_bench::fixture_is_deterministic`.
- Library load helpers (facet merge, book rows): `pnpm -C apps/desktop exec tsx --test src/features/library/library-load.test.ts`.
- Cover cache/loader/payload tests (issue #22): `pnpm test:covers` (single file: `pnpm -C apps/desktop exec tsx --test src/features/covers/cover-cache.test.ts`).
- Cover delivery tests (Rust): `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml cover_delivery::tests`.
- Performance budgets and the server-side paging decision: `docs/performance-library-scale.md`.
- Changes retry tests (Rust): `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml changes_retry_tests`.
- Author metadata merge tests (Rust): `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml author_metadata::tests`.
- Author metadata live source probe (manual, network): `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml author_metadata::tests::live_source_probe -- --ignored --nocapture`.
- Domain foundation tests: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml domain::`.
- eReader scan path filter tests (Rust): `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml ereader_scan_tests`.

## Linting and formatting
- ESLint config: `apps/desktop/eslint.config.js`.
- Flat config with `@eslint/js`, `typescript-eslint`, `eslint-plugin-react-hooks`, `eslint-plugin-react-refresh`.
- There is no Prettier or Biome config in repo.
- Formatting should follow existing files (2 spaces, trailing commas where present).

## TypeScript configuration
- apps/desktop uses Vite + React TS configs:
  - `apps/desktop/tsconfig.app.json`
  - `apps/desktop/tsconfig.node.json`
- packages/core uses `packages/core/tsconfig.json` with `strict: true`.

## Rust / Tauri
- Rust backend lives in `apps/desktop/src-tauri`.
- Tauri config: `apps/desktop/src-tauri/tauri.conf.json`.
- Cargo manifest: `apps/desktop/src-tauri/Cargo.toml`.
- Build commands are wired via Tauri CLI.

## Releases
- Tag a release (e.g. `v0.1.19`) and push to trigger GitHub Actions.
- Release workflow: `.github/workflows/release.yml`.
- Updater manifest is generated and committed via workflow (`docs/latest.json`).
- GitHub Pages deploys `docs/` via `.github/workflows/pages.yml`.
- Versioning must stay in sync:
  - `apps/desktop/src-tauri/tauri.conf.json` version
  - `apps/desktop/package.json` version
  - release tag (e.g. `v0.1.19`)

## Download page
- `docs/index.html` reads `docs/latest.json` at runtime.
- `scripts/generate-updater.js` builds `docs/latest.json` and now includes:
  - `platforms` (Tauri updater signature).
  - `downloads` (direct OS asset links).

## Coding conventions (general)
- Prefer small, focused changes; avoid refactors in bugfixes.
- Match existing patterns in each area (React, Node, Rust).
- Avoid `any` and TS ignore directives.
- Use explicit typing where inference is unclear.
- Use `const` by default; `let` only when reassigning.

## Imports
- Group imports by source:
  1) third-party
  2) workspace/internal
  3) relative
- Keep import order stable; avoid duplicate imports.
- Prefer named imports over default when modules export named APIs.

## React / UI (apps/desktop)
- Functional components, hooks-based.
- Keep components small and focused.
- Use `useEffect` dependencies correctly (no suppressed deps).
- Prefer lifting state rather than global mutable state.
- Avoid excessive re-renders; memoize only when needed.
- For async user actions/data fetches, always provide visible loading feedback (spinner/skeleton/progress) and disable conflicting actions while in flight.
- Avoid UI jank: keep interactions responsive and prefer incremental rendering for large lists/cards.

## Styling
- Desktop UI uses Tailwind + shadcn/ui (see `apps/desktop/src/index.css` and `apps/desktop/src/components/ui`).
- Keep class names semantic and consistent with existing styles.
- Avoid adding new styling frameworks unless approved.

## Node / Core (packages/core)
- ES modules (`"type": "module"`).
- TypeScript strict mode enabled.
- Keep CLI input validation explicit and user-friendly.
- Prefer pure functions for core logic; isolate side effects.

## Rust
- Favor explicit error handling with `Result`.
- Avoid panics in normal flows.
- Keep Tauri commands small; push heavy logic to core helpers.
- Do not run blocking DB/network work on the UI thread in Tauri commands. Use async commands with `tauri::async_runtime::spawn_blocking` (or equivalent) for heavy work.

## Error handling
- Surface actionable error messages (include context, not stack traces for users).
- Never swallow errors silently.
- In UI, show user-facing errors; in core, propagate errors.

## Naming conventions
- TS/JS: camelCase for variables/functions, PascalCase for components and types.
- Rust: snake_case for functions/vars, PascalCase for types.
- Files: kebab-case or existing naming in the folder.

## Files to check before editing
- `apps/desktop/eslint.config.js` for lint rules.
- `apps/desktop/src-tauri/tauri.conf.json` for app version and updater config.
- `scripts/generate-updater.js` for release manifest logic.
- `docs/index.html` and `docs/style.css` for downloads page.

## Cursor / Copilot rules
- No `.cursorrules`, `.cursor/rules`, or `.github/copilot-instructions.md` found.

## Notes for agents
- Keep changes atomic; avoid mixing concerns in one commit.
- Do not edit unrelated files that are already dirty in the working tree.
- If you add tests, document the exact single-test command here.

## Agent skills

### Issue tracker

Work is tracked in GitHub Issues; external pull requests are not a triage request surface. See `docs/agents/issue-tracker.md`.

### Triage labels

The repository uses the canonical engineering-skill label vocabulary. See `docs/agents/triage-labels.md`.

### Domain docs

Domain documentation uses a single-context layout. See `docs/agents/domain.md`.

- Batch selection, review, and retry tests: `pnpm test:library`.
- Batch EPUB and transactional Save fixtures: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml batch_write_tests`.
- Batch EPUB review regressions: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml retrying_an_older_failed_batch` and `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml cover_removal_preserves_an_xhtml`.
- Batch-edit panel regression tests: `pnpm -C apps/desktop exec tsx --test src/features/library/batch-edit.test.ts`.
- Sleep-screen placement tests (included in `pnpm test:ereader`): `pnpm -C apps/desktop exec tsx --test src/features/ereader/sleep-screen-model.test.ts`.
- Mock sleep-screen export tests: `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml sleep_screens::tests`.

- Original sleep gallery generator/raster tests (included in `pnpm test:ereader`): `pnpm -C apps/desktop exec tsx --test src/features/ereader/sleep-screen-designs.test.ts`.
