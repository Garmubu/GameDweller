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
