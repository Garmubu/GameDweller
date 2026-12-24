# Security rules

GameDweller never claims that a download is safe. Its checks look for known signs of
malicious behaviour; the best outcome is that *nothing suspicious was detected*.

## Verdicts

| Verdict | Condition |
|---|---|
| 🔴 Malicious behaviour detected | at least one **critical** detection |
| 🟠 Suspicious behaviour | **high** or **medium** detections |
| ⚪ Nothing suspicious detected during the test | only **info** detections, or none |
| 🟡 Incomplete test | isolated test during which the game was not run (installation failed or interrupted, no executable found, the game could not start), or crashed or froze, with only **info** detections or none |

An incomplete test does not make the game "tested": installing it follows the
"Allow Install without testing" setting, as for a game never tested. Detections made during
the installation keep their verdict (malicious or suspicious) even when the game did not
run. When the installation gives no executable, the report lists the files obtained (200 at
most) and offers to choose the program, which runs the test again. A disc image is not
mounted in the box: its test ends with "A disc image cannot be tested in the sandbox".

Every report reminds the limits: malware can detect the sandbox, delay its action or only
act after several launches; the static analysis runs nothing and unknown malware can go
unnoticed.

## Indexers

- Definitions of the catalog are data, never code: templates only read the variables given
  to them, selectors and filters only transform text. They have no access to files or
  commands.
- The requests of an indexer only go to the address chosen among its links (same domain or
  subdomain); a redirection elsewhere is refused, except for the `.torrent` file itself.
- Passwords, API keys, passkeys and cookies are kept in the Windows Credential Manager,
  never in the database or the logs; links are stored with placeholders instead of secrets.
- Anti-robot protections (Cloudflare and similar) and captchas are reported to the user and
  never bypassed.
- Answers are limited in size (32 MiB per page, 64 MiB for the definition list).
- Being a private tracker does not make an indexer trusted: the *trusted* flag stays a
  manual choice, off by default.

## Before the download

- Release metadata: no seeders, size inconsistent with the other results of the game,
  very recent upload on an untrusted indexer (risk indicators shown before sending).
- File list (from the `.torrent` or the client): dangerous extensions (`.scr`, `.lnk`,
  `.bat`, `.cmd`, `.vbs`, `.js`, `.ps1`, `.hta`, `.pif`, `.com`) and double extensions
  are excluded from the transfer (priority 0); releases without installer or game data are
  flagged. An archive accompanied only by side files and a note whose name speaks of a
  password labels the release "Protected (probable)" (see below).

With the integrated client, a file left out is never created: a piece covering it and a kept
file is stored partly in a `.parts` file of the application data, which is not executable and is
deleted with the torrent. The names of a torrent are made safe for Windows (no `:` stream, no
`CON`, nothing outside the download folder).

With a SOCKS5 proxy, the integrated client sends everything through it: DHT, local discovery,
incoming connections and UDP trackers, which would show the address of the user, are turned
off, host names are resolved by the proxy, and transfers stop when it no longer answers. Its
account is kept in the Windows Credential Manager. Exchanges with peers are not encrypted
(`librqbit` does not offer it).

The address of a tracker often holds the passkey of the user. The interface only receives its site
(`https://tracker.example`), and the links in the errors of the trackers are reduced the same way,
for every torrent client.

## Cross-seed

Off by default, and limited to the indexers the user ticks. Only downloads that passed the checks
and have been installed are shared elsewhere; a download with excluded files, a protected release
or a malicious verdict never is. The `.torrent` found on another tracker goes through the same file
checks, and its names are refused if they are not safe for Windows. Nothing is downloaded: a
torrent that the client does not find complete is removed, without deleting the files. The original
files are only hard linked, never modified, and nothing is executed.

## Static analysis (after the download)

Authenticode signature (`WinVerifyTrust`), PE analysis (known packer sections, abnormal
entropy of executable code), programs disguised as documents, tiny or truncated content,
password-protected archives, Microsoft Defender scan when it is the active antivirus.
Rule identifiers: `disguised_executable`, `tiny_release`, `size_mismatch`,
`encrypted_archive` (info: a password-protected archive labels the release "Protected"),
`unreadable_archive` (medium: damaged or unexpected archive), `packed_executable`,
`high_entropy_code`, `signature_tampered`, `signature_revoked`, `signature_expired`,
`signature_untrusted`, `unsigned_executable` (info), `defender_threat` (critical).

## Password-protected releases

A password-protected archive is neither blocked nor judged malicious: the release is
labelled "Protected" and the user decides. Protected releases are often fakes (the
password is sold, or hides a program that antivirus software cannot scan), so the label
tells the user that a password will be asked and to check where it comes from.

- **Label**: "Protected (probable)" when the release name speaks of a password
  (`release_name.rs`) or when the torrent holds only archives, side files and a password
  note (`file_rules.rs`); "Protected (confirmed)" when the static analysis finds an
  encrypted ZIP, 7z or RAR archive. A confirmed label is never lowered.
- **Memory**: labelled releases are recorded in `protected_releases` (info hash, title,
  indexer, source); a search result with the same info hash, or the same title on the same
  indexer, is labelled at once. "Hide protected releases" in the search window is saved in
  the settings; protected releases come after the others of equal relevance.
- **Password**: the test and the installation of a confirmed protected download ask for
  the password first. The archives are extracted with it into a temporary folder of the
  games folder, the extracted files get a static analysis (report "Archive extracted"),
  then the folder is deleted. A wrong password shows "Wrong password" and can be typed
  again without limit. The password is kept in the Windows Credential Manager
  (`download.<id>.archive_password`) for the test and the installation, and deleted with
  the download or the game; it is never written in a log, a report or a command line
  (`gd-probe` reads it from a file of the work folder and deletes the file at once).

## Updates of an installed game

- Nothing is downloaded or installed without an action of the user, and an update goes through
  the same steps as a game: file rules, static analysis, isolated test.
- No file of the game is replaced without a backup. The user may only refuse the copy of the whole
  game made before an installer, after a warning; a failure then leaves the game in error.
- Files stay inside the folder of the game: their paths come from the download and are checked, and
  the folder chosen by the user must be in the game.
- An update made for another version, or not newer than the installed one, asks for a confirmation.
  Versions of different natures are never compared.
- What an installer writes outside the folder of the game (registry, `ProgramData`) is not undone
  by the return to the previous version: the interface says so.

## Isolated test (Sandboxie)

The rules of the test are defined in
[`crates/gd-monitor/rules.toml`](../crates/gd-monitor/rules.toml), embedded in the
application, with a French and an English description each. Observations come from the
content of the box (files, registry hive loaded offline and compared with the machine
registry), from ETW events of the box processes (process starts with their command
lines, DNS queries, accesses to processes outside of the box), from the messages of
Sandboxie (blocked actions) and from resource samples (processor and memory).

Programs that always run in a box (`gd-probe.exe`, Sandboxie helpers, `conhost.exe`) are
ignored.

### Test of an update

An update or a DLC of an installed game is applied over the real folder of the game *as seen from
the box*: Sandboxie lets the programs of the box read the files of the machine and keeps what they
write in the box, so no copy of the game is needed. The probe starts the program recorded for the
game. A complete game, even a newer version of an installed one, is tested in an empty folder.

- To change a file of the machine, Sandboxie copies it into the box first, and refuses beyond
  `CopyLimitKb`. Without this setting the recent versions copy everything, which could fill the
  disk, and the old ones refuse the files of most games (48 MB). The box of an update gets the size
  of the largest file of the game, within the free space of the disk (1 GB is kept).
- When a file of the game is still too large (`SBIE2102`), the test is "Incomplete": it is never
  "Nothing suspicious", since the update was not applied entirely.
- The size and the date of every file of the game are compared before and after the test. A
  difference makes the test "Incomplete", unless the user played the game meanwhile, which stays
  possible: the probe only follows the programs of its own box.
- The report counts the files added and modified in the game and names the programs replaced.

### Diagnostic of a game that crashes or freezes

The diagnostic explains how the game ended; it adds no detection. A game that crashes or
freezes makes the test incomplete, with the synthesis as reason: it could not be observed
normally.

- **Signals of Windows**, collected by the probe in the box every second during the
  execution: the exit code of each program of the game (`GetExitCodeProcess`, known codes
  translated), the windows that stop responding (`IsHungAppWindow`, after 5 seconds
  without messages) and the programs without a visible window 20 seconds after their
  start. A crash is an exit with an error code (`0x8000_0000` and above) or the start of
  `WerFault.exe` or `CrashReportClient.exe` (Unreal); within 10 seconds of the start it is a
  crash at startup. A game is frozen when a window does not respond for 15 seconds, or still
  does not respond at the end. The text of the message boxes is recorded (5 at most): such a
  box is not the window of the game.
- **Game that never opened**: when no window of the game was seen and the reason is known, the
  test is incomplete and says it. In this order: a component of Windows that the program of the
  game needs and that is missing (see "Components of Windows" in
  [architecture.md](architecture.md)), or that the game names in its own message (Unreal);
  another missing library (`0xC0000135`); an older Visual C++, only for a missing function
  (`0xC0000139`) or a crash in its libraries; an anti-cheat program (`EasyAntiCheat` or
  `BattlEye` folder), which rarely works in a sandbox; the message of the game. The probe
  starts the game with `SEM_FAILCRITICALERRORS`: a missing library ends it at once instead of
  leaving a message of Windows that nobody closes.
- **Captures**: a minidump without the memory of the process (threads, stacks, modules) of
  a window frozen for 15 seconds, or of a game still frozen when the test stops it,
  2 per test at most; a minidump written by Windows Error Reporting in the box is read
  too. The host reads it without the symbols of the game and keeps only a summary: for the
  main thread and the 5 busiest threads, the modules of the first 8 calls with the
  nearest exported function, and the exception of a crash. The minidump is deleted with
  the box. The categories of module (network, graphics, game platform, sound,
  controllers, files, waiting for another thread) are data:
  [`crates/gd-monitor/diagnostic-modules.toml`](../crates/gd-monitor/diagnostic-modules.toml).
- **Logs of the game**, read in the box before it is deleted: the standard places of
  Unity, Unreal, Godot, GameMaker, RPG Maker, NW.js, Electron, Ren'Py, Java, DOSBox and
  ScummVM (the engine is found from the files of the game, its log first), then any `.log`
  file, or `.txt` file whose name holds `log`, `crash`, `error`, `output` or `traceback`,
  written under the user profile of the box or the game folder. At most 5 files, the last
  400 lines or 64 KiB of each, 256 KiB in all; lines cut at 1,000 characters; the Windows
  user name is replaced by `%USERNAME%`. Lines holding
  `Exception`, `Error`, `Failed`, `Crash`, `Fatal`, `Assert`, `NullReference`,
  `Could not`, `Unable to`, `SteamAPI`, `timeout`, `socket`, `D3D` or `Vulkan` are shown
  first.
- **Link with the network**: the synthesis blames the blocked Internet access only when a
  blocked attempt came less than 10 seconds before the crash or the freeze **and** the
  capture or the log shows a network wait or error. A coincidence in time alone is
  reported as such, without a confirmed link.
- **First significant call**: the waits and system calls at the top of a stack
  (`ntdll!Nt*`, `ntdll!Zw*`, `win32u`, `WaitFor*`, `Sleep*`, listed in the data file) are
  skipped in the synthesis, which names the first call after them; the full stack stays in
  the report.
- **Restriction of the sandbox** (`sandbox_ipc`): `SbieDll.dll` followed by `rpcrt4`,
  `combase` or `ole32` among the first 6 significant calls means that the game waits for a
  Windows service whose access the sandbox restricts. It is not a suspicious behaviour but
  a compatibility limit of the test, and this category comes before the others.
- **Refused service**: the collector reads the resource access monitor of Sandboxie
  (`IpcTrace=D`: refused IPC objects and RPC bindings). A refusal, or an RPC binding that
  Sandboxie did not redirect to an opened port, by the frozen program less than
  10 seconds before Windows noticed the freeze (5 seconds before the program stopped
  answering), or up to 2 seconds after (the entries are dated when the collector reads
  them), names the service, from the module that made the binding or the object name
  (table `[[service]]` of the data file: Bluetooth, audio, font cache, qWave, network
  status, network profiles, proxy detection, printing, smart cards, UPnP discovery).
- **Temporary stall**: a window that stops responding for 15 seconds or more, then
  responds again, is a stall (`stalled`), not a hang (`hung`, until the end). A stall
  followed by at least 30 seconds of execution does not make the test incomplete: it stays
  in the diagnostic for information. If the game stops during the stall or less than
  30 seconds after it, the test is incomplete. A freeze that starts within 10 seconds of
  the start of the game extends the execution phase until the game responds again, by
  2 minutes at most, so that the game is observed for the planned duration.

### Templates of the test box

The boxes are created with `ConfigLevel=10`, so that Sandboxie adds none of its default
templates without our knowledge. The templates that Sandboxie-Plus 1.19.2 (Classic
5.74.2) adds to a new box were reviewed; those kept are written explicitly
(`Template=…`, list `TEMPLATES` of `crates/gd-sandbox/src/config.rs`). Criterion: better
compatibility for games without weakening the isolation of files, registry, network or
processes.

| Template | Decision | Reason |
|---|---|---|
| `OpenBluetooth` | kept | Lets programs query the Bluetooth service of Windows (`bthserv`) through an RPC binding with a short timeout (`RpcPortBinding=BluetoothApis.dll,…,TimeOut=y`). Unity games enumerate the Bluetooth devices at startup and otherwise wait about 30 seconds for an answer that never comes. Files, registry and network stay isolated and Internet stays blocked. Sandboxie only adds this template to boxes without `DropAdminRights`: it is opened here on purpose, the programs of the box keep the rights of a standard user towards the service. The setting `OpenBluetooth=y` of Sandboxie-Plus 0.6.5 was replaced by this template in 0.7.3. |
| `qWave` | kept | Opens the device of the network quality driver (`\Device\QWAVEdrv`), used by some games for voice or online play. Nothing can be sent while the network is blocked. |
| `SkipHook` | left out | Skips hooks of Sandboxie for a few named programs (two games, media players); those programs could then list the windows and processes outside of the box, which weakens the process isolation. |
| `FileCopy` | left out | Only changes how existing files of the machine are copied into the box (thumbnail caches, Firefox, media files left read-only); a tested game writes its own files in the box. For the test of an update, the size limit is set directly (`CopyLimitKb`). No gain. |
| `BlockPorts` | left out | Blocks a few network ports; redundant with the blocking of all Internet accesses. |
| `LingerPrograms` | left out | Stops listed programs (`RunDll32.exe`, `DllHost.exe`…) when the game ends: a program left running would be hidden from the observation at rest, and `RunDll32.exe` is a common way to keep malicious code running. |
| `AutoRecoverIgnore` | left out | Concerns the recovery of files, disabled in a test box that is deleted. |
| `OpenSmartCard` | left out | Added by Sandboxie Classic to boxes without `DropAdminRights`; games do not use smart cards. |


### Windows Defender

| Rule | Severity | Source | Description |
|---|---|---|---|
| `defender_disable_command` | critical | process start (ETW) | Attempt to disable Microsoft Defender from the command line |
| `defender_exclusion_command` | critical | process start (ETW) | Microsoft Defender exclusion added from the command line |
| `defender_service_stop` | critical | process start (ETW) | Attempt to stop the Microsoft Defender service |
| `defender_policy` | critical | box registry (value) | Windows Defender policy changed in the registry |
| `defender_exclusion_registry` | critical | box registry (value) | Windows Defender exclusion added in the registry |

### System changes

| Rule | Severity | Source | Description |
|---|---|---|---|
| `shadow_copies_deleted` | critical | process start (ETW) | Shadow copies or Windows recovery deleted |
| `uac_disabled` | critical | box registry (value) | User Account Control (UAC) disabled |
| `uac_disabled_command` | critical | process start (ETW) | User Account Control changed from the command line |
| `firewall_disabled` | critical | process start (ETW) | Attempt to disable the Windows firewall |
| `firewall_changed` | medium | process start (ETW) | Windows firewall changed (netsh) |
| `firewall_rules_registry` | medium | box registry (value) | Firewall rule added in the registry |
| `hosts_modified` | critical | box content | The hosts file was modified |
| `driver_load_blocked` | high | Sandboxie message | Attempt to load a driver (blocked by Sandboxie) |
| `raw_disk_access` | high | Sandboxie message | Direct disk access denied |
| `network_config_blocked` | high | Sandboxie message | Network configuration change blocked |
| `password_change_blocked` | high | Sandboxie message | Account password change attempt blocked |
| `wallpaper_change` | info | Sandboxie message | Wallpaper change attempt blocked |

### Persistence

| Rule | Severity | Source | Description |
|---|---|---|---|
| `winlogon_hijack` | critical | box registry (value) | Windows logon start-up changed (Winlogon) |
| `ifeo_debugger` | critical | box registry (value) | Program start-up hijacked (Image File Execution Options) |
| `appinit_dlls` | critical | box registry (value) | Library injected into every program (AppInit_DLLs) |
| `run_key` | high | box registry (value) | Automatic start with Windows (Run/RunOnce key) |
| `startup_folder` | high | box content | File added to the Startup folder |
| `scheduled_task_file` | high | box content | New scheduled task |
| `scheduled_task_registry` | high | box registry (value) | Scheduled task registered (TaskCache) |
| `scheduled_task_command` | high | process start (ETW) | Scheduled task created (schtasks) |
| `service_created` | medium | box registry (new key) | New Windows service (may be legitimate: anti-cheat, controller driver…) |
| `service_command` | high | process start (ETW) | Service created or changed (sc) |
| `wmi_subscription` | high | process start (ETW) | Permanent WMI subscription (persistence) |
| `service_start_blocked` | medium | Sandboxie message | Attempt to start a service (blocked or limited by Sandboxie) |

### Processes

| Rule | Severity | Source | Description |
|---|---|---|---|
| `powershell` | high | process start (ETW) | PowerShell started by the installer |
| `encoded_command` | high | process start (ETW) | Encoded or obfuscated command line |
| `script_host` | high | process start (ETW) | Windows script execution (wscript, cscript, mshta) |
| `download_tool` | high | process start (ETW) | Download or decoding tool (certutil, bitsadmin, curl) |
| `living_off_the_land` | medium | process start (ETW) | System program often abused, started by the installer (regsvr32, rundll32, wmic…) |
| `command_shell` | info | process start (ETW) | Command interpreter started (common for installers) |
| `security_tools_killed` | high | process start (ETW) | Attempt to stop security software |

### Files

| Rule | Severity | Source | Description |
|---|---|---|---|
| `temp_executable` | medium | process start (ETW) | Executable dropped in the temporary folder and started |
| `system_folder_write` | high | box content | Program or library written to the system folder (common redistributable components excluded) |
| `driver_file` | high | box content | Driver dropped in the drivers folder |
| `appdata_executable` | medium | box content | Program or script dropped in AppData or ProgramData |

Known false alert: a "portable" Electron game (a single `.exe` made by electron-builder) unpacks
itself in the temporary folder and starts from there. Measured on 24 December 2026 with
electron-builder 25.1.8 and Electron 33.2.1: `temp_executable` and `network_temp_program` with the
strict blocking (Suspicious), and also `network_then_execute` with the network filter (Malicious).
The rules are kept as they are: malware does the same. Such a program also looks like an NSIS
installer, so it is started as one and its installation does not end.

### Network

Internet access is blocked in the box: no connection made during a test reaches its
destination. The blocking is strict by default; the user can choose the network filter for a game
that does not bear it ([compatible mode](sandboxie.md#compatible-mode-the-network-filter)). What the report shows is which program tried to reach the network and where.
The attempts (name resolutions, connections, `SBIE1307` messages) are grouped by program
and destination, and each program is classified:

- **program of the game**: under the installation folder of the test or in the downloaded
  files (installer). A `SBIE1307` message only names the program: it is matched with the
  started processes, then with the files written in the box;
- **system tool**: `powershell`, `pwsh`, `cmd`, `rundll32`, `mshta`, `wscript`, `cscript`,
  `certutil`, `bitsadmin`, `regsvr32`;
- **program of a temporary folder**: path containing `\Temp\` or `\AppData\`;
- **other program**.

| Rule | Severity | Source | Description |
|---|---|---|---|
| `game_network` | info | network activity | The game tried to reach the Internet (one detection per program, with its destinations) |
| `game_direct_ip` | medium | network connection (ETW) | The game connected to a public IP address without resolving any name before |
| `dns_query` | medium | DNS query (ETW) | DNS resolution by a program outside the game |
| `network_connection` | medium | network connection (ETW) | Connection attempt by a program outside the game (local and loopback addresses ignored) |
| `internet_blocked` | medium | Sandboxie message | Internet access blocked for a program outside the game |
| `network_burst` | medium | network activity | More than 20 different destinations within one minute |
| `network_indicator` | high | DNS query (ETW) | Destination of the indicator list (below) |
| `network_system_tool` | high | network activity | Network access by a system tool |
| `network_temp_program` | high | network activity | Network access by a program started from a temporary folder or AppData |
| `network_then_execute` | critical | network activity | A network attempt, then the execution of a new program or script written in the box outside the game (common redistributable packages excluded) |

The indicator list, `crates/gd-monitor/network-indicators.toml`, is local and short. A
resolved name matches when it is a listed name or one of its sub-domains. Categories:

| Category | Content |
|---|---|
| `paste_site` | Text sharing sites (payloads or addresses stored as text) |
| `url_shortener` | Link shorteners |
| `dynamic_dns` | Dynamic DNS services |
| `tunnel` | Tunnels exposing a local server (ngrok, Cloudflare quick tunnels…) |
| `discord_webhook` | Discord: webhooks receive stolen data; only the host name is visible, so the whole service is listed |
| `telegram_api` | Telegram bot interface |
| `public_ip_service` | Services returning the public IP address |

DNS queries are recorded through the `Microsoft-Windows-DNS-Client` ETW provider. When
Sandboxie refuses the lookup before the DNS client logs it, only the `SBIE1307` message
remains: the program is known, not its destination, and the indicator list cannot apply.

### Registry changes

Every change of the box registry is listed in the report (500 at most, the changes that
triggered a rule first) with a category: automatic start, service, security policy,
uninstall information, file association, game setting (a key under
`HKCU\Software\<publisher or game>` named like the game), background, other.

Some changes appear in every test, whatever the game: Windows writes them when any
program starts, Sandboxie when it creates the box. They are listed in
[`crates/gd-monitor/registry-baseline.toml`](../crates/gd-monitor/registry-baseline.toml),
counted apart ("usual changes of Windows and of the sandbox") and folded in the report. A
change that triggered a rule, an autostart key or a service is never background, and a
test checks that no pattern of the list covers a key targeted by a rule. To measure the
list again (new Windows or Sandboxie version), run the `sandbox-test` workflow by hand
with "baseline" checked: a program that does nothing is tested and the changes are
listed in the job summary.

### Injection

| Rule | Severity | Source | Description |
|---|---|---|---|
| `process_injection` | high | process access (ETW) | Process outside of the box opened with write or thread creation rights |

A program opens the children it starts: the accesses between programs of the box are left out,
also when the start of the child is read just after (5 seconds at most).

### Resources

| Rule | Severity | Source | Description |
|---|---|---|---|
| `hidden_cpu_usage` | high | resource samples | High processor usage during idle observation by a program without window (possible cryptocurrency miner) |
| `high_memory` | info | resource samples | Very high memory usage |

## Adding a rule

1. Add a `[[rules]]` entry to `rules.toml` with an identifier, a category, a severity, a
   source, conditions and the French and English descriptions.
2. Document it in this file (a unit test checks that every rule is listed here).
3. Add a case to the rule engine tests in `crates/gd-monitor/src/rules.rs`.
