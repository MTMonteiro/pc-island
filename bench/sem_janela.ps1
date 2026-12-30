# Memória dos dois só com a leitura de processos rodando, sem abrir janela.
[Threading.Thread]::CurrentThread.CurrentCulture = 'en-US'
foreach ($e in @('rust', "$PSScriptRoot\ilha-rust\target\release\ilha-rust.exe"), @('blood', "$PSScriptRoot\ilha-blood\ilha-blood.exe")) {
  $p = Start-Process $e[1] '--scan','2000000' -PassThru; Start-Sleep 2; $p.Refresh()
  $x = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$($p.Id)"
  "{0,-6} sem janela privWS={1:n1}MB commit={2:n1}MB threads={3} saiu={4}" -f $e[0], ($x.WorkingSetPrivate/1MB), ($p.PrivateMemorySize64/1MB), $p.Threads.Count, $p.HasExited
  if (!$p.HasExited) { Stop-Process -Id $p.Id }
}
