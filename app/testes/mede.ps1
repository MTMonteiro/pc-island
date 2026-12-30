# Mede memória e CPU de uma ilha já aberta, por alguns segundos.
param([int]$Seg = 12, [string]$Nome = "")
[Threading.Thread]::CurrentThread.CurrentCulture = 'en-US'
Add-Type 'using System; using System.Runtime.InteropServices; public class Q { [DllImport("kernel32")] public static extern bool QueryProcessCycleTime(IntPtr h, out ulong c); }'
$p = Get-Process pc-island; $null = $p.Handle
$c0 = 0; $c1 = 0; $t0 = $p.TotalProcessorTime.TotalMilliseconds; [void][Q]::QueryProcessCycleTime($p.Handle, [ref]$c0); $s = [Diagnostics.Stopwatch]::StartNew()
if ($Seg) { Start-Sleep $Seg }
[void][Q]::QueryProcessCycleTime($p.Handle, [ref]$c1); $p.Refresh(); $dt = [Math]::Max(1, $s.Elapsed.TotalMilliseconds)
$x = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$($p.Id)"
"{0,-10} privWS={1:n1}MB commit={2:n1}MB cpu={3:n2}% de 1 nucleo ({4:n0} Mciclos/s) handles={5} threads={6}" -f $Nome, ($x.WorkingSetPrivate/1MB), ($p.PrivateMemorySize64/1MB), (100*($p.TotalProcessorTime.TotalMilliseconds-$t0)/$dt), (($c1-$c0)/1e3/$dt), $p.HandleCount, $p.Threads.Count
