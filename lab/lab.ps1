$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
function Title($t) { Write-Output ''; Write-Output "=== $t" }
$log = "$env:SystemRoot\Logs\DirectX.log"
function Log($last) { $n = if (Test-Path $log) { (Get-Content $log).Count } else { 0 }; Get-Content $log -ErrorAction SilentlyContinue | Select-Object -Skip $script:size | Select-Object -Last $last; $script:size = $n }
$script:size = 0
if ($args[0] -eq 'sandboxie') { Start-Process $env:SANDBOXIE_SETUP '/S' -Wait; Get-Service SbieSvc | Out-String }
$env:TAURI_CONFIG = '{"build":{"frontendDist":"../lab"}}'
cargo test --locked -p gamedweller --lib --no-run 2>&1 | Select-Object -Last 2
foreach ($i in 1..3) {
  Title "the application, try $i"
  cargo test --locked -p gamedweller --lib prerequisites -- --ignored --nocapture 2>&1 | Select-String 'Installing|CommandError|test result' | ForEach-Object { $_.Line }
  Test-Path "$env:SystemRoot\System32\d3dx9_43.dll"
  Log 45
}
if ($args[0] -eq 'sandboxie') {
  Title 'DirectX installed'
  cargo build --locked -p gd-probe --bins --examples 2>&1 | Select-Object -Last 1
  ./target/debug/examples/e2e.exe $env:SANDBOXIE_SETUP scripts/sandboxie.json target/debug/gd-probe.exe target/debug/examples/directx_game.exe --scenario directx 2>&1 | Out-String -Stream | Select-String -Pattern '^(verdict|detection|\| |Error)', 'cause|outcome|lacking' | ForEach-Object { $_.Line.Substring(0, [Math]::Min(900, $_.Line.Length)) }
}
