<p align="center">
  <img src="src-tauri/icons/128x128@2x.png" width="112" alt="GameDweller logo" />
</p>

<h1 align="center">GameDweller</h1>

<p align="center">
  An open source PC game library for Windows that checks what you download before you run it.
</p>

<p align="center">
  <a href="https://garmubu.github.io/GameDweller/"><b>garmubu.github.io/GameDweller</b></a>
</p>

<p align="center">
  <a href="https://github.com/Garmubu/GameDweller/actions/workflows/ci.yml"><img src="https://github.com/Garmubu/GameDweller/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-blue" alt="License: GPL-3.0" /></a>
</p>

---

> [!IMPORTANT]
> **Legal notice.** GameDweller is a generic tool, in the same way as Sonarr or Prowlarr.
> It ships **without any indexer** and has **no DRM circumvention feature**. You add your own
> sources. **You alone are responsible for the content you download and for complying with
> the law that applies to you.** Only download games you have the right to download.

## What it does

GameDweller follows the familiar *arr workflow — **Discover → Library → Manual search →
Download → Test → Install** — with a strong focus on safety:

1. **Discover** games by name, or all the games of a publisher or a studio (Steam Store data, no
   account or API key needed), and add them to your library.
2. **Search manually** across the sites you pick from the indexer catalog (the definitions
   published by the Prowlarr project, downloaded and cached by GameDweller), your own
   definitions, or Torznab feeds (Jackett, Prowlarr…).
3. **Send** the chosen release to your torrent client (qBittorrent, Transmission, Deluge or µTorrent), or
   let GameDweller download it with its integrated client (beta).
4. **Check** the content before and after the download: dangerous file types are excluded
   before the transfer starts; executables are checked for an Authenticode signature,
   packers and anomalies, and scanned by Microsoft Defender when it is the active antivirus.
5. **Test** the installer in an isolated **Sandboxie Classic** box (works on Windows Home)
   and get a **behaviour report**: processes, persistence, Defender tampering, network
   attempts, resource usage…
6. **Install** the game if you decide to, then **play** it from your library with play-time
   tracking.

Once a game is installed, GameDweller **looks for its updates and DLC** on your indexers and tells
you when a newer version exists. It installs the release you choose over the game, after the same
checks and the same isolated test, and keeps the previous version for 14 days so that you can go
back.

When a game needs a component that Windows does not include (Visual C++, old DirectX libraries),
GameDweller says so before the test and the installation, and installs it from the site of Microsoft
when you ask for it.

Optionally, **cross-seed** shares a downloaded release on your other trackers too, without
downloading it again (off by default; check the rules of your trackers first).

Everything GameDweller does is recorded in the **Activity** tab, with direct access to the
analysis and test reports.

Verdicts are deliberately honest: GameDweller never claims that something is "safe". The
best possible outcome is *"nothing suspicious detected during the test"*, and every report
reminds you of the limits of a sandbox test.

## Highlights

- **No server, no mandatory third-party service.** Everything runs on your machine. Only
  public metadata sources are queried, and all results are cached locally.
- **Works on Windows Home.** No feature requires Windows Pro, Enterprise or Education
  (Windows Sandbox and Hyper-V are not used).
- **Safe by design.** Written in Rust; no downloaded file is ever executed on your real
  machine without an explicit action from you; secrets are stored in the Windows
  Credential Manager, never in plain text.
- **Optional enrichment.** An IGDB key (free Twitch developer account) adds games that are
  not on Steam. Without it, everything still works.

## Installation

Download `GameDweller_x.y.z_x64-setup.exe` from the
[latest release](https://github.com/Garmubu/GameDweller/releases/latest) and run it. The
same setup serves every language (English, French, Spanish, Italian, German), following the
language of Windows, and the application updates itself from GitHub releases.

> [!IMPORTANT]
> GameDweller 0.1.0 was also published as an `.msi` package. An installation made with it
> does not update to 0.2.0: uninstall it (your library and settings are kept), then install
> GameDweller with the setup.

> [!NOTE]
> The installer is not code-signed yet. Windows SmartScreen will show an
> *"unknown publisher"* warning on first launch: click **More info → Run anyway**.
> Code signing for open source projects (e.g. SignPath) is on the roadmap.

### Requirements

- Windows 10 or 11, 64-bit (Home, Pro…)
- Either the integrated client (beta, nothing to install, downloads stop when GameDweller is
  closed), or a torrent client with its web interface enabled: [qBittorrent](https://www.qbittorrent.org/)
  4.x or 5.x, [Transmission](https://transmissionbt.com/) 2.40 or later,
  [Deluge](https://deluge-torrent.org/) (WebUi plugin) or µTorrent (Web UI)
- At least one indexer, picked in the **Indexers** tab: no Jackett or Prowlarr needed
- For the **Test** feature: Sandboxie Classic, installed for you by GameDweller on first use
  (one UAC prompt — the official installer is bundled with GameDweller)

## Credits

The indexer engine is a port of Prowlarr's Cardigann engine (through cinearr); the site
definitions come from the Prowlarr Indexers project at runtime. See [CREDITS.md](CREDITS.md).

## Sandbox testing and its limits

GameDweller drives Sandboxie Classic (GPL-3.0) entirely by itself: you never see the
Sandboxie interface. Internet access is blocked inside the box, administrator rights are
simulated but never granted, and every change made by the installer is redirected into the
box and analysed afterwards. A test is still **not** a guarantee:

- Sandboxie is not a virtual machine: it relies on a kernel driver on your real machine.
- Some games do not bear the blocking of Internet: a compatible mode, proposed when it is the likely
  cause, blocks it with the network filter of Sandboxie instead. Games protected by an anti-cheat
  program usually do not start in a sandbox.
- Sandboxie can be detected, and advanced malware may stay inactive during the test, delay
  its actions or only trigger after several launches.

## Building from source

Prerequisites: [Rust](https://rustup.rs/) (the toolchain is pinned in
`rust-toolchain.toml`), Node.js 22, [pnpm](https://pnpm.io/) 10, and the
[Tauri prerequisites for Windows](https://v2.tauri.app/start/prerequisites/)
(Microsoft C++ Build Tools, WebView2).

```powershell
pnpm install
pnpm tauri dev      # run the application in development mode
pnpm tauri build    # build the installers
```

Quality checks run by the CI:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm check; pnpm lint; pnpm test
python scripts/sync_agent_docs.py --check
```

To use the **Test** feature from a development build, build the probe as well
(`cargo build -p gd-probe`): the application looks for `gd-probe.exe` next to itself.

See [docs/architecture.md](docs/architecture.md) for the code organisation,
[docs/security-rules.md](docs/security-rules.md) for the security checks and rules,
[docs/sandboxie.md](docs/sandboxie.md) for the Sandboxie integration and
[docs/contributing.md](docs/contributing.md) for the Git workflow.

Contributing with an AI coding assistant? [AGENTS.md](AGENTS.md) gives it the project, the
commands and the rules; Claude Code, Gemini CLI and GitHub Copilot read the same text from
`CLAUDE.md`, `GEMINI.md` and `.github/copilot-instructions.md`.

## Roadmap

Not done yet: Discord Rich Presence, a default firewall rule for games, emulation support,
Windows code signing.

## License

GameDweller is free software released under the [GNU General Public License v3.0](LICENSE).
The bundled Sandboxie Classic installer is distributed under its own GPL-3.0 licence by the
[Sandboxie project](https://github.com/sandboxie-plus/Sandboxie). Game data and artwork come
from the Steam Store and IGDB and belong to their respective owners.
