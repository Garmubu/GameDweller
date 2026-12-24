param([string]$Out)
$ErrorActionPreference = 'Continue'
$lines = [System.Collections.Generic.List[string]]::new()
function Try-It($name, $code) {
  $w = [Diagnostics.Stopwatch]::StartNew()
  try { $r = & $code; $t = "OK $r" } catch {
    $e = $_.Exception; while ($e.InnerException) { $e = $e.InnerException }
    $c = if ($e -is [System.Net.Sockets.SocketException]) { "socket $($e.ErrorCode)" } else { $e.GetType().Name }
    $t = "ERR $c $($e.Message)"
  }
  $lines.Add("$name | $($w.ElapsedMilliseconds) ms | $t")
}
function Tcp($ip, $port) {
  $s = New-Object System.Net.Sockets.Socket ([System.Net.Sockets.AddressFamily]::InterNetwork), ([System.Net.Sockets.SocketType]::Stream), ([System.Net.Sockets.ProtocolType]::Tcp)
  $a = $s.BeginConnect($ip, $port, $null, $null)
  if (-not $a.AsyncWaitHandle.WaitOne(8000)) { $s.Close(); return 'timeout 8 s' }
  $s.EndConnect($a); $s.Close(); 'connected'
}
Try-It 'socket' { $s = New-Object System.Net.Sockets.Socket ([System.Net.Sockets.AddressFamily]::InterNetwork), ([System.Net.Sockets.SocketType]::Stream), ([System.Net.Sockets.ProtocolType]::Tcp); $s.Close(); 'created' }
Try-It 'tcp 1.1.1.1:443' { Tcp ([Net.IPAddress]'1.1.1.1') 443 }
Try-It 'tcp 192.0.2.1:443' { Tcp ([Net.IPAddress]'192.0.2.1') 443 }
Try-It 'udp 192.0.2.1:53' { $u = New-Object System.Net.Sockets.UdpClient; $n = $u.Send([byte[]](1,2,3), 3, '192.0.2.1', 53); $u.Close(); "sent $n" }
Try-It 'udp connect 1.1.1.1:53' { $u = New-Object System.Net.Sockets.UdpClient; $u.Connect('1.1.1.1', 53); $n = $u.Send([byte[]](1,2,3), 3); $u.Close(); "sent $n" }
Try-It 'loopback listen+connect' { $l = [System.Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $l.Start(); $p = $l.LocalEndpoint.Port; $r = Tcp ([Net.IPAddress]::Loopback) $p; $l.Stop(); $r }
Try-It 'dns example.com' { ([Net.Dns]::GetHostAddresses('example.com') | Select-Object -First 1).ToString() }
Try-It 'dns random name' { ([Net.Dns]::GetHostAddresses("gd$(Get-Random).example.org") | Select-Object -First 1).ToString() }
Try-It 'ping 1.1.1.1' { (New-Object Net.NetworkInformation.Ping).Send('1.1.1.1', 3000).Status }
Try-It 'http' { $r = [Net.WebRequest]::Create('http://example.com/'); $r.Timeout = 8000; $x = $r.GetResponse(); [int]$x.StatusCode }
Try-It 'adapters' { ([Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces()).Count }
New-Item -ItemType Directory -Force (Split-Path $Out) | Out-Null
[IO.File]::WriteAllLines($Out, $lines)
