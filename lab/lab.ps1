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


New-Box 'LabDelV1' ($strict + @('UseFileDeleteV2=n'))
Title 'enable WFP'; Wfp $true

function Run-App($label, $exe, $appArgs, $image, $logRel, $boxes, $times) {
  foreach ($name in $boxes) {
    foreach ($i in 1..$times) {
      $log = BoxFile $name $logRel; Remove-Item $log -ErrorAction SilentlyContinue
      $t = Get-Date
      & $start "/box:$name" /silent $exe @appArgs | Out-Null
      Start-Sleep 11
      $boxPids = @(& $start "/box:$name" /listpids | Select-Object -Skip 1 | ForEach-Object { "$_".Trim() } | Where-Object { $_ -match '^\d+$' })
      $procs = @($boxPids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue } | Where-Object ProcessName -eq $image)
      $main = $procs | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
      $last = ''; $web = ''
      if (Test-Path $log) { $l = @(Get-Content $log); $last = $l | Select-Object -Last 1; $web = ($l | Where-Object { $_ -match 'fetch|webgl|error' }) -join ' ; ' }
      Write-Output "$label | $name #$i | $($procs.Count) processes | window '$($main.MainWindowTitle)' responding=$($main.Responding) | $last | $web"
      if ($procs.Count -eq 0) {
        Get-WinEvent -FilterHashtable @{ LogName = 'Application'; StartTime = $t } -ErrorAction SilentlyContinue | Where-Object ProviderName -match 'Error|Hang' | Select-Object -First 1 | ForEach-Object { Write-Output "   event: $(($_.Message -replace '\s+',' ').Substring(0,300))" }
      }
      & $start "/box:$name" /terminate | Out-Null; Start-Sleep 3
    }
  }
}


Title 'AFD events with an address'
(Get-WinEvent -ListProvider Microsoft-Windows-Winsock-AFD).Events | Where-Object { $_.Description -match 'Addr' } | ForEach-Object { Write-Output "$($_.Id) v$($_.Version) kw $(($_.Keywords | ForEach-Object Name) -join ',') $(($_.Description -replace '\s+',' '))" }
(Get-WinEvent -ListProvider Microsoft-Windows-Winsock-AFD).Events | Where-Object { $_.Id -in 1007,1018 } | ForEach-Object { Write-Output ($_.Template -replace '\s+',' ') }

Title 'unusual values of the setting'
Write-Output "query absent: [$(& $ini query GlobalSettings NetworkEnableWFPx)] exit $LASTEXITCODE"
Write-Output "query present: [$(& $ini query GlobalSettings NetworkEnableWFP)] exit $LASTEXITCODE"

Title 'DNS client event with the DNS closed'
logman create trace 'lab-dns' -p Microsoft-Windows-DNS-Client 0xffffffffffffffff 0xff -o "$work\lab-dns.etl" -ets | Out-Null
Net-Test 'LabDns' 'DNS closed' | Select-String dns
logman stop 'lab-dns' -ets | Out-Null
Get-WinEvent -Path (Get-ChildItem "$work\lab-dns*.etl").FullName -Oldest -ErrorAction SilentlyContinue | Where-Object Id -eq 3006 | Where-Object Message -match 'example' | Select-Object -First 4 | ForEach-Object { Write-Output "3006 pid $($_.ProcessId) $(($_.Message -replace '\s+',' ').Substring(0,120))" }

Title 'NW.js 0.94 in an open box and outside'
$v = 'v0.94.0'; $zip = "$work\nw-$v.zip"
Invoke-WebRequest -UseBasicParsing "https://dl.nwjs.io/$v/nwjs-$v-win-x64.zip" -OutFile $zip; Expand-Archive $zip "$work\nw-$v"
$dir = (Get-ChildItem "$work\nw-$v" -Directory | Select-Object -First 1).FullName
Copy-Item "$here\nw\*" $dir -Force; Rename-Item "$dir\nw.exe" 'Game.exe'
Run-App "nw $v" "$dir\Game.exe" @() 'Game' 'lab\nw.log' @('LabOpen') 5
Run-App "nw $v crashpad off" "$dir\Game.exe" @('--disable-crashpad-for-testing','--disable-breakpad') 'Game' 'lab\nw.log' @('LabOpen') 5
foreach ($i in 1..3) { $p = Start-Process "$dir\Game.exe" -PassThru; Start-Sleep 7; Write-Output "outside #$i exited=$($p.HasExited) processes=$(@(Get-Process Game -ErrorAction SilentlyContinue).Count)"; Get-Process Game -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 2 }

Title "Ren'Py"
Invoke-WebRequest -UseBasicParsing 'https://www.renpy.org/dl/8.3.4/renpy-8.3.4-sdk.zip' -OutFile "$work\renpy.zip"; Expand-Archive "$work\renpy.zip" "$work\renpy"
$rp = (Get-ChildItem "$work\renpy" -Directory | Select-Object -First 1).FullName
Run-App 'renpy 8.3.4' "$rp\renpy.exe" @("$rp\the_question") 'renpy' 'none' @('LabStrict','LabDns') 2
Get-ChildItem "$work\boxes" -Recurse -Include log.txt,traceback.txt,errors.txt -ErrorAction SilentlyContinue | Select-Object -First 4 | ForEach-Object { Write-Output $_.FullName; Get-Content $_.FullName | Select-Object -Last 6 }

Title 'Electron portable (electron-builder)'
$ep = "$work\portable"; Copy-Item "$here\electron" $ep -Recurse
@'
{ "name": "gd-lab-electron", "version": "1.0.0", "description": "lab", "author": "lab", "main": "main.js", "devDependencies": { "electron": "33.2.1", "electron-builder": "25.1.8" }, "build": { "appId": "gd.lab", "productName": "Lab Portable", "win": { "target": "portable" } } }
'@ | Set-Content "$ep\package.json"
Push-Location $ep; npm install --no-audit --no-fund 2>&1 | Select-Object -Last 2; $env:CSC_IDENTITY_AUTO_DISCOVERY='false'; npx electron-builder --win portable 2>&1 | Select-Object -Last 3; Pop-Location
$exe = (Get-ChildItem "$ep\dist" -Filter '*.exe' | Select-Object -First 1).FullName
Write-Output "built $exe"
if ($exe) {
  & $start /box:LabDns /silent $exe | Out-Null; Start-Sleep 18
  & $start /box:LabDns /listpids | Select-Object -Skip 1 | ForEach-Object { "$_".Trim() } | Where-Object { $_ -match '^\d+$' } | ForEach-Object { Get-CimInstance Win32_Process -Filter "ProcessId=$_" } | ForEach-Object { Write-Output "$($_.ProcessId) parent $($_.ParentProcessId) $($_.CommandLine)" }
  Get-Content (BoxFile 'LabDns' 'lab\el.log') -ErrorAction SilentlyContinue | Select-Object -Last 1
  & $start /box:LabDns /terminate | Out-Null
}
Title 'end'
Wfp $false
