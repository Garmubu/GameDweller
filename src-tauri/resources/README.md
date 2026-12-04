# Bundled resources

This folder is filled by the release pipeline before `tauri build`:

- `gd-probe.exe` — the sandbox probe, built from `crates/gd-probe`;
- the official Sandboxie Classic installer (GPL-3.0), downloaded from the Sandboxie
  GitHub releases and verified against the pinned SHA-256 checksum in
  `scripts/sandboxie.json`.

Only this README is tracked by Git.
