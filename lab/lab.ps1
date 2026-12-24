$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
function Title($t) { Write-Output ''; Write-Output "=== $t" }
$exe = "$env:RUNNER_TEMP\dxwebsetup.exe"
curl.exe -sSL -o $exe https://download.microsoft.com/download/1/7/1/1718CCC4-6315-4D8E-9543-8E28A4E18C4C/dxwebsetup.exe
$log = "$env:SystemRoot\Logs\DirectX.log"
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class Shell {
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] public struct INFO { public int cbSize; public uint fMask; public IntPtr hwnd; public string lpVerb; public string lpFile; public string lpParameters; public string lpDirectory; public int nShow; public IntPtr hInstApp; public IntPtr lpIDList; public string lpClass; public IntPtr hkeyClass; public uint dwHotKey; public IntPtr hIcon; public IntPtr hProcess; }
  [DllImport("shell32", CharSet=CharSet.Unicode, SetLastError=true)] static extern bool ShellExecuteExW(ref INFO i);
  [DllImport("kernel32")] static extern uint WaitForSingleObject(IntPtr h, uint ms); [DllImport("kernel32")] static extern bool GetExitCodeProcess(IntPtr h, out uint c);
  public static string Run(string f, string a, int show, string dir) { var i = new INFO(); i.cbSize = Marshal.SizeOf(i); i.fMask = 0x540; i.lpVerb = "runas"; i.lpFile = f; i.lpParameters = a; i.nShow = show; i.lpDirectory = dir; if (!ShellExecuteExW(ref i)) return "error " + Marshal.GetLastWin32Error(); var w = WaitForSingleObject(i.hProcess, 300000); uint c; GetExitCodeProcess(i.hProcess, out c); return "wait " + w + " code " + (int)c; }
}
"@
function Try-Run($name, $show, $hold, $dir) {
  Title $name
  $size = if (Test-Path $log) { (Get-Content $log).Count } else { 0 }
  $held = if ($hold) { [System.IO.File]::Open($exe, 'Open', 'Read', 'Read') }
  $t = Get-Date
  Write-Output "$([Shell]::Run($exe, '/Q', $show, $dir)) in $([int]((Get-Date) - $t).TotalSeconds) s"
  if ($held) { $held.Close() }
  Write-Output "present: $(Test-Path "$env:SystemRoot\System32\d3dx9_43.dll") $(Test-Path "$env:SystemRoot\SysWOW64\d3dx9_43.dll")"
  Get-Content $log -ErrorAction SilentlyContinue | Select-Object -Skip $size | Select-Object -Last 14
}
Try-Run 'hidden, held' 0 $true $null
Try-Run 'hidden, free' 0 $false $null
Try-Run 'visible, held' 1 $true $null
Try-Run 'hidden again, held' 0 $true $null
