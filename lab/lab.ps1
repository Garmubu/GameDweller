$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$work = "$env:RUNNER_TEMP\lab"; New-Item -ItemType Directory -Force $work | Out-Null
$work = (Get-Item $work).FullName
$here = $PSScriptRoot
function Title($t) { Write-Output ''; Write-Output "=== $t" }

Title 'Sandboxie 5.74.2'
$setup = "$work\Sandboxie-Classic-x64-v5.74.2.exe"
Invoke-WebRequest -UseBasicParsing 'https://github.com/sandboxie-plus/Sandboxie/releases/download/v1.19.2/Sandboxie-Classic-x64-v5.74.2.exe' -OutFile $setup
Write-Output "size $((Get-Item $setup).Length) sha256 $((Get-FileHash -Algorithm SHA256 $setup).Hash.ToLower())"
$sig = Get-AuthenticodeSignature $setup
Write-Output "signature $($sig.Status) $($sig.SignerCertificate.Subject)"
try {
  $rel = Invoke-RestMethod -UseBasicParsing 'https://api.github.com/repos/sandboxie-plus/Sandboxie/releases/tags/v1.19.2'
  $rel.assets | Where-Object name -like '*Classic-x64*' | ForEach-Object { Write-Output "api $($_.name) $($_.size) $($_.digest)" }
} catch { Write-Output "api $($_.Exception.Message)" }
Start-Process $setup '/S' -Wait
$root = 'C:\Program Files\Sandboxie'
Get-Service SbieSvc | Format-List Name, Status | Out-String | Write-Output
$ini = "$root\SbieIni.exe"; $start = "$root\Start.exe"

Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class Sbie {
  [DllImport("kernel32", CharSet=CharSet.Unicode, SetLastError=true)] static extern IntPtr LoadLibraryExW(string p, IntPtr h, uint f);
  [DllImport("kernel32", CharSet=CharSet.Ansi)] static extern IntPtr GetProcAddress(IntPtr h, string n);
  [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int Reload(uint session, uint flags);
  [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int Query(uint cls, ref uint data, uint size);
  static IntPtr m;
  public static void Load(string root) { m = LoadLibraryExW(root + "\\SbieDll.dll", IntPtr.Zero, 8); if (m == IntPtr.Zero) throw new Exception("load " + Marshal.GetLastWin32Error()); }
  public static string ReloadConf(uint flags) { var p = GetProcAddress(m, "SbieApi_ReloadConf"); if (p == IntPtr.Zero) return "missing"; return "0x" + ((Reload)Marshal.GetDelegateForFunctionPointer(p, typeof(Reload)))(0xFFFFFFFF, flags).ToString("X8"); }
  public static string Flags() { var p = GetProcAddress(m, "SbieApi_QueryDrvInfo"); if (p == IntPtr.Zero) return "missing"; uint d = 0; int s = ((Query)Marshal.GetDelegateForFunctionPointer(p, typeof(Query)))(0, ref d, 4); return "status 0x" + s.ToString("X8") + " flags 0x" + d.ToString("X8") + " wfp=" + ((d & 1) != 0); }
}
"@
[Sbie]::Load($root)
Write-Output "driver state at start: $([Sbie]::Flags())"

$common = @('Enabled=y','ConfigLevel=10',"FileRootPath=$work\boxes\%SANDBOX%",'FakeAdminRights=y','DropAdminRights=y','BlockNetworkFiles=y','AutoRecover=n','AutoDelete=n','NeverDelete=n','NotifyInternetAccessDenied=y','NotifyStartRunAccessDenied=y','IpcTrace=D','Template=OpenBluetooth','Template=qWave')
function New-Box($name, $extra) {
  & $ini set $name '*' '' | Out-Null
  $seen = @{}
  foreach ($line in $common + $extra) {
    $k, $v = $line -split '=', 2
    $op = if ($seen[$k]) { 'append' } else { 'set' }
    & $ini $op $name $k $v | Out-Null
    $seen[$k] = $true
  }
}
function BoxFile($name, $path) { "$work\boxes\$name\drive\C\$path" }
function Net-Test($name, $label) {
  Title "network $label"
  $out = BoxFile $name 'lab\net.txt'
  foreach ($try in 1..4) {
    Remove-Item $out -ErrorAction SilentlyContinue
    & $start "/box:$name" /silent /hide_window /wait "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "$here\net.ps1" -Out 'C:\lab\net.txt' | Out-Null
    if (Test-Path $out) { break }
    Write-Output "retry $try (exit $LASTEXITCODE)"; Start-Sleep 4
  }
  if (Test-Path $out) { Get-Content $out } else { Write-Output 'no result' }
}
function Wfp($on) {
  if ($on) { & $ini set GlobalSettings NetworkEnableWFP y | Out-Null } else { & $ini set GlobalSettings NetworkEnableWFP '' | Out-Null }
  Write-Output "after the setting: $([Sbie]::Flags())"
  Write-Output "reload with reconfigure: $([Sbie]::ReloadConf(1))"
  Start-Sleep 1
  Write-Output "after the reload: $([Sbie]::Flags())"
}
$strict = @('ClosedFilePath=InternetAccessDevices','AllowNetworkAccess=n')
$filter = @('AllowNetworkAccess=n')
$filterDns = @('AllowNetworkAccess=n','ClosedIpcPath=\RPC Control\DNSResolver')
New-Box 'LabOpen' @(); New-Box 'LabStrict' $strict; New-Box 'LabFilter' $filter; New-Box 'LabDns' $filterDns

Net-Test 'LabStrict' 'strict'
Net-Test 'LabFilter' 'filter setting while WFP is off'
Title 'enable WFP'; Wfp $true
Net-Test 'LabFilter' 'filter, WFP on'
Net-Test 'LabDns' 'filter, WFP on, DNS closed'
Net-Test 'LabOpen' 'no blocking, WFP on'

Title 'NW.js'
foreach ($v in 'v0.29.4','v0.44.5','v0.94.0') {
  $zip = "$work\nw-$v.zip"
  try { Invoke-WebRequest -UseBasicParsing "https://dl.nwjs.io/$v/nwjs-$v-win-x64.zip" -OutFile $zip; Expand-Archive $zip "$work\nw-$v" } catch { Write-Output "$v $($_.Exception.Message)"; continue }
  $dir = (Get-ChildItem "$work\nw-$v" -Directory | Select-Object -First 1).FullName
  Copy-Item "$here\nw\*" $dir -Force
  Rename-Item "$dir\nw.exe" 'Game.exe'
  foreach ($name in 'LabOpen','LabStrict','LabFilter','LabDns') {
    $log = BoxFile $name 'lab\nw.log'; Remove-Item $log -ErrorAction SilentlyContinue
    & $start "/box:$name" /silent "$dir\Game.exe" | Out-Null
    Start-Sleep 20
    $pids = (& $start "/box:$name" /listpids) | Select-Object -Skip 1 | Where-Object { $_ -match '^\d+$' }
    $procs = @($pids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue } | Where-Object ProcessName -eq 'Game')
    $main = $procs | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
    Write-Output "--- $v $name : $($procs.Count) processes, window '$($main.MainWindowTitle)', responding $($main.Responding)"
    if (Test-Path $log) { $l = Get-Content $log; $l | Where-Object { $_ -notmatch ' tick ' }; $l | Where-Object { $_ -match ' tick ' } | Select-Object -Last 1 } else { Write-Output 'no log' }
    & $start "/box:$name" /terminate | Out-Null; Start-Sleep 4
  }
}

Title 'WFP turned off while a program of the box runs'
$probe = "$work\loop.ps1"
@'
New-Item -ItemType Directory -Force C:\lab | Out-Null
1..14 | ForEach-Object { $s = New-Object System.Net.Sockets.TcpClient; try { $a = $s.BeginConnect('1.1.1.1', 443, $null, $null); if ($a.AsyncWaitHandle.WaitOne(1500)) { $s.EndConnect($a); $r = 'connected' } else { $r = 'timeout' } } catch { $e = $_.Exception; while ($e.InnerException) { $e = $e.InnerException }; $r = $e.Message }; $s.Close(); Add-Content C:\lab\loop.txt "$(Get-Date -Format HH:mm:ss) $r"; Start-Sleep 1 }
'@ | Set-Content $probe
& $start "/box:LabFilter" /silent /hide_window "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File $probe | Out-Null
Start-Sleep 9; Write-Output "$(Get-Date -Format HH:mm:ss) off"; Wfp $false; Start-Sleep 5; Write-Output "$(Get-Date -Format HH:mm:ss) on"; Wfp $true; Start-Sleep 12
Get-Content (BoxFile 'LabFilter' 'lab\loop.txt') -ErrorAction SilentlyContinue

Title 'ETW of a blocked connection'
foreach ($p in 'Microsoft-Windows-Winsock-AFD','Microsoft-Windows-TCPIP') {
  $n = "lab-$($p.Split('-')[-1])"; $etl = "$work\$n.etl"
  logman create trace $n -p $p 0xffffffffffffffff 0xff -o $etl -ets | Select-Object -Last 1
  Net-Test 'LabFilter' "filter with $p" | Select-Object -Last 3
  logman stop $n -ets | Select-Object -Last 1
  $file = Get-ChildItem "$work\$n*.etl" | Select-Object -First 1
  if ($file) {
    $ev = Get-WinEvent -Path $file.FullName -Oldest -ErrorAction SilentlyContinue | Where-Object { $_.Message -match '192\.0\.2\.1|C0000201|1\.1\.1\.1' -or ($_.Properties | Where-Object { "$($_.Value)" -match '192\.0\.2\.1' }) }
    $ev | Group-Object Id | ForEach-Object { $e = $_.Group[0]; Write-Output "id $($_.Name) x$($_.Count) pid $($e.ProcessId) : $(($e.Message -replace '\s+',' ').Substring(0, [Math]::Min(260, ($e.Message -replace '\s+',' ').Length)))" }
  }
}
(Get-WinEvent -ListProvider Microsoft-Windows-Winsock-AFD).Events | Where-Object { $_.Description -match 'onnect|address' } | Select-Object -First 14 | ForEach-Object { Write-Output "$($_.Id) v$($_.Version) $(($_.Description -replace '\s+',' '))" }
Title 'end'
Wfp $false
