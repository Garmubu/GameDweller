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
   GitHub Release with `GameDweller_X.Y.Z_x64-setup.exe` (the single NSIS installer, in
   English, French, Spanish, Italian and German, following the language of Windows),
   `latest.json` and the update signature;
6. keeps only the `windows-x86_64-nsis` entry in `latest.json` (`scripts/updater_json.py`):
   installations made with the MSI package of 0.1.0 do not fall back on the setup, they are
   told in the release notes to reinstall with it;
7. uses the `CHANGELOG.md` section as release notes;
8. starts the `Site` workflow, so that the page of the project links to the new setup.

> Since 0.2.0 no MSI package is published: one setup serves every language.

## Secrets

| Secret | Purpose |
|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | Private key (minisign) signing the update packages |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Password of that key |

The matching public key is in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`). Losing
the private key means existing installations can no longer update automatically: keep a
copy in a password manager. These keys are unrelated to Windows code signing.

## Page of the project

<https://garmubu.github.io/GameDweller/> presents GameDweller in the five languages. The `Site`
workflow (`.github/workflows/site.yml`) builds it with `scripts/build_site.py` and publishes it on
GitHub Pages:

- after each release, for the version, the size and the link of the setup;
- when `site/` changes on `main`;
- when it is started by hand (Actions › Site › Run workflow).

GitHub Pages must be turned on once, in Settings › Pages › Source: **GitHub Actions**. Until then
the workflow ends without publishing, with a notice.

The content is in `site/`: `template.html`, `style.css`, the texts (`i18n/<language>.json`, the same
keys in every language) and `assets/`. The CI builds the page and fails when a text or a file is
missing. The screenshots (`<page>-<language>.webp`) only show invented games, with covers drawn for
them: never publish the covers of real games there. `preview.jpg` is the image of the links shared on
social networks. The font is Archivo, under the SIL Open Font License (`archivo-LICENSE.txt`).

## Updating the bundled Sandboxie Classic

Edit `scripts/sandboxie.json` (version, download URL, file name, SHA-256) after checking the
release on <https://github.com/sandboxie-plus/Sandboxie/releases>, then validate the box
settings against the new version with the `Sandboxie validation` and `Isolated test end
to end` workflows (see [sandboxie.md](sandboxie.md)).
