<!-- Generated from AGENTS.md by scripts/sync_agent_docs.py for GitHub Copilot. Edit AGENTS.md, then run the script. -->

# GameDweller — instructions for AI coding assistants

This file tells an AI assistant (and any contributor) how this repository works and which
rules a change must follow. `CLAUDE.md`, `GEMINI.md` and `.github/copilot-instructions.md`
are generated copies of it: edit `AGENTS.md` only, then run
`python scripts/sync_agent_docs.py` (the CI fails when a copy is out of date).

## The project

GameDweller is a Windows desktop application: the user searches for a PC game, GameDweller
finds releases on the user's sites (indexers), has the user's torrent client download the
chosen one, checks it, tests it in a Sandboxie box, then installs and launches the game.
License: GPL-3.0-only.

- **Stack**: Rust 2024 (toolchain pinned in `rust-toolchain.toml`), Tauri 2, SvelteKit
  single-page interface (Svelte 5 runes, TypeScript, Tailwind 4), SQLite through `sqlx`.
- **Windows only**: WebView2, Windows Credential Manager, Sandboxie Classic, ETW. Code that
  calls the Windows API sits behind `#[cfg(windows)]` with a stub for other systems, so the
  crates still build and test elsewhere.
- **Languages**: the interface, the error messages, the game data and the installer exist in
  English, French, Spanish, Italian and German.

## Repository layout

| Path | Content |
|---|---|
| `src-tauri/` | Tauri shell: commands (`src/commands/<area>.rs`), application state (`state.rs`), background workers (`workers/`), events (`events.rs`), installation, sandbox test and game launcher orchestration |
| `crates/gd-common` | Small shared helpers without dependencies: time and civil dates (`time`), text (accents, compact names, hexadecimal, log decoding), HTML references (`html::unescape`), file names (`files`), `sync::lock` and the Windows basics (`win`: strings, handles, starting programs, processes) |
| `crates/gd-core` | Domain models, SQLite repositories, activity log, settings, secrets, folder checks |
| `crates/gd-metadata` | Steam Store and IGDB clients, metadata cache, game type filter |
| `crates/gd-indexers` | Definition catalog, Cardigann engine, Torznab client, search, release name parser, relevance score |
| `crates/gd-clients` | Torrent client trait and the qBittorrent, Transmission, Deluge and µTorrent connectors |
| `crates/gd-security` | Pre-download checks, static analysis, verdicts |
| `crates/gd-sandbox` | Sandboxie detection, installation and box control |
| `crates/gd-monitor` | ETW collection, box analysis, rule engine, test report |
| `crates/gd-install` | Release type detection, extraction, silent installation, executable detection, components of Windows a game needs |
| `crates/gd-probe` | Helper binary bundled with the application (runs inside the box and as ETW collector) |
| `vendor/librqbit-tracker-comms` | Modified copy of the part of `librqbit` that talks to the trackers, which also keeps the seeds and peers they announce; read its `README.md` before updating `librqbit` |
| `migrations/` | SQLite migrations, numbered; applied in order at startup |
| `src/routes/` | Pages (Discover, Library, Downloads, Indexers, Activity, Settings, first-launch assistant) |
| `src/lib/api/` | Typed wrappers of the Tauri commands (`index.ts`) and the types mirroring the Rust structures (`types.ts`) |
| `src/lib/components/` | Svelte components, grouped by area (`downloads/`, `indexers/`, `install/`, `security/`, `settings/`, `games/`) |
| `src/lib/stores/`, `src/lib/utils/` | Shared state (`*.svelte.ts`) and pure helpers (tested with Vitest) |
| `src/lib/i18n/` | Dictionaries `en.json`, `fr.json`, `es.json`, `it.json`, `de.json` |
| `docs/` | Architecture, security rules, Sandboxie, releasing, contributing |
| `site/` | Page of the project on GitHub Pages: template, style, texts in the five languages, screenshots |
| `scripts/` | Release helpers, build of the page of the project, Sandboxie pin, this file's synchronisation |

Read `docs/architecture.md` before a change that crosses several crates, and
`docs/security-rules.md` before touching downloads, analysis, sandbox tests or installation.

## Commands

```sh
pnpm install                 # interface dependencies (pnpm 10, Node.js 22)
pnpm tauri dev               # run the application in development mode
pnpm tauri build             # build the NSIS installer

# What the CI runs (on windows-latest); run them before proposing a change:
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
pnpm check                   # svelte-check
pnpm lint                    # ESLint
pnpm test                    # Vitest
python scripts/sync_agent_docs.py --check
python scripts/build_site.py _site   # page of the project, to open in a browser
```

`pnpm build` must run once before the Rust build (Tauri embeds the built interface). The
sandbox test needs `gd-probe.exe` next to the application: `cargo build -p gd-probe`.
`cargo run -p gd-indexers --example catalog_probe -- "Portal 2" thepiratebay` downloads the
definition catalog and runs a search on some sites, with the engine debug logs.
`cargo run -p gd-metadata --example company_probe -- "From Software"` lists the games of a
publisher or a studio, as the Discover page does.

The checks also run on Linux (the application itself runs on Windows only) once the Tauri
libraries are installed: `apt install libwebkit2gtk-4.1-dev libgtk-3-dev
libayatana-appindicator3-dev librsvg2-dev`. The code behind `#[cfg(windows)]` is then not
compiled: only the CI checks it.

## Rules that every change follows

- **No `unwrap()` or `expect()`** outside tests (denied by Clippy). Return typed errors with
  a clear message.
- **No secret in clear**: passwords, API keys, cookies and passkeys go to the Windows
  Credential Manager (`gd_core::secrets`); the database stores the name of the entry only.
  Never write a secret, or a URL that contains one, in a log. The address of a tracker holds a
  passkey: only its site is shown (`gd_clients::Tracker`, `gd_clients::redact_links`).
- **Nothing downloaded is executed on the real machine** without an explicit action of the
  user. Tests run in the Sandboxie box.
- **Every outgoing network request has a timeout** and a fallback (cached data, partial
  results or an explicit error).
- **The interface never blocks**: long operations are asynchronous and show progress.
- **Never present a release as "safe"**: verdicts say what was or was not detected.
- **Every user-facing text is translated** in the five dictionaries, with the same keys and
  the same placeholders (a unit test checks it).
- **No dead code**: remove what is no longer used instead of keeping it "for later".
- **No duplication**: before writing a helper, look for an existing one (`gd-common`,
  `src/lib/utils`, `src/lib/components`); when the same code would appear twice, make it a
  shared function or component.

## Rust conventions

- Errors: `thiserror` enums with a `code()` method returning a stable code such as
  `client.auth`. Commands return `CommandError { code, message, detail }`; the interface
  shows the translation of `errors.<code>` (with `{detail}`), or `message` when there is
  none. A new code needs its `errors.*` key in the five dictionaries.
- Timestamps are Unix epoch milliseconds (`gd_common::time::now_ms`, re-exported by
  `gd_core::time`). JSON columns are stored as text.
- Mutexes are locked with `gd_common::sync::lock` (recovers a poisoned lock); Windows UTF-16
  strings come from `gd_common::win::wide`; a Windows handle to close is held by
  `gd_common::win::OwnedHandle`; programs started with administrator rights go through
  `gd_common::win::start_elevated`, console programs through `gd_common::win::quiet_command`.
- Database: `sqlx` query API (not the compile-time macros), covered by repository tests on
  an in-memory migrated database (`Database::in_memory`). A schema change is a new
  migration file with the next number; never edit a published migration.
- HTTP: one client per use with explicit timeouts; indexers use
  `gd_indexers::USER_AGENT`. A torrent client answer is a success for any 2xx status.
- Tests live next to the code (`#[cfg(test)] mod tests`); fake HTTP servers are in
  `gd-clients/src/test_server.rs` and the Cardigann engine tests.
- Formatting by `rustfmt`, imports grouped as std, external crates, then `crate::`.

## Interface conventions

- Svelte 5 runes only (`$state`, `$derived`, `$effect`, `$props`, `$bindable`); components
  take callbacks (`onclose`, `onsaved`…) rather than dispatching events.
- The backend is reached only through `src/lib/api` (`call()` turns failures into `ApiError`).
  Show errors with `notifyError(error)` (toast) or `errorMessage(error)` (inline).
- Events of the application are followed with `onEvent` (`src/lib/api/events.ts`), which
  types their payloads; a new event is declared there.
- Texts: `t('area.key', { placeholder })`; plural forms use the ICU-like syntax already in
  the dictionaries (`{count, plural, one {…} other {…}}`).
- Reuse the shared components (`Modal`, `ConfirmDialog`, `EmptyState`, `Spinner`, `Icon`,
  `Field`, `CheckField`, `Toggle`, `ImageZoom`, `LoadingState`, `ResultLine`, `SortButton`,
  `IndexerList`…) and the CSS classes of `src/app.css` (`btn`, `btn-primary`, `btn-sm`, `chip`,
  `tag`, `callout`, `choice`, `input`, `label`) with the theme colours (`text-muted`,
  `border-line`, `bg-elevated`, `text-accent`…).
- The first-launch assistant, the indexers (list, catalog, forms) and the choice of the torrent
  client are the same as in Cinearr, the sister application of the same author: same layout, same
  order, same words. What only GameDweller has is added without moving the rest.
- Settings are read from `appState.settings` and saved with `saveSettings` or
  `saveSettingsWithNotice` (`src/lib/stores/settings.svelte.ts`).

## Adding a Tauri command

1. Write the function in `src-tauri/src/commands/<area>.rs` (business logic stays in a crate).
2. Register it in `generate_handler!` in `src-tauri/src/lib.rs`.
3. Add its wrapper to `src/lib/api/index.ts` and its types to `src/lib/api/types.ts`
   (field names in camelCase, as serialised by `serde(rename_all = "camelCase")`).

## Git workflow

- Work on a `feature/<topic>` branch created from `main`; merge it through a pull request
  with a green CI. Commit messages follow Conventional Commits, in English (`feat:`,
  `fix:`, `refactor:`, `docs:`, `test:`, `ci:`, `chore:`).
- Add a line to the `Unreleased` section of `CHANGELOG.md` for any visible change.
- Commit the lockfiles (`Cargo.lock`, `pnpm-lock.yaml`) with a dependency change; the CI
  builds with `--locked` and `--frozen-lockfile`.
- Releases: see `docs/releasing.md` (version in `Cargo.toml`, `src-tauri/tauri.conf.json`
  and `package.json`, then a `release/X.Y.Z` branch). Never commit signing keys or secrets.

## Before finishing a change

- The commands of the CI pass.
- New texts exist in the five dictionaries; new error codes have their translation.
- Tests cover the new behaviour (parsers, rules and repositories always get a test case).
- `CHANGELOG.md` and the documentation in `docs/` describe the change when it is visible; the page
  of the project (`site/`) still says the truth.
- If `AGENTS.md` changed: `python scripts/sync_agent_docs.py`.
