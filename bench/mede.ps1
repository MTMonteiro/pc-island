# Uma passada: memória e CPU de cada ilha, fechada e aberta, uma por vez.
param([int]$Seg = 10)
[Threading.Thread]::CurrentThread.CurrentCulture = 'en-US'
Add-Type 'using System; using System.Runtime.InteropServices; public class Q { [DllImport("kernel32")] public static extern bool QueryProcessCycleTime(IntPtr h, out ulong c); }'
$r = "$PSScriptRoot\ilha-rust\target\release\ilha-rust.exe"; $b = "$PSScriptRoot\ilha-blood\ilha-blood.exe"
foreach ($m in '', '--aberta') { foreach ($e in @('rust', $r), @('blood', $b)) {
  $p = if ($m) { Start-Process $e[1] $m -PassThru } else { Start-Process $e[1] -PassThru }
  $null = $p.Handle; Start-Sleep 4; $p.Refresh()
  $t0 = $p.TotalProcessorTime.TotalMilliseconds; $c0 = 0; $c1 = 0; [void][Q]::QueryProcessCycleTime($p.Handle, [ref]$c0); $s = [Diagnostics.Stopwatch]::StartNew()
  Start-Sleep $Seg
  [void][Q]::QueryProcessCycleTime($p.Handle, [ref]$c1); $p.Refresh(); $dt = $s.Elapsed.TotalMilliseconds
  $cpu = $p.TotalProcessorTime.TotalMilliseconds - $t0
  $x = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$($p.Id)"
  $g = (Get-CimInstance Win32_PerfRawData_GPUPerformanceCounters_GPUProcessMemory -Filter "Name like 'pid_$($p.Id)_%'" | Measure-Object TotalCommitted -Sum).Sum
  $modo = if ($m) { 'aberta' } else { 'repouso' }
  "{0,-6} {1,-8} privWS={2:n1}MB commit={3:n1}MB WS={4:n1}MB gpu={5:n1}MB cpu={6:n1}ms/{7:n0}s ({8:n3}% de 1 nucleo) Mciclos={9:n0} threads={10} saiu={11}" -f $e[0], $modo, ($x.WorkingSetPrivate/1MB), ($p.PrivateMemorySize64/1MB), ($p.WorkingSet64/1MB), ($g/1MB), $cpu, ($dt/1000), (100*$cpu/$dt), (($c1-$c0)/1e6), $p.Threads.Count, $p.HasExited
  Stop-Process -Id $p.Id; Start-Sleep -Milliseconds 300
} }
