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

Title 'NW.js'
foreach ($v in 'v0.12.3','v0.29.0','v0.44.5','v0.94.0') {
  $zip = "$work\nw-$v.zip"
  try { Invoke-WebRequest -UseBasicParsing "https://dl.nwjs.io/$v/nwjs-$v-win-x64.zip" -OutFile $zip; Expand-Archive $zip "$work\nw-$v" } catch { Write-Output "$v $($_.Exception.Message)"; continue }
  $dir = (Get-ChildItem "$work\nw-$v" -Directory | Select-Object -First 1).FullName
  Copy-Item "$here\nw\*" $dir -Force; Rename-Item "$dir\nw.exe" 'Game.exe'
  Run-App "nw $v" "$dir\Game.exe" @() 'Game' 'lab\nw.log' @('LabStrict','LabDelV1','LabDns') 3
}

Title 'exit code of NW.js 0.29.0 in the strict box'
$exe = (Get-ChildItem "$work\nw-v0.29.0" -Recurse -Filter Game.exe | Select-Object -First 1).FullName
$sw = [Diagnostics.Stopwatch]::StartNew()
$p = Start-Process $start -ArgumentList "/box:LabStrict /silent /wait `"$exe`"" -PassThru
if ($p.WaitForExit(15000)) { Write-Output "exit $('0x{0:X8}' -f $p.ExitCode) after $($sw.ElapsedMilliseconds) ms" } else { Write-Output 'still running after 15 s' }
& $start /box:LabStrict /terminate | Out-Null; Start-Sleep 3
$p = Start-Process $start -ArgumentList "/box:LabStrict /silent /wait `"$exe`" --enable-logging --v=0 --user-data-dir=C:\lab\ud" -PassThru; $null = $p.WaitForExit(12000)
& $start /box:LabStrict /terminate | Out-Null
Get-ChildItem "$work\boxes\LabStrict" -Recurse -Filter 'chrome_debug.log' -ErrorAction SilentlyContinue | ForEach-Object { Get-Content $_.FullName | Select-Object -Last 8 }
Get-ChildItem "$work\boxes\LabStrict" -Recurse -Filter 'debug.log' -ErrorAction SilentlyContinue | ForEach-Object { Write-Output $_.FullName; Get-Content $_.FullName | Select-Object -Last 8 }

Title 'Electron'
foreach ($v in 'v4.2.12','v11.5.0','v22.3.27','v33.2.1') {
  $zip = "$work\el-$v.zip"; $dir = "$work\el-$v"
  try { Invoke-WebRequest -UseBasicParsing "https://github.com/electron/electron/releases/download/$v/electron-$v-win32-x64.zip" -OutFile $zip; Expand-Archive $zip $dir } catch { Write-Output "$v $($_.Exception.Message)"; continue }
  New-Item -ItemType Directory "$dir\resources\app" -Force | Out-Null
  Copy-Item "$here\electron\*" "$dir\resources\app" -Force; Rename-Item "$dir\electron.exe" 'Game.exe'
  Run-App "electron $v" "$dir\Game.exe" @() 'Game' 'lab\el.log' @('LabStrict','LabDns') 2
}

Title "Ren'Py"
try {
  Invoke-WebRequest -UseBasicParsing 'https://www.renpy.org/dl/8.3.4/renpy-8.3.4-sdk.zip' -OutFile "$work\renpy.zip"; Expand-Archive "$work\renpy.zip" "$work\renpy"
  $rp = (Get-ChildItem "$work\renpy" -Directory | Select-Object -First 1).FullName
  Run-App "renpy 8.3.4" "$rp\renpy.exe" @('the_question') 'renpy' 'none' @('LabStrict','LabDns') 2
  Get-ChildItem "$work\boxes\Lab*" -Recurse -Include log.txt,traceback.txt,errors.txt -ErrorAction SilentlyContinue | Select-Object -First 3 | ForEach-Object { Write-Output $_.FullName; Get-Content $_.FullName | Select-Object -Last 5 }
} catch { Write-Output $_.Exception.Message }

Title 'Godot'
try {
  Invoke-WebRequest -UseBasicParsing 'https://github.com/godotengine/godot/releases/download/4.3-stable/Godot_v4.3-stable_win64.exe.zip' -OutFile "$work\godot.zip"; Expand-Archive "$work\godot.zip" "$work\godot"
  $gd = (Get-ChildItem "$work\godot" -Filter 'Godot*win64.exe').FullName
  Run-App "godot 4.3 editor" $gd @('--rendering-driver','opengl3') ([IO.Path]::GetFileNameWithoutExtension($gd)) 'none' @('LabStrict','LabDns') 2
} catch { Write-Output $_.Exception.Message }

Title 'addresses of NW.js and Electron with the filter'
$n = 'lab-afd'; logman create trace $n -p Microsoft-Windows-Winsock-AFD 0xffffffffffffffff 0xff -o "$work\$n.etl" -ets | Out-Null
foreach ($app in "$work\nw-v0.44.5","$work\nw-v0.94.0","$work\el-v33.2.1") {
  $exe = (Get-ChildItem $app -Recurse -Filter Game.exe | Select-Object -First 1).FullName
  Run-App "trace $(Split-Path $app -Leaf)" $exe @() 'Game' 'lab\x.log' @('LabDns') 1
}
logman stop $n -ets | Out-Null
$f = Get-ChildItem "$work\$n*.etl" | Select-Object -First 1
Get-WinEvent -Path $f.FullName -Oldest -ErrorAction SilentlyContinue | Where-Object { $_.Id -in 1007,1018,1021,1030 } | ForEach-Object { $m = $_.Message -replace '\s+',' '; if ($m -match '^(\S+): (\d).*Addr(?:ess)? (\S+), Seq') { "$($matches[1]) $($matches[2]) $($matches[3]) pid $($_.ProcessId)" } } | Group-Object | Sort-Object Count -Descending | Select-Object -First 40 | ForEach-Object { Write-Output "$($_.Count) x $($_.Name)" }
$e = Get-WinEvent -Path $f.FullName -Oldest -ErrorAction SilentlyContinue | Where-Object Id -eq 1018 | Select-Object -First 1
Write-Output ($e.ToXml().Substring(0, [Math]::Min(1500, $e.ToXml().Length)))
$e = Get-WinEvent -Path $f.FullName -Oldest -ErrorAction SilentlyContinue | Where-Object Id -eq 1007 | Select-Object -First 1
if ($e) { Write-Output ($e.ToXml().Substring(0, [Math]::Min(1500, $e.ToXml().Length))) }
Title 'end'
Wfp $false
