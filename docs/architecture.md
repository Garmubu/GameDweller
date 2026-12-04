# Architecture

GameDweller is a Windows-only desktop application made of a Rust core, a thin Tauri 2 shell
and a SvelteKit single-page interface.

```
┌─────────────────────────────── WebView2 ───────────────────────────────┐
│ SvelteKit SPA (Svelte 5, TypeScript, Tailwind 4)                       │
│   src/routes/*   pages        src/lib/api/*   typed command wrappers   │
└───────────────────────────────▲────────────────────────────────────────┘
                                │ invoke() / events
┌───────────────────────────────┴────────────────────────────────────────┐
│ src-tauri  — commands, application state, background workers, events  │
└──┬──────────┬───────────┬──────────┬───────────┬──────────┬────────────┘
   │          │           │          │           │          │
 gd-core  gd-metadata gd-indexers gd-clients gd-security gd-install ...
   │
 SQLite (sqlx, migrations/)      Windows Credential Manager (keyring)
```

## Crates

| Crate | Responsibility |
|---|---|
| `gd-core` | Domain models, SQLite database and repositories, activity journal, settings, secrets |
| `gd-metadata` | Steam Store and IGDB clients, metadata cache, client-side rate limiting |
| `gd-indexers` | Torznab client, Prowlarr synchronisation, release name analysis, relevance score |
| `gd-clients` | Torrent client trait and the qBittorrent connector (Web API v2, qBittorrent 4 and 5) |
| `gd-security` | Pre-download checks (release metadata and file list), post-download static analysis |
| `gd-sandbox` | Sandboxie Classic detection, installation and box management (`Start.exe`, `SbieIni.exe`) |
| `gd-monitor` | ETW collection, analysis of the box (files and registry hive), rule engine, test report |
| `gd-install` | Release type detection, extraction, silent installation, main executable detection |
| `gd-probe` | Binary bundled with the application: `install` (inside the box) and `monitor` (elevated ETW collector) |

Business logic lives in the crates and is tested without Tauri. `src-tauri` only exposes
commands, owns the application state and relays events to the interface.

## Conventions

- **Errors**: `thiserror` in libraries, `anyhow` in binaries. Commands return a
  `{ code, message }` object; the interface translates the code when it knows it.
- **No `unwrap()` / `expect()`** outside tests: enforced by Clippy (`unwrap_used`,
  `expect_used` are denied at workspace level, allowed in tests by `clippy.toml`).
- **Secrets** are only stored in the Windows Credential Manager. The database stores the
  name of the credential entry (`api_key_ref`, `credentials_ref`), never the value. Indexer
  links are stored without their API key.
- **Timestamps** are Unix epoch milliseconds (UTC). JSON columns are stored as text.
- **Database queries** are written with the sqlx query API and verified by repository tests
  that run against the real migrated schema (in-memory SQLite) in `cargo test`. This keeps
  builds hermetic: no database is needed to compile the project.
- **Network**: every outgoing request has a timeout and a fallback behaviour (cached data,
  partial results, explicit error).
- **Interface**: long operations are asynchronous and show progress or a loading state.
  Every user-facing text goes through the `fr`/`en` translation files.

## Data locations

| Data | Location |
|---|---|
| Database | `%APPDATA%\io.github.garmubu.gamedweller\gamedweller.db` |
| Logs (daily rotation, 14 files) | `%LOCALAPPDATA%\io.github.garmubu.gamedweller\logs\` |
| Secrets | Windows Credential Manager, service `GameDweller` |
| Sandbox boxes | `%LOCALAPPDATA%\io.github.garmubu.gamedweller\sandbox\` |
| Games | Library folder chosen in Settings (default `%USERPROFILE%\Games\GameDweller`) |
