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
 gd-core  gd-metadata gd-indexers gd-clients gd-torrent gd-security gd-install ...
   │
 SQLite (sqlx, migrations/)      Windows Credential Manager (keyring)
```

## Crates

| Crate | Responsibility |
|---|---|
| `gd-common` | Helpers shared by every crate, without dependencies but the Windows API: time and civil dates, text and HTML references, file names, poisoned lock recovery, UTF-16 strings, handles, and programs started quietly or with administrator rights |
| `gd-core` | Domain models, SQLite database and repositories, activity journal, settings, secrets |
| `gd-metadata` | Steam Store and IGDB clients, metadata cache, client-side rate limiting |
| `gd-indexers` | Definition catalog (Prowlarr Indexers server, cache, custom definitions), Cardigann engine, Torznab client, parallel search with indexer pauses, release name analysis, relevance score |
| `gd-clients` | Torrent client trait and the connectors of qBittorrent (Web API v2, 4 and 5), Transmission (RPC), Deluge (web JSON-RPC) and µTorrent (Web UI API) |
| `gd-torrent` | The integrated client, on `librqbit`: storage that never writes the files left out, Windows-safe names, download queue, sharing limits, implementation of the client trait |
| `gd-security` | Pre-download checks (release metadata and file list), post-download static analysis |
| `gd-sandbox` | Sandboxie Classic detection, installation and box management (`Start.exe`, `SbieIni.exe`) |
| `gd-monitor` | ETW collection, analysis of the box (files and registry hive), rule engine, test report |
| `gd-install` | Release type detection, extraction, silent installation, main executable detection, components of Windows a game needs |
| `gd-probe` | Binary bundled with the application: `install` (inside the box) and `monitor` (elevated ETW collector) |

Business logic lives in the crates and is tested without Tauri. `src-tauri` only exposes
commands, owns the application state and relays events to the interface.

## Conventions

- **Errors**: `thiserror` in libraries, `anyhow` in binaries. Commands return a
  `{ code, message }` object; the interface translates the code when it knows it.
- **No `unwrap()` / `expect()`** outside tests: enforced by Clippy (`unwrap_used`,
  `expect_used` are denied at workspace level, allowed in tests by `clippy.toml`).
- **Secrets** are only stored in the Windows Credential Manager. The database stores the
  name of the credential entry (`api_key_ref`, `credentials_ref`, `secret_fields`), never
  the value. Indexer links are stored without their API key or passkey (placeholders are
  put back when the `.torrent` is fetched).
- **Timestamps** are Unix epoch milliseconds (UTC). JSON columns are stored as text.
- **Database queries** are written with the sqlx query API and verified by repository tests
  that run against the real migrated schema (in-memory SQLite) in `cargo test`. This keeps
  builds hermetic: no database is needed to compile the project.
- **Network**: every outgoing request has a timeout and a fallback behaviour (cached data,
  partial results, explicit error).
- **Interface**: long operations are asynchronous and show progress or a loading state.
  Every user-facing text goes through the translation files (`en`, `fr`, `es`, `it`,
  `de`).

## Main flows

**Indexers.** The catalog lists the definitions of the Prowlarr Indexers project
(`https://indexers.prowlarr.com/master/12`), cached 6 hours in memory and in
`definitions/list.json`; each definition is cached 24 hours. The first time the catalog is
opened, the definitions are read in the background (four at a time) to know which sites list
games (Newznab categories 4000–4999 or 1000–1999), kept in `definitions/games-index.json`.
User definitions in `definitions/custom/*.yml` are added to the list and replace an official
definition with the same id. A site is run by the Cardigann engine (`gd-indexers/src/cardigann`):
definitions are data (templates, CSS selectors, filters), requests stay on the chosen address
(a redirection to another domain is refused, except for the `.torrent` file), and a
Cloudflare-style protection page is reported, never bypassed. An indexer failing three times in
a row is paused (5 minutes, then up to 24 hours); a successful test ends the pause.

**Discover.** The highlights come from the Steam Store `featuredcategories` (new releases,
top sellers, coming soon; no promotions) and the search from `storesearch`. Only games are
shown: the kind of each application is read from `IStoreBrowseService/GetItems` (one request
for up to 50 applications, the same `type` as `appdetails`), cached 30 days in
`metadata_cache` (`steam:app:<appid>`). Known Valve hardware listed in
`crates/gd-metadata/data/not-games.txt` is always excluded (the Steam Deck deposit is sold as
a "game"), and names are checked ("Steam Deck", "Soundtrack", "OST"…) when the store gives no
kind. The details of a product that is not a game say so and cannot be added to the library.

The games whose main content is sexual are left out unless `show_sexual_content` is set. The same
`GetItems` answer tells them (`app_types::is_sexual`): the content descriptors "Adult Only Sexual
Content" and "Frequent Nudity or Sexual Content", or the tag "Hentai" among the first fifteen, since
many games that carry it declare nothing. IGDB gives the theme "Erotic". The filter comes after the
cache, so the setting applies at once. The scan of the games folder ignores it: these games are
already on the disk.

The search by publisher or studio needs exact names: the store search (`search/results`, as JSON)
is asked for what was typed, `GetItems` gives the publishers and developers of the games found
(`include_basic_info`), and `companies.rs` keeps the names that answer (case, accents, spaces and
legal forms do not count; "EA" is "Electronic Arts"). The lists `publisher=` and `developer=` of
these names, five at most, are then read by pages of 100 and merged. The store limits the requests:
a secondary name is only asked in the role seen. When IGDB is configured, the games of the same
companies that are not on Steam are added.

**Games added before their release.** A game announced as *coming soon* is added with the
`upcoming` release state: the torrent search is disabled. A task rereads its release at
startup and every 24 hours; once released, the game becomes `released` ("Released, to
download") and a notification invites the user to start the search. Nothing is downloaded
automatically: the user chooses the release, which then goes through the analysis.

**Download.** The release metadata is checked (risk indicators), the `.torrent` is
fetched with the indexer secrets restored (through the Cardigann `download` block for a
catalog site), added *stopped* to the torrent client, its file list is
checked (dangerous files excluded with priority 0), then the transfer starts. A worker
polls the client; when the download completes, the game moves to *To analyse* and the
static analysis starts.

**Password-protected releases.** The label "Protected" comes from the release name, a
password note in the file list or an encrypted archive found by the static analysis
(`src-tauri/src/protection.rs`), and is remembered in `protected_releases` for the next
searches. Before the test or the installation of a confirmed protected download, the
password window extracts the archives with the password into the work folder of the games
folder, analyses the extracted files (static report `unlocked`), deletes them and keeps the
password in the Credential Manager (`download.<id>.archive_password`). The installation
gets it in `InstallRequest.password`, the probe through a file of the test folder that it
deletes once read.

How each client provides what GameDweller needs (`crates/gd-clients`):

| | qBittorrent | Transmission | Deluge | µTorrent |
|---|---|---|---|---|
| Session | `auth/login` cookie | `X-Transmission-Session-Id` (409) | `auth.login`, `web.connect` | `token.html` + `GUID` cookie |
| Added stopped | `stopped` (5.x) / `paused` | `paused` | `add_paused` | not possible: `stop` right after `add-file` |
| Stop after the metadata | `stopCondition=MetadataReceived` | not possible¹ | not possible¹ | not possible¹ |
| File list | `torrents/files` | `torrent-get` `files`, `fileStats` | `core.get_torrent_status` `files` | `getfiles` |
| File priority | `torrents/filePrio` | `torrent-set` `files-unwanted` | `core.set_torrent_options` `file_priorities` | `setprio` (`p=0`) |
| Start / stop | `torrents/start`, `stop` (5.x) / `resume`, `pause` | `torrent-start`, `torrent-stop` | `core.resume_torrent`, `core.pause_torrent` | `start`, `stop` |
| States | `torrents/info` `state` | `torrent-get` `status`, `error` | `core.get_torrents_status` `state` | `list=1` status flags |
| Category | category | label (4.x) or sub-folder | Label plugin | `label` property |

¹ A magnet starts until its file list is known; GameDweller then stops it before setting the
file priorities (the settings say so for these clients).

**Games folder.** The folder chosen in Settings › Games is checked (`gd-core/src/folders.rs`,
ported from cinearr): no relative path, disk root, system folder, user folder, GameDweller
data or program folder, nor a folder that contains the download folder of the client or is
inside it (after the path mappings). It is read at each launch and on demand
(`src-tauri/src/scan.rs`, one analysis at a time, 30 minutes at most): the folders of the
library are confirmed or flagged *missing*; each new subfolder is identified from its name
(release markers removed, Steam then IGDB search, games only, same title within one character
in ten and same year when known) and added with origin `scan` and its main executable when the
ranking is clear. Nothing found on disk is started. When the folder changes, the stored paths
are rebased on the new folder (the files are not moved) and the folder is read again.

**Isolated test.** Tests are queued and run one at a time (`src-tauri/src/testing.rs`):

1. a disposable box `GD_Test_<report id>` is configured with `SbieIni.exe`
   (see [sandboxie.md](sandboxie.md));
2. `gd-probe monitor` is started with the UAC prompt: it opens the ETW sessions, lists
   the box processes through `SbieDll.dll`, samples their resources, reads the accesses
   refused by Sandboxie from its resource access monitor, and asks the Sandboxie service
   to log its messages to the test folder;
3. `gd-probe install` is started in the box with `Start.exe`: it runs the real
   installation (`gd-install`), writes its result inside the box, then runs the main
   executable for the execution phase. After a setup program, the probe waits up to
   10 seconds: when a program of the game folder is already running (started by the
   installer), it is observed instead of being started a second time;
4. the execution phase ends after its planned duration (extended by a freeze at startup,
   2 minutes at most), or earlier when the application
   writes a `finish` file next to the probe result (seen in the box as
   `C:\gd-probe-<id>\finish`), holding the reason: `all_processes_exited` when no
   program other than the probe and the Sandboxie helpers has run in the box for
   5 seconds (the host lists the box processes with `Start.exe /listpids`), or
   `finish_requested` when the user chose "Finish the test now". During the execution the
   probe records the exits of the game programs with their code, the windows that stop
   responding, the message boxes and the programs without window, and writes a minidump of a frozen game
   next to its result (see the diagnostic in [security-rules.md](security-rules.md)). The probe then stops the
   game (its Job object and the programs of the game folder) and records the reason. A
   test finished early keeps an idle observation of 30 seconds at most; when the game did
   not run (installation failed or interrupted, no executable, start error), there is no
   idle observation and the verdict is "incomplete" unless something was detected;
5. after the idle observation, the box is terminated, the collector stopped, and
   `gd-monitor` analyses the box files, the box registry hive (loaded offline and
   compared with the machine registry), the events and the messages against
   `rules.toml` ([security-rules.md](security-rules.md)). When the game crashed, froze,
   showed no window or closed early, it also summarises the captures and copies the end
   of the game logs into the diagnostic of the report;
6. the report is stored with the download, the box and the test folder are deleted.

The test of an update (`--scope overlay`) applies it over the recorded folder of the game, seen
from the box; see "Test of an update" in [`security-rules.md`](security-rules.md).

**Installation.** `gd-install` detects the release type, extracts archives with its own
libraries, mounts ISO images, runs installers silently (interactive fallback) and ranks
the executables. Detection (`detect.rs`) lists the ways to install a download, best first:
an installer, a disc image, an archive holding the release, the game itself (portable),
then an archive whose role is uncertain. Installers and archives are searched 3 levels
deep, outside the folders of redistributables and bonus content (`_Redist`, `DirectX`,
`Bonus`, `Soundtrack`, `Manual`, `Support`…); the program of a portable game 6 levels
deep. An archive next to a program of the game (a store cache such as `webcache.zip`, mod
data, a bonus) is a file of the game, never the release, and a ZIP archive is recognised
by its name only (game data formats such as `.pk3` are ZIP files). When an archive gives
nothing to install, the next way is tried (3 at most per level). Wrapping folders, which
hold one subfolder and only links or notes of a download site, are skipped (4 levels at
most) and their files are not copied; the folder kept must hold a program within 2
levels or the marker of a known engine (Unity, Unreal, Mono). The main executable never is a DOS program (`executables::is_dos_program`): a game delivered with
DOSBox or ScummVM starts through this emulator (`emulator.rs`), with the arguments of the GOG
shortcut, of its configuration files, or of its own program. `engine.rs` names the engine of a
folder by its files, for the report of a test. The game is launched in a Job object to follow its process tree and
count the play time.

**Updates of an installed game** (`src-tauri/src/installation.rs`, `backups.rs`,
`gd-install/src/{overlay,backup}.rs`). `InstallRequest.scope` says what the installation does
to the target folder: `Complete` (a new game), `Replace` (a complete game takes the place of the
installed one) or `Overlay` (an update or a DLC, by default when the name of the release says
so). An overlay may hold no program: its files are placed by comparing their paths with the ones
of the game (the folder of the release with the most files in common, otherwise with folders of
the same name, so that `Update\Hades_Data\…` goes into `Hades_Data`). Without any match nothing is
written and the user chooses the folder. Files beside an installer (`Crack\…`) are only reported.

Before the game changes, a backup is made beside it (`.gamedweller\backups\<game>\<date>`, so that
files are renamed, not copied; the analysis of the games folder skips the names starting with a
dot):

| What changes the game | Backup |
|---|---|
| Files copied over it | The replaced files are moved there; the added ones are listed |
| An installer | The whole game is copied first (no hard links: a file changed in place would change in the backup too); after a success only the changed files are kept, found by their size, dates and last change time |
| A complete game | The old folder is renamed there; the files changed since its installation that the new version does not have are taken over (never a program), except those written by updates |

`backup.json` is written before the game is touched and says what to undo: an error or a
cancellation restores the game at once, and `backups::recover` finishes or undoes at startup what a
crash interrupted. An update is recorded in the database (`installed_components.backup`) before its
backup is marked as done: that is how the two cases are told apart. "Go back to this version"
restores the files and the recorded installation (`components::Snapshot`); saved games stay as they
are. One backup is kept per game, for 14 days or until the next update. A game being replaced that
cannot be restored is shown in error, and its restoration is tried again at each start.

**Search of the updates** (`src-tauri/src/updates.rs`, `workers/updates.rs`,
`gd-core/src/{updates,version}.rs`). Three minutes after the start, then every day, the installed
games whose version is known and that are watched are searched, each once a week and 20 a day at
most. The requests follow the pace shared with the cross-seed (`src-tauri/src/background.rs`): 10
seconds between two requests to the same indexer, after the searches of the user, and never to a
paused indexer. A result is an update when it is named after the game, strictly newer (versions of
the same nature only), complete or made for the installed version, seeded, without a high risk nor
a password, and in a language compatible with the installed release. Only these results are stored
(`game_updates`); a version announced by a single result is "To confirm". A new version is announced
once. Nothing is downloaded: the user chooses the release. "Check all updates" uses the same queue.

**DLC** (`src-tauri/src/dlc.rs`, `gd-indexers/src/dlc.rs`). The page of a game lists its DLC on
Steam, without the soundtracks and artbooks: installed (`installed_components.dlc_appid`, from the
releases, a mark of the user, or the `goggame-*.info` files of GOG), included in the release of the
game, or not installed. In every search, the results are compared with the English names of these
DLC (one request for 50 of them, kept in the metadata cache; a background search only uses those
already read). A release named after a
DLC counts as a result of the game, and holds the DLC alone, or the game with it when its name says
so. Without such a hint its size decides, against the median of the complete releases: less than
half is a DLC, three quarters or more is the game with the DLC. In between, or without a size, the
user is asked at the installation, and the background search leaves the release. The search of a DLC
uses its name and shows the releases named after it.

**Components of Windows** (`gd-install/src/{program,prerequisites}.rs`,
`src-tauri/src/prerequisites.rs`). Many games need Visual C++, and those of 2005 to 2010 the old
DirectX libraries, which Windows does not include. The need is read in the import table of the
program of the game, then of the libraries of its folder that it loads; for Unreal, the real program
(`*-Shipping.exe`) is read too. A library found neither beside the program nor in the system folder
is missing; Visual C++ is outdated when its version in the registry is older than the linker of the
game. A library that a game loads later, without naming it in its program, is not seen.

The page of a game reads its installed program, else its downloaded folder. A game still in an
archive or an installer is read by the probe during the isolated test; before it, only the presence of
Visual C++ is checked. At the request of the user, the component is downloaded from the site of
Microsoft over HTTPS, then started with the UAC prompt if its signature is the one of Microsoft; the
file cannot be changed between the check and the start. The installers delivered with a game are
never started outside of the box.

**Uninstallation** (`src-tauri/src/uninstall.rs`, `gd-install/src/uninstall.rs`). The
folder is first checked (`folders::check_removal`): never a system, user, data, program or
download folder, nor the games folder or a folder containing it; a folder outside the games
folder is deleted only when the user confirms its full path. The uninstaller left by the
installer runs silently with a 10-minute limit (Inno Setup `unins000.exe /VERYSILENT`,
NSIS `Uninstall.exe /S _?=<folder>`, MSI `msiexec /x <product code>` found through the
`InstallLocation` of its uninstall entry); its failure is noted in the Activity and the
folder is deleted anyway, without following links, with 3 attempts one second apart for
files in use, then its backups. The download, the security reports and the game are kept: the game goes back
to "Tested", "To analyse" or "Wanted" (`installations::forget`).

**Removal from the library** (`src-tauri/src/removal.rs`) deletes the game from the
computer: refused while the game runs, is installed or tested, or one of its downloads is
in progress. The installed game is uninstalled as above; each torrent is removed from the
client with its files, or, when the client cannot do it, its files are deleted by
GameDweller if they are strictly inside the download folder of the torrent
(`folders::check_download_removal`) and the torrent stays to be removed in the client;
work folders, archive passwords and the history of the game go too, then the game (its
releases, downloads and reports by cascade), and one Activity event keeps the title and the
space freed. When something cannot be deleted, the game stays in the library with what is
left (`games.removal`, "Removal incomplete") and the removal can be tried again; the memory
of protected releases is kept.

**Integrated client.** `gd-torrent` runs one `librqbit` session, started when the client is
chosen or still has torrents, and closed when GameDweller exits or before an update. The
library knows nothing of the queue: the table `builtin_torrents` holds it, and `Builtin::tick`,
called every second, makes the session follow it (one download at a time, the finished ones
shared until the ratio or the time chosen). The session keeps no list of torrents from one start
to the next, only the pieces already checked, which are trusted when the size and date of the
files have not changed. Pieces are shared by several files: the bytes of a file left out that
arrive with a neighbour go to `<infohash>.parts` in the application data, never to the file.

**Seeds and peers.** Every client tells, for a running torrent, the peers connected and those the
trackers announce, apart for the seeds (the peers that have the whole torrent) and the others,
with the upload speed and the ratio. What a client does not tell is `None`, never 0. The worker
stores them in `downloads` (cleared once the download is finished or stopped), and the Downloads
page takes those of the integrated client from `builtin_overview`, which also covers the torrents
being shared. `librqbit` drops the counts announced by the trackers: the copy in
`vendor/librqbit-tracker-comms` keeps them, without any request more. The files and the trackers
of a torrent are read when its details are opened (`download_files`, `download_trackers`).

**Cross-seed** (`src-tauri/src/crossseed.rs`, rules in `gd-core/src/crossseed.rs`). Off by
default. After an installation (and, if chosen, for past installed downloads, 50 a day), the
ticked indexers are searched for the release, 10 seconds apart per indexer, never while the user
searches. A result of exactly the same size has its `.torrent` fetched, checked like any download
and compared file by file (same relative names and sizes, a different root folder allowed). The
files are hard linked under `<save folder>\cross-seed\<tracker>` and given to the client, which
checks them: the torrent is kept only when complete (`gd-clients/src/seed.rs`). An indexer already
searched is not asked again for 30 days. Removing a download removes its cross-seeds first.

## Data locations

| Data | Location |
|---|---|
| Database | `%APPDATA%\io.github.garmubu.gamedweller\gamedweller.db` |
| Logs (daily rotation, 14 files) | `%LOCALAPPDATA%\io.github.garmubu.gamedweller\logs\` |
| Secrets | Windows Credential Manager, service `GameDweller` |
| Integrated client (`.torrent` files, checked pieces, `.parts`, DHT nodes) | `%APPDATA%\io.github.garmubu.gamedweller\bittorrent\` |
| Sandbox boxes (during a test) | `%APPDATA%\io.github.garmubu.gamedweller\sandbox\` |
| Test working files (during a test) | `%APPDATA%\io.github.garmubu.gamedweller\tests\<report id>\` |
| Games | Library folder chosen in Settings (default `%USERPROFILE%\Games\GameDweller`) |
| Previous versions of the games (14 days) | `.gamedweller\backups\<game>\` beside each game |
