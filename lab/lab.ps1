$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
function Title($t) { Write-Output ''; Write-Output "=== $t" }
$setup = $env:SANDBOXIE_SETUP; $e2e = './target/debug/examples/e2e.exe'; $probe = 'target/debug/gd-probe.exe'
function Run($name, $program, $scenario) {
  Title $name
  & $e2e $setup scripts/sandboxie.json $probe $program --scenario $scenario 2>&1 | Out-String -Stream | Select-String -Pattern '^(verdict|detection|errors|processes|probe exited|\| |Error)', 'cause|outcome|Message|lacking|title|text:' | ForEach-Object { $_.Line.Substring(0, [Math]::Min(1500, $_.Line.Length)) }
}
$zip = "$env:RUNNER_TEMP\nwjs.zip"
curl.exe -sSL -o $zip https://dl.nwjs.io/v0.29.0/nwjs-v0.29.0-win-x64.zip
Expand-Archive $zip "$env:RUNNER_TEMP\nwjs"
$game = "$env:RUNNER_TEMP\nwjs\nwjs-v0.29.0-win-x64"
Copy-Item crates/gd-probe/examples/nwjs/* $game -Recurse
Rename-Item "$game\nw.exe" Game.exe
Run 'NW.js, strict' $game 'nwjs-strict'
Run 'NW.js, filter' $game 'nwjs-filter'
Run 'DirectX missing' 'target/debug/examples/directx_game.exe' 'directx'
Run 'message of Unreal' 'target/debug/examples/window_game.exe' 'message'

Title 'Electron portable'
$ep = "$env:RUNNER_TEMP\portable"; Copy-Item lab\electron $ep -Recurse
@'
{ "name": "gd-lab-electron", "version": "1.0.0", "description": "lab", "author": "lab", "main": "main.js", "devDependencies": { "electron": "33.2.1", "electron-builder": "25.1.8" }, "build": { "appId": "gd.lab", "productName": "Lab Portable", "win": { "target": "portable" } } }
'@ | Set-Content "$ep\package.json"
Push-Location $ep; npm install --no-audit --no-fund 2>&1 | Select-Object -Last 1; $env:CSC_IDENTITY_AUTO_DISCOVERY = 'false'; npx electron-builder --win portable 2>&1 | Select-Object -Last 2; Pop-Location
$portable = "$env:RUNNER_TEMP\portable-game"; New-Item -ItemType Directory $portable | Out-Null
Copy-Item (Get-ChildItem "$ep\dist" -Filter '*.exe' | Select-Object -First 1).FullName "$portable\Game.exe"
Run 'Electron portable, strict' $portable 'nwjs-strict'
Run 'Electron portable, filter' $portable 'nwjs-filter'

Title 'DirectX installed by the application'
$env:TAURI_CONFIG = '{"build":{"frontendDist":"../lab"}}'
cargo test --locked -p gamedweller --lib prerequisites -- --ignored --nocapture 2>&1 | Select-Object -Last 40
Test-Path "$env:SystemRoot\System32\d3dx9_43.dll"
Run 'DirectX installed' 'target/debug/examples/directx_game.exe' 'directx'
