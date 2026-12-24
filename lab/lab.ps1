$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$work = "$env:RUNNER_TEMP\lab"; New-Item -ItemType Directory -Force $work | Out-Null
$work = (Get-Item $work).FullName
function Title($t) { Write-Output ''; Write-Output "=== $t" }

Title 'Visual C++ in the registry'
foreach ($p in 'HKLM:\SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes', 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\VisualStudio\14.0\VC\Runtimes') {
  Get-ChildItem $p -ErrorAction SilentlyContinue | ForEach-Object { $v = Get-ItemProperty $_.PSPath; Write-Output "$($_.Name) Installed=$($v.Installed) Version=$($v.Version) $($v.Major).$($v.Minor).$($v.Bld)" }
}
foreach ($d in 'System32', 'SysWOW64') { foreach ($f in 'vcruntime140.dll', 'vcruntime140_1.dll', 'msvcp140.dll', 'msvcp140_1.dll', 'msvcp140_2.dll', 'concrt140.dll', 'vccorlib140.dll', 'mfc140u.dll', 'vcomp140.dll', 'vcamp140.dll', 'msvcr120.dll', 'msvcr100.dll', 'msvcr110.dll') { $i = Get-Item "$env:SystemRoot\$d\$f" -ErrorAction SilentlyContinue; Write-Output "$d $f $($i.VersionInfo.FileVersionRaw)" } }

Title 'DirectX files'
$dx = 'd3dx9_24.dll', 'd3dx9_43.dll', 'd3dx10_43.dll', 'd3dx11_43.dll', 'd3dcompiler_43.dll', 'd3dcompiler_47.dll', 'd3dcsx_43.dll', 'xinput1_1.dll', 'xinput1_2.dll', 'xinput1_3.dll', 'xinput1_4.dll', 'xinput9_1_0.dll', 'xaudio2_7.dll', 'xaudio2_8.dll', 'xaudio2_9.dll', 'x3daudio1_7.dll', 'xapofx1_5.dll', 'xactengine3_7.dll', 'd3d9.dll', 'd3d10.dll', 'd3d11.dll', 'dsound.dll', 'openal32.dll', 'dinput8.dll', 'mfplat.dll', 'd3dx9d_43.dll'
function Dx() { foreach ($d in 'System32', 'SysWOW64') { $have = $dx | Where-Object { Test-Path "$env:SystemRoot\$d\$_" }; $miss = $dx | Where-Object { -not (Test-Path "$env:SystemRoot\$d\$_") }; Write-Output "$d present: $($have -join ' ')"; Write-Output "$d absent: $($miss -join ' ')" } }
Dx

Title 'downloads'
foreach ($u in 'https://aka.ms/vc14/vc_redist.x64.exe', 'https://aka.ms/vc14/vc_redist.x86.exe', 'https://aka.ms/vs/17/release/vc_redist.x64.exe', 'https://aka.ms/vs/17/release/vc_redist.x86.exe', 'https://download.microsoft.com/download/1/7/1/1718CCC4-6315-4D8E-9543-8E28A4E18C4C/dxwebsetup.exe', 'https://download.microsoft.com/download/8/4/A/84A35BF1-DAFE-4AE8-82AF-AD2AE20B6B14/directx_Jun2010_redist.exe') {
  $n = "$work\" + ($u -replace '^https://', '' -replace '[/:]', '_')
  try {
    curl.exe -sS -L --proto-redir '=https' -o $n -w 'http %{http_code} redirects %{num_redirects} final %{url_effective} type %{content_type}' $u; Write-Output ''
    $s = Get-AuthenticodeSignature $n; $i = (Get-Item $n)
    Write-Output "$(Split-Path $n -Leaf) size $($i.Length) version $($i.VersionInfo.FileVersion) product '$($i.VersionInfo.ProductName)' signature $($s.Status) '$($s.SignerCertificate.Subject)' issuer '$($s.SignerCertificate.Issuer)' expires $($s.SignerCertificate.NotAfter) stamp $($s.TimeStamperCertificate.Subject)"
  } catch { Write-Output "$u $($_.Exception.Message)" }
}

Title 'install Visual C++'
foreach ($n in 'aka.ms_vc14_vc_redist.x64.exe', 'aka.ms_vc14_vc_redist.x86.exe') {
  $t = Get-Date; $p = Start-Process "$work\$n" '/install /quiet /norestart' -Wait -PassThru; Write-Output "$n exit $($p.ExitCode) in $([int]((Get-Date) - $t).TotalSeconds) s"
}
foreach ($a in 'x64', 'x86') { $v = Get-ItemProperty "HKLM:\SOFTWARE\WOW6432Node\Microsoft\VisualStudio\14.0\VC\Runtimes\$a" -ErrorAction SilentlyContinue; $w = Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\$a" -ErrorAction SilentlyContinue; Write-Output "$a wow $($v.Version) native $($w.Version)" }

Title 'install DirectX (web)'
$t = Get-Date
$p = Start-Process (Get-ChildItem $work -Filter '*dxwebsetup.exe').FullName '/Q' -PassThru
foreach ($i in 1..60) { Start-Sleep 5; if ($p.HasExited) { break }; if ($i % 6 -eq 0) { Write-Output "still running: $((Get-Process | Where-Object { $_.ProcessName -match 'dxw|dxsetup' } | ForEach-Object { "$($_.ProcessName) '$($_.MainWindowTitle)'" }) -join ', ')" } }
Write-Output "exited=$($p.HasExited) exit $($p.ExitCode) in $([int]((Get-Date) - $t).TotalSeconds) s"
Get-Content "$env:SystemRoot\Logs\DirectX.log" -ErrorAction SilentlyContinue | Select-Object -Last 5
Dx
if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }

Title 'install DirectX (complete package)'
$pack = (Get-ChildItem $work -Filter '*Jun2010*').FullName; $dir = "$work\dx"
$p = Start-Process $pack "/Q /C /T:`"$dir`"" -Wait -PassThru; Write-Output "extraction exit $($p.ExitCode) files $((Get-ChildItem $dir -ErrorAction SilentlyContinue).Count)"
$s = Get-AuthenticodeSignature "$dir\DXSETUP.exe"; Write-Output "DXSETUP $($s.Status) $($s.SignerCertificate.Subject)"
$t = Get-Date; $p = Start-Process "$dir\DXSETUP.exe" '/silent' -Wait -PassThru; Write-Output "exit $($p.ExitCode) in $([int]((Get-Date) - $t).TotalSeconds) s"
Dx

Title 'a program whose DLL is missing'
Set-Content "$work\missing.rs" '#[link(name = "msvcp140_gd", kind = "raw-dylib")] unsafe extern "C" { fn gd_absent(); } fn main() { unsafe { gd_absent() } }'
rustc --edition 2024 "$work\missing.rs" -o "$work\missing.exe"
Set-Content "$work\launch.rs" @'
use std::os::windows::io::AsRawHandle;
#[link(name = "kernel32")] unsafe extern "system" { fn SetErrorMode(mode: u32) -> u32; }
#[link(name = "user32")] unsafe extern "system" {
  fn EnumWindows(f: unsafe extern "system" fn(isize, isize) -> i32, p: isize) -> i32;
  fn GetWindowThreadProcessId(w: isize, pid: *mut u32) -> u32; fn GetWindowTextW(w: isize, b: *mut u16, n: i32) -> i32; fn IsWindowVisible(w: isize) -> i32; fn GetClassNameW(w: isize, b: *mut u16, n: i32) -> i32; }
unsafe extern "system" fn each(w: isize, _: isize) -> i32 { unsafe { if IsWindowVisible(w) != 0 { let mut pid = 0; GetWindowThreadProcessId(w, &mut pid); let mut b = [0u16; 200]; let n = GetWindowTextW(w, b.as_mut_ptr(), 200); let mut c = [0u16; 200]; let m = GetClassNameW(w, c.as_mut_ptr(), 200); let t = String::from_utf16_lossy(&b[..n as usize]); if !t.is_empty() { println!("  window pid {pid} class {} title {t}", String::from_utf16_lossy(&c[..m as usize])); } } } 1 }
fn main() {
  let mode: u32 = std::env::args().nth(2).unwrap().parse().unwrap();
  unsafe { SetErrorMode(mode) };
  let mut child = std::process::Command::new(std::env::args().nth(1).unwrap()).spawn().unwrap();
  let _ = child.as_raw_handle();
  std::thread::sleep(std::time::Duration::from_secs(4));
  println!("mode {mode} pid {} status {:?}", child.id(), child.try_wait());
  unsafe { EnumWindows(each, 0) };
  let _ = child.kill();
}
'@
rustc --edition 2024 "$work\launch.rs" -o "$work\launch.exe"
& "$work\launch.exe" "$work\missing.exe" 0
& "$work\launch.exe" "$work\missing.exe" 1
Get-WinEvent -LogName System -MaxEvents 5 -ErrorAction SilentlyContinue | Where-Object Id -eq 26 | ForEach-Object { Write-Output "event 26: $($_.Message)" }
