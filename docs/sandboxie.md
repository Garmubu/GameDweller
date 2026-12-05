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
- An existing Sandboxie Classic or Sandboxie-Plus installation is used as is.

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
| `ClosedFilePath` | `InternetAccessDevices` | Sandboxie Classic: no access to the network devices (Internet blocked for every program of the box). |
| `AllowNetworkAccess` | `n` | Same restriction when Sandboxie-Plus filters with the Windows Filtering Platform. |
| `BlockNetworkFiles` | `y` | No access to network shares. |
| `ReadFilePath` | download folder | The download can be read but not modified. |
| `AutoRecover`, `AutoDelete`, `NeverDelete` | `n` | No recovery prompts; GameDweller deletes the box itself. |
| `NotifyInternetAccessDenied`, `NotifyStartRunAccessDenied` | `y` | Blocked actions produce Sandboxie messages (`SBIE1307`, `SBIE1308`), collected for the report. |

Programs are started with `Start.exe /box:GD_Test_<id> /silent [/wait] [/hide_window]`.

The elevated collector of the probe reads the processes of the box and the Sandboxie
messages through `SbieDll.dll` (`SbieApi_EnumProcessEx`, `SbieApi_QueryProcess`,
`SbieApi_GetMessage`, `SbieApi_GetVersion`). The application itself never loads this DLL.

## Validation

The [`sandboxie` workflow](../.github/workflows/sandboxie.yml) installs the pinned release
on a Windows runner and runs [`crates/gd-sandbox/examples/validate.rs`](../crates/gd-sandbox/examples/validate.rs),
which creates a box with the configuration above and checks:

- writes to `C:\Windows` land in the box (`drive\C\…`) and not on the machine;
- `HKLM` writes succeed thanks to the simulated rights and land in the box hive
  (`RegHive`);
- Internet access works on the host and is blocked in the box;
- the download folder is readable and cannot be modified from the box;
- `Start.exe /listpids`, the SbieDll process functions and `/terminate` work;
- the box content and configuration are removed.

The simulated administrator rights, the integrity level and the messages are reported for
information. The workflow runs on every change of `gd-sandbox` or of the pinned release
and can be started manually.

## Limits

These are stated in the interface and in every test report:

- Sandboxie is not a virtual machine: it relies on a kernel driver and user-mode
  interceptions on the real machine. A flaw in Sandboxie or in Windows would allow
  escaping the box.
- Sandboxie is detectable (`SbieDll.dll` is injected): advanced malware may stay inactive
  during a test, delay its action or only act after several launches.
