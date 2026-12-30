# Tempo do início do processo até sair depois do primeiro quadro desenhado (inclui o encerramento).
param([int]$N = 12)
$r = "$PSScriptRoot\ilha-rust\target\release\ilha-rust.exe"; $b = "$PSScriptRoot\ilha-blood\ilha-blood.exe"
$t = @{ rust = @(); blood = @() }
for ($i = 0; $i -le $N; $i++) { foreach ($e in @('rust', $r), @('blood', $b)) {
  $s = [Diagnostics.Stopwatch]::StartNew(); $p = Start-Process $e[1] '--uma' -PassThru; $null = $p.Handle; $p.WaitForExit(); $ms = $s.Elapsed.TotalMilliseconds
  if ($i -gt 0) { $t[$e[0]] += $ms }; if ($p.ExitCode -ne 0) { "$($e[0]) saiu com $($p.ExitCode)" }
} }
foreach ($k in 'rust', 'blood') { $o = $t[$k] | Sort-Object; "{0}: mediana {1:n0} ms, min {2:n0}, max {3:n0}" -f $k, $o[[int]($o.Count/2)], $o[0], $o[-1] }
