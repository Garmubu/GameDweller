$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
function Title($t) { Write-Output ''; Write-Output "=== $t" }
$repo = (Get-Location).Path
$exe = "$env:RUNNER_TEMP\dxwebsetup.exe"
curl.exe -sSL -o $exe https://download.microsoft.com/download/1/7/1/1718CCC4-6315-4D8E-9543-8E28A4E18C4C/dxwebsetup.exe
$log = "$env:SystemRoot\Logs\DirectX.log"
$script:size = 0
function Log($n) { $l = @(Get-Content $log -ErrorAction SilentlyContinue); $l | Select-Object -Skip $script:size | Where-Object { $_ -match 'InitInstall|Component|returns|DownloadDX|failed|error' -or $n -gt 100 } | Select-Object -First $n; $script:size = $l.Count }
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class Shell {
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] public struct INFO { public int cbSize; public uint fMask; public IntPtr hwnd; public string lpVerb; public string lpFile; public string lpParameters; public string lpDirectory; public int nShow; public IntPtr hInstApp; public IntPtr lpIDList; public string lpClass; public IntPtr hkeyClass; public uint dwHotKey; public IntPtr hIcon; public IntPtr hProcess; }
  [DllImport("shell32", CharSet=CharSet.Unicode, SetLastError=true)] static extern bool ShellExecuteExW(ref INFO i);
  [DllImport("kernel32")] static extern uint WaitForSingleObject(IntPtr h, uint ms); [DllImport("kernel32")] static extern bool GetExitCodeProcess(IntPtr h, out uint c);
  public static string Run(string f, string a, int show, string dir) { var i = new INFO(); i.cbSize = Marshal.SizeOf(i); i.fMask = 0x540; i.lpVerb = "runas"; i.lpFile = f; i.lpParameters = a; i.nShow = show; i.lpDirectory = dir; if (!ShellExecuteExW(ref i)) return "error " + Marshal.GetLastWin32Error(); var w = WaitForSingleObject(i.hProcess, 300000); uint c; GetExitCodeProcess(i.hProcess, out c); return "wait " + w + " code " + (int)c; }
}
"@
$env:TAURI_CONFIG = '{"build":{"frontendDist":"../lab"}}'
cargo test --locked -p gamedweller --lib --no-run 2>&1 | Select-Object -Last 1
$test = (Get-ChildItem target\debug\deps\gamedweller_lib-*.exe | Sort-Object LastWriteTime | Select-Object -Last 1).FullName
Write-Output "test $test cwd $repo temp $env:TEMP"
function App($t, $cwd) { Title $t; Push-Location $cwd; & $test prerequisites --ignored --nocapture 2>&1 | Select-String 'CommandError|test result' | ForEach-Object { $_.Line }; Pop-Location; Log 12 }
App 'application, without cargo, root' $repo
App 'application, without cargo, src-tauri' "$repo\src-tauri"
$t = "$env:TEMP\gd-x\real"; New-Item -ItemType Directory -Force $t | Out-Null; Copy-Item $exe $t
Title 'shell, folder of the temporary files'; [Shell]::Run("$t\dxwebsetup.exe", '/Q', 0, $null); Log 12
Title 'shell, no folder'; [Shell]::Run($exe, '/Q', 0, $null); Log 400
Title 'shell, src-tauri'; [Shell]::Run($exe, '/Q', 0, "$repo\src-tauri"); Log 12
App 'application again' $repo
