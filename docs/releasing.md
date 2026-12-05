# Releasing

1. On a `feature/` branch, set the new version in the three manifests and move the
   `Unreleased` entries of `CHANGELOG.md` under a `## [X.Y.Z] - YYYY-MM-DD` heading:
   - `Cargo.toml` → `[workspace.package] version`
   - `src-tauri/tauri.conf.json` → `version`
   - `package.json` → `version`
2. Merge that branch into `main` through a pull request. When the packaging changed
   (Tauri configuration, icons, scripts, release workflow), the `Bundle check` workflow
   builds the installers on the `feature/` branch without the update signature; it can
   also be started by hand.
3. Create `release/X.Y.Z` from `main` and push it.

The `Release` workflow then:

1. extracts the version from the branch name and validates it (Semantic Versioning);
2. fails if it differs from the three manifests, if `CHANGELOG.md` has no section for it,
   if the tag already exists or if the signing key is missing;
3. runs the full CI;
4. builds `gd-probe`, downloads the pinned Sandboxie Classic installer (SHA-256 verified,
   see `scripts/sandboxie.json`) and bundles both as application resources;
5. builds the application with `tauri-apps/tauri-action`, creates the `vX.Y.Z` tag and a
   GitHub Release with `GameDweller_X.Y.Z_x64-setup.exe` (NSIS),
   `GameDweller_X.Y.Z_x64_en-US.msi`, `latest.json` and the update signatures;
6. uses the `CHANGELOG.md` section as release notes.

> The MSI format only accepts numeric versions: pre-release versions such as `1.0.0-beta.1`
> are not supported by the release pipeline.

## Secrets

| Secret | Purpose |
|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | Private key (minisign) signing the update packages |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Password of that key |

The matching public key is in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`). Losing
the private key means existing installations can no longer update automatically: keep a
copy in a password manager. These keys are unrelated to Windows code signing.

## Updating the bundled Sandboxie Classic

Edit `scripts/sandboxie.json` (version, download URL, file name, SHA-256) after checking the
release on <https://github.com/sandboxie-plus/Sandboxie/releases>, then validate the box
settings against the new version with the `Sandboxie validation` and `Isolated test end
to end` workflows (see [sandboxie.md](sandboxie.md)).
