# Sandboxie integration

GameDweller tests installers in [Sandboxie Classic](https://github.com/sandboxie-plus/Sandboxie)
(GPL-3.0), driven entirely from the application: the Sandboxie interface is never shown.
The integration lives in the `gd-sandbox` crate.

## Why Sandboxie

The test must work on Windows Home (no Windows Sandbox, no Hyper-V), depend on no external
service and let installers behave as they would on the real machine. Sandboxie redirects
every write (files and registry) to a dedicated folder instead of refusing it: the
installer runs to the end and everything it changed is gathered in the box, ready to be
analysed. Only features of the free Sandboxie core are used.

## Installation

- The official installer is pinned in [`scripts/sandboxie.json`](../scripts/sandboxie.json)
  (release, file name, SHA-256, size).
- The release pipeline downloads it, verifies the checksum and bundles it, with the pin
  file, as an application resource. No download happens on the user's computer.
- When the user clicks *Install Sandboxie Classic* (Settings → Security), the checksum is
  verified again, then the installer runs with `/S` through the UAC prompt (a kernel
  driver is installed).
- An existing Sandboxie Classic or Sandboxie-Plus installation is used as is. When the bundled
  version is more recent than an installed Sandboxie Classic, the settings propose to update it:
  the same installer replaces the programs and keeps the boxes and their settings.

Detection reads the `ImagePath` of the `SbieDrv` driver and `SbieSvc` service
(`HKLM\SYSTEM\CurrentControlSet\Services`), checks that `Start.exe` and `SbieIni.exe`
exist, reads the version of `SbieSvc.exe` and the state of the service. `SandMan.exe`
next to them means Sandboxie-Plus.

## Test boxes

One disposable box per test, named `GD_Test_<id>`, created with `SbieIni.exe set` /
`append` and removed afterwards (`Start.exe /terminate`, `delete_sandbox_silent`, then
`SbieIni.exe set GD_Test_<id> * ""`). Boxes left by an interrupted session are removed at
startup.

| Setting | Value | Purpose |
|---|---|---|
| `Enabled` | `y` | Creates the box. |
| `ConfigLevel` | `10` | Marks the box as configured, so that Sandboxie Control does not add its default templates and recovery folders. |
| `FileRootPath` | `<app data>\sandbox\%SANDBOX%` | Box content under a folder controlled by GameDweller. |
| `FakeAdminRights` | `y` | Installers believe they are administrators and do not ask for elevation. |
| `DropAdminRights` | `y` | Real administrator rights are removed. |
| `ClosedFilePath` | `InternetAccessDevices` | Strict blocking: no access to the network devices (Internet blocked for every program of the box). |
| `ClosedIpcPath` | `\RPC Control\DNSResolver` | Compatible mode only, instead of the line above: the service that resolves the names runs outside of the box. |
| `AllowNetworkAccess` | `n` | The network filter blocks the box, when it is on (see below). |
| `BlockNetworkFiles` | `y` | No access to network shares. |
| `ReadFilePath` | download folder | The download can be read but not modified. |
| `AutoRecover`, `AutoDelete`, `NeverDelete` | `n` | No recovery prompts; GameDweller deletes the box itself. |
| `NotifyInternetAccessDenied`, `NotifyStartRunAccessDenied` | `y` | Blocked actions produce Sandboxie messages (`SBIE1307`, `SBIE1308`), collected for the report. |
| `IpcTrace` | `D` | Refused accesses to IPC objects and the RPC bindings of the programs go to the resource access monitor, read by the collector to name the Windows service a frozen game waits for. |
| `Template` | `OpenBluetooth`, `qWave` | Templates of `Templates.ini` that help games, chosen in [security-rules.md](security-rules.md#templates-of-the-test-box). |

Programs are started with `Start.exe /box:GD_Test_<id> /silent [/wait] [/hide_window]`.

The elevated collector of the probe lists the processes of the box through `SbieDll.dll`
(`SbieApi_EnumProcessEx`, `SbieApi_QueryProcess`, `SbieApi_GetVersion`); the application
itself never loads this DLL. Sandboxie messages are only handed to the session leader
(Sandboxie Control or SandMan) by `SbieApi_GetMessage`, so the collector asks the service
to write them to a file for the duration of the test (`LogFile` value of the `SbieSvc`
service key, restored afterwards), and keeps the lines of the test box. It also starts the
resource access monitor of the session (`SbieApi_MonitorControl`, left running if another
program such as SandMan already reads it) and reads it every 100 ms
(`SbieApi_MonitorGetEx`): only the refused IPC and pipe accesses and the RPC bindings of
the box programs are kept, 2,000 at most. The monitor gives one reader the entries: while
the Trace Log of SandMan is open, both share them.

## Compatible mode: the network filter

With the strict blocking, the network calls of a program fail at once with "access denied", even the
creation of a socket or the reading of the network settings. Some programs do not expect it. The
version of NW.js delivered by RPG Maker MV 1.6 waits for ever for the network settings and opens no
window; Electron 4 stops when it starts. More recent versions of both work.

The report of a test says when the blocking is the likely cause: the engine is NW.js, RPG Maker MV/MZ
or Electron and the game did not run normally, or a program froze or crashed less than 10 seconds
after a blocked access. It proposes to test again in the *compatible mode*, never by default:

- the network devices stay open, and the network filter of Sandboxie (`NetworkEnableWFP`, based on the
  Windows Filtering Platform) refuses the connections and drops the datagrams of the box. The ICMP
  requests are refused, and the name resolution is closed (`ClosedIpcPath`);
- this setting belongs to the whole Sandboxie installation. `gd-probe filter` turns it on before the
  test, with the agreement of the user, and puts it back as it was at the end. The driver applies it
  at once (`SbieApi_ReloadConf` with the flag `SBIE_CONF_FLAG_RECONFIGURE`): no restart, and it works
  with the Classic edition. Its previous value is kept in `sandbox\network-filter` of the application
  data, so that a test interrupted by a crash is repaired at the next start;
- nothing of the download runs before the check made in the box: the driver says that the filter is
  on, and a connection to a reserved address (`192.0.2.1`) must be refused;
- the filter is checked 20 times a second during the test (`SbieApi_QueryDrvInfo`). When it goes off,
  the programs of the box are stopped at once and the test is incomplete.

The strict blocking remains the default: it does not depend on a setting that another program can
change, and a fraction of a second passes between the loss of the filter and the end of the
programs. The blocked connections give no `SBIE1307` message: the collector records their
destinations through ETW (`Microsoft-Windows-Winsock-AFD`).

## Validation

The [`sandboxie` workflow](../.github/workflows/sandboxie.yml) installs the pinned release
on a Windows runner and runs [`crates/gd-sandbox/examples/validate.rs`](../crates/gd-sandbox/examples/validate.rs),
which creates a box with the configuration above and checks:

- the templates written in the box exist in the `Templates.ini` of the installed version;
- writes to `C:\Windows` land in the box (`drive\C\…`) and not on the machine;
- `HKLM` writes succeed thanks to the simulated rights and land in the box hive
  (`RegHive`);
- Internet access works on the host and is blocked in the box;
- the download folder is readable and cannot be modified from the box;
- `Start.exe /listpids`, the SbieDll process functions and `/terminate` work;
- the box content and configuration are removed.

The [`sandbox-test` workflow](../.github/workflows/sandbox-test.yml) checks the compatible mode: no
connection, datagram nor name resolution gets through, the box is stopped when the filter is turned
off, a program imitating malware is still found, and a game laid out like those of RPG Maker MV runs.

The simulated administrator rights, the integrity level and the messages are reported for
information. The workflow runs on every change of `gd-sandbox` or of the pinned release
and can be started manually.

Results with Sandboxie Classic 5.74.2 on `windows-latest` (all required checks pass):

- file and `HKLM` writes are redirected into the box, Internet access is blocked
  (`SBIE1307` logged), the download is readable and cannot be modified, programs see
  simulated administrator rights without a high integrity level;
- the checks use a small GUI program, like the probe: on the runner, console programs
  started in the box are sometimes terminated at start;
- a program started while the previous programs of the box are closing can be terminated
  by Sandboxie before it runs (exit code `0x40010004`): such starts are retried;
- paths must be given with their long names (`C:\Users\runneradmin`, not
  `C:\Users\RUNNER~1`), otherwise the box rules do not apply.

## Limits

These are stated in the interface and in every test report:

- Sandboxie is not a virtual machine: it relies on a kernel driver and user-mode
  interceptions on the real machine. A flaw in Sandboxie or in Windows would allow
  escaping the box.
- Sandboxie is detectable (`SbieDll.dll` is injected): advanced malware may stay inactive
  during a test, delay its action or only act after several launches.
