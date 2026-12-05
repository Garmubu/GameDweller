# Changelog

All notable changes to GameDweller are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Project foundation: Rust workspace (edition 2024) with the business crates, Tauri 2
  application, SvelteKit single-page interface (Svelte 5, TypeScript, Tailwind CSS 4).
- Side navigation with the six tabs: Discover, Library, Downloads, Indexers, Activity and
  Settings.
- Local SQLite database with versioned migrations, rotating log files, French and English
  translations, dark and light themes.
- Settings: library folder, language, theme, update check.
- Continuous integration (formatting, Clippy, tests, type checking, lint) and release
  pipeline publishing signed installers and update metadata to GitHub Releases.
- Discover: instant game search (`Ctrl+K`) and Steam Store highlights (new releases, top
  sellers, specials, coming soon), game details with screenshots and DLC list.
- Library: add and remove games, grid and list views, sort by title, date added, release
  date or status, filters by status, genre and title, game page with artwork.
- Metadata cache in SQLite with client-side rate limiting; cached data is shown when a
  source is unavailable.
- Optional IGDB source (Settings → Services) to find games that are not on Steam; the
  credentials are stored in the Windows Credential Manager.
- Indexers: Torznab indexers (add, edit, test, enable, priority, trusted flag) and Prowlarr
  synchronisation; API keys are stored in the Windows Credential Manager and removed from
  stored download links.
- Manual search: parallel queries on every enabled indexer with a time limit per indexer,
  sortable results table (title, indexer, size, seeders, age, version, languages, risks),
  release name analysis (version, build, languages, type, group, included DLCs) and
  relevance score hiding unrelated results.
- Risk indicators before download: no seeders, size inconsistent with the other results,
  very recent upload on an untrusted indexer.
- qBittorrent connector (Web API v2, qBittorrent 4 and 5): connection test, category
  `gamedweller`, torrents added stopped (or stopped once their metadata is received).
- File list rules before the transfer starts: dangerous extensions and double extensions
  are excluded (priority 0), password-protected archive baits and releases without game
  content are flagged.
- Downloads tab with live progress, speed and remaining time; the game moves to
  "To analyse" when its download completes.
- Static analysis started automatically when a download completes, without running
  anything: Authenticode signatures (`WinVerifyTrust`, signer name), PE analysis (known
  packers, abnormal entropy of executable code), programs disguised as documents, tiny or
  truncated content, password-protected archives, and a Microsoft Defender scan
  (`MpCmdRun`) when Defender is the active antivirus. Verdicts never claim that a download
  is safe; the report is shown on the game page.
