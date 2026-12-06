# Security rules

GameDweller never claims that a download is safe. Its checks look for known signs of
malicious behaviour; the best outcome is that *nothing suspicious was detected*.

## Verdicts

| Verdict | Condition |
|---|---|
| 🔴 Malicious behaviour detected | at least one **critical** detection |
| 🟠 Suspicious behaviour | **high** or **medium** detections |
| ⚪ Nothing suspicious detected during the test | only **info** detections, or none |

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
  are excluded from the transfer (priority 0); a lone password-protected archive with a
  "password" text file and releases without installer or game data are flagged.

## Static analysis (after the download)

Authenticode signature (`WinVerifyTrust`), PE analysis (known packer sections, abnormal
entropy of executable code), programs disguised as documents, tiny or truncated content,
password-protected archives, Microsoft Defender scan when it is the active antivirus.
Rule identifiers: `disguised_executable`, `tiny_release`, `size_mismatch`,
`encrypted_archive`, `packed_executable`, `high_entropy_code`, `signature_tampered`,
`signature_revoked`, `signature_expired`, `signature_untrusted`, `unsigned_executable`
(info), `defender_threat` (critical).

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

### Network

| Rule | Severity | Source | Description |
|---|---|---|---|
| `dns_query` | medium | DNS query (ETW) | DNS resolution attempt (Internet access blocked during the test) |
| `network_connection` | medium | network connection (ETW) | Network connection attempt (blocked during the test) |
| `internet_blocked` | medium | Sandboxie message | Internet access blocked by Sandboxie |

### Injection

| Rule | Severity | Source | Description |
|---|---|---|---|
| `process_injection` | high | process access (ETW) | Process outside of the box opened with write or thread creation rights |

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
