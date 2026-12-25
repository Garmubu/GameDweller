# Changelog

All notable changes to GameDweller are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.5.2] - 2026-12-25

### Added

- Games with sexual content are hidden by default in Discover: searches, publishers, new releases and
  games to come. "Show games with sexual content" in Settings › Games lists them again. The choice is
  based on what the Steam Store and IGDB say of the main content of a game: The Witcher 3 or Baldur's
  Gate 3, which only have a few scenes, stay visible. Your library does not change.
- Page of the project: <https://garmubu.github.io/GameDweller/>, in the five languages of the
  application, updated after each release.

### Fixed

- In Spanish, Italian and German, the behaviours listed in the report of a test were in French. They
  are now in English, until they are translated.

## [0.5.1] - 2026-12-25

### Added

- Search by publisher or studio in Discover: the "Publisher" button beside the search bar lists all
  the games of Activision, FromSoftware, EA… The name does not have to be the exact one, and the
  studios of the same name come together.
- Compatible mode of the isolated test, for the games that do not bear the blocking of Internet, such
  as those made with RPG Maker MV, which never opened. The report proposes to test again with the
  network filter of Sandboxie: Internet stays blocked, but the game sees a network that does not
  answer. The filter is turned on for the test only, and the game is not started, or is closed at
  once, if it does not work.
- Missing components of Windows: the page of a game says when Visual C++ or the old DirectX libraries
  that it needs are missing or too old, before the test and the installation, and installs them from
  the site of Microsoft at your request. The installer must be signed by Microsoft.
- The report of a test says why a game never opened: missing component or file, anti-cheat program
  that does not work in a sandbox, or the message shown by the game. Such a test is incomplete.
- Warning on the page of a game that uses EasyAntiCheat or BattlEye, before its test.
- Old games delivered with DOSBox or ScummVM: the emulator is started with the configuration of the
  game, and a DOS program is never proposed, since Windows cannot run it.
- More game engines recognised, with their logs in the report of a test: RPG Maker, NW.js, Electron,
  Ren'Py, Java, Godot games in a single file. The report names the engine.

### Fixed

- The test of a game that never opened because of the blocking of Internet said "nothing detected": it
  is now incomplete.
- The games based on Chromium (RPG Maker MV, NW.js, Electron…) could be "Suspicious": a game that opens
  the programs it starts was sometimes taken for an injection into a program of the PC.
- A game that only showed an error message during its test was seen as running normally.
- The crash reporter of Unreal games is now a sign of a crash, like the one of Windows.
- The `SETUP.EXE` of a DOS game, which sets its sound, was taken for the installer of the game.

### Changed

- The first-launch assistant, the indexers and the choice of the torrent client now look and work as
  in Cinearr, with the same layout and the same words:
  - the assistant shows the list of your indexers and one button to add as many as you want, instead
    of a selection of recommended sites that looked like a single choice; the Indexers page is the
    same list;
  - the window that adds an indexer is a single list, with Generic Torznab first; the filter on the
    game sites stays;
  - the torrent client is chosen with the same buttons, and the assistant only asks for what the
    connection needs: the category, the folder and the limits are in Settings › Torrent client. The
    test of the connection is no longer mandatory to go on;
  - the integrated client proposes a folder in your downloads, and its sharing time is now in
    minutes.
- Bundled Sandboxie Classic 5.74.2 instead of 5.74.1: programs based on Chromium are better
  recognised, and a program started right after another one in the box is no longer stopped by
  mistake. When an older Sandboxie Classic is installed, Settings › Security proposes to update it.

## [0.5.0] - 2026-12-24

### Added

- Installed version of a game, on its page: read in the name of the installed release, or in the
  registry for a GOG installation found in the games folder. It can be corrected with "Edit".
- Search of the updates of the installed games: each game whose version is known is searched once a
  week on the enabled indexers, at a slow pace. An "Update" badge and a filter in the library, a
  notification for each new version, and the releases to choose from on the page of the game, those
  that only hold the update first. A version can be ignored, a game no longer watched, and the search
  started by hand for one or all games. Nothing is downloaded without your action. It can be turned
  off in Settings › Games.
- Updates and DLC of an installed game: a release that only holds an update or a DLC is applied over
  the game, even when it has no program, and a complete newer version takes the place of the old one
  with the saved games kept in its folder. The program chosen, its arguments and the play time are
  kept. An update made for another version, or not newer, asks for a confirmation.
- DLC of a game on its page: installed, included in the release or not installed, with a search for
  each one. A release named after a DLC is recognised even without the word "DLC", and its size tells
  whether the game is there too; in doubt, the installation asks. A DLC installed another way can be
  marked as installed. Soundtracks and artbooks are left out.
- Isolated test of an update or a DLC over the installed game, as seen from the sandbox: the real
  folder is never touched, and this is checked after each test. The report tells the files added and
  modified and the programs replaced. The game can be played during the test.
- The previous version is kept for 14 days beside the game: "Go back to this version" on the page of
  the game, space used and deletion in Settings › Games. After a failure, a cancellation or a crash,
  the game is put back as it was.
- After the installation of a complete game, its downloaded updates and DLC can be applied again.

### Changed

- Installing a complete game over an installed one no longer mixes the files of the two versions.

### Fixed

- A game already installed stays "Installed" while an update or another release of it is
  downloaded, analysed or tested, and when one of these steps fails.
- Release names: `Update.v1.2.to.v1.3` is version 1.3 for a game in version 1.2 (it was read as
  1.2), `Update.3` is an update number, and an update that includes DLC is an update, no longer a
  complete game.

## [0.4.0] - 2026-12-24

### Added

- Seeds and peers of every download, on the Downloads page and on the page of a game: the number
  connected, then the number announced by the trackers, such as `3 (120)`. With the integrated
  client and with qBittorrent, Transmission, Deluge and µTorrent, which also give the upload speed
  and the ratio.
- Details of a download: general information, list of the files (with those left out), and trackers
  with their state and the peers they announce. The passkey of a tracker is never shown.

### Changed

- The Downloads page is one table, as in a torrent client: size, progress, status, seeds, peers,
  speeds, time left and ratio have their own column, with filters by state, a sort by column that is
  remembered, the total speeds, the listening port and the space that can be freed. A dash means that
  the torrent client does not tell the value, or that the torrent does not run.
- On this page, the cross removes a download, and the bin deletes the shared files of an installed game.

## [0.3.1] - 2026-12-23

### Changed

- Internal clean-up of the whole application, with no change of behaviour apart from the two
  fixes below: code written several times is now shared (dates and text helpers, HTML
  references, magnet links, Windows handles and console programs, the following of
  application events, dialogs, result lines and screenshot galleries) and unused code is
  removed.

### Fixed

- A zoomed screenshot: Escape closes the picture only, no longer the game window behind it.
- Catalog sites: the info hash read from a magnet link is now written like the other ones
  (40 lower case hexadecimal characters), also when the link uses the base32 form, so that
  the same release is recognised.

## [0.3.0] - 2026-12-21

### Added

- **Integrated torrent client (beta)**: GameDweller can download by itself, with nothing to
  install. One download at a time with a queue, sharing limited by ratio or time, SOCKS5
  proxy, pause, "Download now", and deletion of the shared files of an installed game. The
  files excluded by the security checks are never written to disk. Downloads stop when
  GameDweller is closed.
- A torrent client can be changed while downloads are in progress: they stay with the client
  they were given to.
- Search: a title with accents is also searched without them, and damaged release names
  (`Pok&eacute;mon`, `PokÃ©mon`, escaped quotes) are repaired.
- The UTF-8 names of a `.torrent` file are used when it provides them, and a download folder
  that cannot be read is refused.
- **Cross-seed** (off by default): after a game is installed, GameDweller looks for the same
  release on the indexers you tick and shares it there too, from the files already downloaded.
  Nothing is downloaded again, the original files are never modified, and a torrent is kept
  only when your client confirms that the files are complete. Available with qBittorrent,
  Transmission, Deluge and the integrated client.

## [0.2.6] - 2026-12-17

### Added

- Isolated test: when a frozen game waited for a Windows service refused by the sandbox,
  the diagnostic names the service (Bluetooth, audio, printing…), read from the resource
  access monitor of Sandboxie. A freeze followed by a normal execution is reported as a
  temporary stall ("Temporary freeze of 33 s at startup"); it no longer makes the test
  incomplete when the game then runs for at least 30 seconds.

### Changed

- Test boxes open the Bluetooth service of Windows (template `OpenBluetooth`) and the
  network quality driver (template `qWave`): Unity games no longer freeze for about
  30 seconds at startup in the isolated test. The other default templates of
  Sandboxie-Plus were reviewed and left out (see `docs/security-rules.md`).
- A freeze at startup extends the execution phase until the game responds again, by
  2 minutes at most, so that the game is observed for the planned duration.
- The diagnostic names the first significant call of a frozen thread instead of the
  system call at the top of its stack, and recognises the waits caused by a restriction of
  the sandbox ("call to a Windows service, intercepted by Sandboxie"), which are not a
  suspicious behaviour.

## [0.2.5] - 2026-12-16

### Added

- "Diagnostic" section in the isolated test report when the game crashes, freezes, shows
  no window or closes early: a sentence explaining what happened, a short timeline since
  the start of the game (exit codes, freezes, blocked Internet accesses, Windows error
  reports), the modules where the threads of a frozen or crashed game were (from a capture
  summarised without keeping the memory of the process), and the end of the logs of the
  game (Unity, Unreal, Godot, GameMaker and other log files) with "Copy". The Internet
  blocking is named as the probable cause only when the capture or the log also shows a
  network wait or error.

### Changed

- A game that crashes or freezes during the isolated test makes the test "Incomplete
  test", with the diagnostic as reason; the label of this verdict no longer says that the
  game was not run.

## [0.2.4] - 2026-12-09

### Added

- "Uninstall" on the page of an installed game: the uninstaller of the game runs first
  (Inno Setup, NSIS, MSI), then its folder is deleted; the download, the reports and the
  game stay in the library, so it can be installed again without downloading it. The
  confirmation shows the folder and its size; a folder outside the games folder needs its
  full path to be confirmed, and protected folders are never deleted. Files in use are
  listed with "Open the folder" and "Try again".
- "Forget the installation" moves to the "…" menu of the installation panel.

### Changed

- Page of a game: "About" and the screenshots come right under the header, before the
  installation, the downloads, the security reports and the search; the description is cut
  to 6 lines with "Show more". The full-size screenshot closes with Escape too.
- Removing a game from the library deletes it from the computer: the installed game (with
  its uninstaller), the downloaded files and the torrents in the client, the work files,
  the archive passwords and the history of the game; one Activity event keeps its title
  and the space freed. The confirmation lists what will be deleted with the sizes; saves
  outside the folder of the game are kept. Refused while the game runs or is installed,
  tested or downloaded. When the client cannot be reached, GameDweller deletes the files
  itself and says that the torrent remains in the client; when something cannot be
  deleted, the game stays in the library as "Removal incomplete", with what is left and
  "Try again".
- The CI runs once per pull request, instead of also on each push of its branch.

### Fixed

- The install, executable and password windows have an inner margin (their content touched
  the edges).
- Path mappings give paths with the separator of the system, so that the checks and tests
  also pass on Linux (no change on Windows).

## [0.2.3] - 2026-12-08

### Added

- Isolated test: "Finish the test now" button during the installation and the execution
  of the game. The game is stopped, a short idle observation follows (30 seconds at
  most) and the report is written as usual, marked "Shortened test" with the real
  duration of the execution. During the installation, a confirmation explains that the
  game will not be run.
- Isolated test: the execution phase ends by itself when no program of the game has run
  in the box for 5 seconds; the report shows why the execution ended (planned duration,
  game closed, stop requested).
- Isolated test: a game started by its installer is observed instead of being started a
  second time ("Game opened by the installer").
- Isolated test report: "Network" section listing the network attempts by program (game,
  system tool, temporary folder, other program) with their destinations.
- Isolated test report: the registry changes are listed (detections first, then by
  category: automatic start, services, security policies, uninstall information, file
  associations, game settings, other) and the changes made in every test by Windows and
  Sandboxie are counted apart and folded ("4 (34 in total)"). The list of these usual
  changes is `crates/gd-monitor/registry-baseline.toml`, measured by the `sandbox-test`
  workflow in "baseline" mode.
- Isolated test: new verdict "Incomplete test" when the game was not run (installation
  failed or interrupted, no executable found, the game could not start). The reason is
  shown on the report and in the Activity; the game is not marked as tested. When no
  executable is found, the report lists the files obtained and "Choose the executable"
  runs the test again with the chosen program.
  The table of the security reports is rebuilt by migration `0006` to accept it.
- Password-protected releases: "Protected (probable)" / "Protected (confirmed)" label on
  search results, downloads and in the Activity, from the release name, a password note
  in the torrent or an encrypted archive found by the static analysis. Protected releases
  seen before are labelled again in the next searches; "Hide protected releases" in the
  search window (saved) and protected releases listed after the others of equal
  relevance.
- Password of a protected archive: the test and the installation ask for it (with the
  note of the download, when there is one); the archives are extracted with it and the
  extracted files analysed before anything is run. "Wrong password" can be retried
  without limit. The password is kept in the Windows Credential Manager until the
  download is deleted, and given to the isolated test through a file deleted at once.

### Changed

- Library and Discover: games are shown as landscape cards by default, with the Steam
  header image (an IGDB artwork or screenshot otherwise, or the cover on a blurred copy of
  itself). A "Landscape / Portrait" selector in both pages and in Settings › General
  switches back to the portrait covers; installations updated from 0.2.x switch to
  landscape. Games of the library added before get their header image at startup.
- Installation: an archive in the folder of a game (a store cache such as `webcache.zip`,
  mod data, a bonus) is no longer taken for the release, archives and installers are not
  searched in the folders of redistributables and bonus content, and a ZIP archive is
  recognised by its name only. When an archive gives nothing to install, the next way is
  tried. Wrapping folders holding only links or notes of a download site are skipped and
  their files are not copied (the links left out are listed in the Activity). Portable
  games are searched 6 levels deep.
- Executable choice: programs in several subfolders without one at the root (the game and
  a crack, the game and a bonus) are offered to the user instead of chosen automatically.
- Isolated test: network attempts are judged by the program that made them. A game
  reaching the Internet (Steam, its publisher) is reported for information only; a system
  tool (PowerShell, cmd, rundll32…) or a program of a temporary folder reaching the
  network is a high-severity behaviour; a destination of the local indicator list (paste
  sites, link shorteners, dynamic DNS, tunnels, Discord, Telegram, public IP services) is
  high; a network attempt followed by the execution of a new program written in the box
  is critical. Rules `game_network`, `game_direct_ip`, `network_burst`,
  `network_indicator`, `network_system_tool`, `network_temp_program` and
  `network_then_execute` added; `dns_query`, `network_connection` and `internet_blocked`
  now only apply to programs outside the game.
- Security: a password-protected archive is no longer judged "Suspicious" (rule
  `encrypted_archive` now informational, `password_archive` removed); an archive that
  cannot be read stays "Suspicious" (`unreadable_archive`). Downloads flagged by the
  former `password_archive` finding are labelled "Protected (probable)".

### Fixed

- Isolated test: when the game closed before the end of the execution phase, the probe
  kept waiting for the whole planned duration.
- Isolated test: a test during which the game did not run concluded "Nothing suspicious
  detected", after a useless idle observation.
- Installation of Hollow Knight v1.5.78 (GOG, RAR archive): the `webcache.zip` cache of
  the game was extracted instead of the game, and the installation failed with "No
  installer, archive, disc image or game files were found".
- Isolated test of a disc image: a clear error ("A disc image cannot be tested in the
  sandbox") instead of a mounting failure.

## [0.2.2] - 2026-12-07

Version 0.2.1 was not published: its fixes are part of this version.

### Added

- Instructions for AI coding assistants: `AGENTS.md`, with generated copies `CLAUDE.md`,
  `GEMINI.md` and `.github/copilot-instructions.md` (`scripts/sync_agent_docs.py`, checked
  by the CI).

### Fixed

- qBittorrent 5.2: the connection test and every request failed with "HTTP 204".
  qBittorrent 5.2 answers 204 (no content) where older versions answered 200 "Ok.";
  every 2xx answer is now a success, for the torrent clients and the catalog sites.
- Indexer catalog at first launch: "Games only" hid every site whose categories were not
  read yet, so only "Generic Torznab" and the suggestions were shown. Sites not checked
  yet now stay in the list and the list refreshes while the categories are read; a
  definition that cannot be read is not asked again for 30 minutes.
- Manual search: releases of other products containing the title of the game (a DLC of
  another game, the other games of a series, a sequel, a game of the same name from
  another year) are no longer shown as relevant. The release must start with the name
  of the game, followed only by edition or technical words; the others are hidden
  behind "Show the less relevant results".

### Changed

- Assistant, indexer step: the recommended public game sites are shown in the step with
  an Add button, "Browse all sites" opens the full catalog, "Your sites" lists what was
  added. The catalog is read as soon as the assistant opens.
- Indexer catalog: recommended sites at the top, then all the sites; Generic Torznab and
  custom definitions grouped under "Other ways to add a site"; sites already configured
  marked "Added".
- Refactoring: dead code and unused dependencies removed; helpers written several times
  now shared (new `gd-common` crate for time, locks, Windows strings and elevated starts;
  shared indexer form parts, dialogs and error notifications in the interface).
- The metadata cache drops, at startup, entries expired for more than 30 days.

## [0.2.0] - 2026-12-06

### Added

- Indexer catalog: the site definitions of the Prowlarr project, downloaded and cached
  (6 hours for the list, 24 hours per definition, saved copy used offline), searchable by
  name with filters "Games only", type and language. Catalog sites run on a port of
  Prowlarr's Cardigann engine (login, search, download), without Jackett or Prowlarr.
- Custom definitions: `.yml` files dropped in the `definitions/custom` folder are added to
  the catalog and replace an official definition with the same id.
- Private indexers: a catalog site is private when its definition says so; a Torznab feed
  can be marked as a private tracker. Being private does not make an indexer trusted.
- Indexers failing three times in a row are paused (5 minutes, up to 24 hours) and shown as
  such; a successful test or "Resume" ends the pause.
- Translated error messages with their detail (address not found, site error, protection
  page…).
- `CREDITS.md`.
- Discover shows only games: hardware (Steam Deck, Valve Index…), software, soundtracks,
  videos, demos and DLCs are left out of the highlights and of the search. The details of
  such a product say that it is not a game.
- Torrent clients: Transmission, Deluge and µTorrent next to qBittorrent, with the help of
  each client, its default address, a download folder and a category or label. Clients that
  cannot stop a magnet after its metadata are stopped by GameDweller as soon as the file list
  is known.
- Settings › Games: the games folder (checked like cinearr: no system folder, disk root,
  user folder, GameDweller folders or download folder), the free space to keep, the removal
  of the torrent after the installation and the path mappings of a remote torrent client.
- Analysis of the games folder at each launch and on demand ("Look for the games already
  there"): games copied by hand are recognised from their folder name and added as "found by
  the analysis" (never tested), missing folders are flagged, unrecognised folders can be
  associated with a game. Changing the games folder moves the stored paths, not the files.
- First-launch assistant, on the model of cinearr: language, torrent client (tested), games
  folder (checked), indexers (public game sites suggested) and, optionally, Sandboxie. It
  resumes where it was closed and can be run again from Settings › General; installations
  of 0.1.0 that already have a client or an indexer skip it.
- Games announced as coming soon can be added to the library: the torrent search becomes
  available on release, checked every day, with a notification when the game is out.

### Changed

- Five languages, like cinearr: English, French, Spanish, Italian and German, for the
  interface, the game data of the Steam Store and the installer. The language follows Windows
  on the first launch (English otherwise) and changes at once in Settings › General.
- A single installer for every language: the NSIS setup.

### Removed

- Prowlarr synchronisation: the indexers imported by 0.1.0 remain and work as Torznab
  feeds; a Prowlarr indexer can still be added through its Torznab address.
- The "Specials" section of Discover and the discount badges: games are not bought through
  GameDweller.
- The `.msi` package. An installation made with the `.msi` of 0.1.0 does not update: uninstall
  it (the library and the settings are kept) and install GameDweller with the setup.

## [0.1.0] - 2026-12-05

First public version, for Windows 10 and 11 (x64), every edition including Home. The
installers are not code-signed yet: on first launch, SmartScreen shows an "unknown
publisher" warning (*More info* → *Run anyway*).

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
- Installation of a completed download into `<library folder>\<game title>`: Inno Setup,
  NSIS and MSI installers run silently (interactive window as a fallback, or on request),
  ZIP, 7z and RAR archives (including split volumes) are extracted by GameDweller itself
  with path traversal protection, ISO images are mounted with the Windows API, and
  ready-to-play games are copied. Administrator rights are only requested when the
  installer requires them. Installation progress and cancellation on the game page.
- Main executable detection (helpers such as uninstallers, redistributables and crash
  reporters are excluded; candidates ranked by title similarity, location, size and
  icon), with a chooser when the result is ambiguous and editable arguments.
- Play button: the game runs in its folder, its process tree is followed with a Job object
  and the play time is accumulated.
- Settings → Security: durations of the isolated test phases and the option to allow
  installing without test (disabled by default, with a warning).
- Sandboxie integration (`gd-sandbox`): detection of Sandboxie Classic or Plus (folder,
  edition, version, service state), installation of the bundled Sandboxie Classic
  installer (checksum verified, silent, UAC prompt) from Settings → Security, disposable
  test boxes configured with `SbieIni.exe` (Internet access blocked, simulated but
  dropped administrator rights, read-only download, box content under a GameDweller
  folder) and driven with `Start.exe`, cleanup of boxes left by an interrupted session.
- Sandboxie validation workflow checking the box settings on a real Windows runner
  (see `docs/sandboxie.md`).
- Isolated test ("Test" button): the download is installed in a disposable Sandboxie box
  by the probe (`gd-probe install`, same `gd-install` procedure as the real
  installation), the main executable runs for the execution phase, then the box is
  observed at rest. An elevated collector (`gd-probe monitor`) records with ETW the
  processes of the box and their command lines, DNS queries and accesses to processes
  outside of the box, samples processor and memory usage, and gathers the Sandboxie
  messages. Tests are queued and run one at a time, with progress and cancellation.
- Behaviour analysis (`gd-monitor`): files written in the box mapped back to the real
  paths, box registry hive loaded offline and compared with the machine registry, 46
  rules in `rules.toml` (Defender tampering, persistence, system changes, suspicious
  programs and command lines, system folder writes, network attempts, injection, hidden
  processor usage) with French and English descriptions, documented in
  `docs/security-rules.md`.
- Test report on the game page: verdict (malicious / suspicious / nothing detected, never
  "safe"), detections with evidence, installation outcome in the box, durations,
  resources, network attempts, blocked actions, launched processes, limits; then
  *Install*, *Delete the download* or *Look for another release*.
- Activity tab: chronological log of searches, downloads, analyses, tests, installations,
  game sessions, configuration changes and errors, with filters by event type and by
  game, infinite scrolling over a virtualised list, live refresh and direct access to the
  analysis and test reports. Events older than 180 days are removed.
- Translated, explicit error messages for every error returned by the application.
- Packaging check workflow building the installers before a release.

[Unreleased]: https://github.com/Garmubu/GameDweller/compare/v0.5.2...HEAD
[0.5.2]: https://github.com/Garmubu/GameDweller/compare/v0.5.1...v0.5.2
[0.5.1]: https://github.com/Garmubu/GameDweller/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/Garmubu/GameDweller/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/Garmubu/GameDweller/compare/v0.3.1...v0.4.0
[0.3.1]: https://github.com/Garmubu/GameDweller/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/Garmubu/GameDweller/compare/v0.2.6...v0.3.0
[0.2.6]: https://github.com/Garmubu/GameDweller/compare/v0.2.5...v0.2.6
[0.2.5]: https://github.com/Garmubu/GameDweller/compare/v0.2.4...v0.2.5
[0.2.4]: https://github.com/Garmubu/GameDweller/compare/v0.2.3...v0.2.4
[0.2.3]: https://github.com/Garmubu/GameDweller/compare/v0.2.2...v0.2.3
[0.2.2]: https://github.com/Garmubu/GameDweller/compare/v0.2.0...v0.2.2
[0.2.0]: https://github.com/Garmubu/GameDweller/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/Garmubu/GameDweller/releases/tag/v0.1.0
