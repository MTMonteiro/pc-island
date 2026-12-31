# Abre a ilha, envia cliques só para a janela dela (sem mexer no mouse) e captura a área dela.
# Se já houver uma ilha aberta, usa ela; "f" no fim fecha.
# Passos: "d x y" clique direito, "c x y" clique, "cc x y" clique duplo, "w ms" espera, "s nome" captura, "g x1 y x2" arrasta um controle,
# "a x y X Y" arrasta a ilha do ponto x,y dela até X,Y da tela, "m x y" passa o mouse, "b x y" aperta sem soltar, "k texto" digita, "x 1" aciona um atalho, "y 116" aperta uma tecla, "p nome" mostra onde ela está.
param([string]$Exe, [string]$Passos, [string]$Pasta, [string]$Dados = "$env:TEMP\pc-island-teste", [string]$Arg = "--fixa",
  # Uma ilha compilada com PC_ISLAND_SOM_TESTE nunca aparece na tela: use -Classe PCIslandTeste, e as capturas vêm dela mesma.
  [string]$Classe = "PCIsland")
Add-Type -A System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class J { public struct R { public int l,t,r,b; }
[DllImport("user32", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
[DllImport("user32")] public static extern bool GetWindowRect(IntPtr h, out R r);
[DllImport("user32")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
[DllImport("user32")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v); }
"@
[void][J]::SetProcessDpiAwarenessContext([IntPtr](-4))
$h = [J]::FindWindow($Classe, "PC Island")
if ($h -eq [IntPtr]::Zero) {
  $env:APPDATA = $Dados
  $p = Start-Process $Exe $Arg -PassThru; Start-Sleep -Milliseconds 1500
  $h = [J]::FindWindow($Classe, "PC Island"); if ($h -eq [IntPtr]::Zero) { "janela nao encontrada, codigo $($p.ExitCode)"; exit 1 }
}
function Manda($m, $x, $y, $w = 0) { [void][J]::PostMessage($h, $m, [IntPtr]$w, [IntPtr](([int]$y -shl 16) -bor [int]$x)) }
foreach ($s in $Passos -split ';') { $a = $s.Trim() -split ' '
  switch ($a[0]) {
    'd' { Manda 0x205 $a[1] $a[2]; Start-Sleep -Milliseconds 450 }
    'c' { Manda 0x201 $a[1] $a[2] 1; Manda 0x202 $a[1] $a[2]; Start-Sleep -Milliseconds 450 }
    'cc' { foreach ($k in 1,2) { Manda 0x201 $a[1] $a[2] 1; Manda 0x202 $a[1] $a[2]; Start-Sleep -Milliseconds 90 }; Start-Sleep -Milliseconds 300 }
    'g' { Manda 0x201 $a[1] $a[2] 1; foreach ($k in 1..12) { Start-Sleep -Milliseconds 20; Manda 0x200 ([int]$a[1]+([int]$a[3]-[int]$a[1])*$k/12) $a[2] 1 }; Manda 0x202 $a[3] $a[2]; Start-Sleep -Milliseconds 300 }
    'x' { [void][J]::PostMessage($h, 0x312, [IntPtr][int]$a[1], [IntPtr]0); Start-Sleep -Milliseconds 500 }
    'y' { [void][J]::PostMessage($h, 0x100, [IntPtr][int]$a[1], [IntPtr]0); Start-Sleep -Milliseconds 300 }
    'k' { foreach ($c in ($s.Trim().Substring(2)).ToCharArray()) { [void][J]::PostMessage($h, 0x102, [IntPtr][int]$c, [IntPtr]0) }; Start-Sleep -Milliseconds 300 }
    'b' { Manda 0x201 $a[1] $a[2] 1; Start-Sleep -Milliseconds 60 }
    'm' { Manda 0x200 $a[1] $a[2]; Start-Sleep -Milliseconds 30 }
    'a' { $q = New-Object J+R; [void][J]::GetWindowRect($h, [ref]$q); $x0 = $q.l + $a[1]; $y0 = $q.t + $a[2]; Manda 0x201 $a[1] $a[2] 1
          foreach ($k in 1..8) { Start-Sleep -Milliseconds 40; [void][J]::GetWindowRect($h, [ref]$q); $x = $x0 + ($a[3]-$x0)*$k/8 - $q.l; $y = $y0 + ($a[4]-$y0)*$k/8 - $q.t
            [void][J]::PostMessage($h, 0x200, [IntPtr]1, [IntPtr]((([int]$y -band 0xffff) -shl 16) -bor ([int]$x -band 0xffff))) }
          Start-Sleep -Milliseconds 60; [void][J]::GetWindowRect($h, [ref]$q); $x = [int]($a[3]-$q.l); $y = [int]($a[4]-$q.t)
          [void][J]::PostMessage($h, 0x202, [IntPtr]0, [IntPtr]((($y -band 0xffff) -shl 16) -bor ($x -band 0xffff))); Start-Sleep -Milliseconds 200 }
    'p' { $r = New-Object J+R; [void][J]::GetWindowRect($h, [ref]$r); "{0,-26} x={1}..{2} y={3}..{4}" -f $a[1], $r.l, $r.r, $r.t, $r.b }
    'f' { [void][J]::PostMessage($h, 0x10, [IntPtr]0, [IntPtr]0); Start-Sleep -Milliseconds 600 }
    'w' { Start-Sleep -Milliseconds $a[1] }
    's' { if ($Classe -ne "PCIsland") {
            $bin = "$env:TEMP\pc-island-quadro.bin"; Remove-Item $bin -ErrorAction 0; [void][J]::PostMessage($h, 0x8009, [IntPtr]0, [IntPtr]0); Start-Sleep -Milliseconds 250
            $v = [IO.File]::ReadAllBytes($bin); $w = [BitConverter]::ToInt32($v, 0); $t = [BitConverter]::ToInt32($v, 4)
            $m = New-Object Drawing.Bitmap $w, $t, ([Drawing.Imaging.PixelFormat]::Format32bppPArgb); $d = $m.LockBits((New-Object Drawing.Rectangle 0,0,$w,$t), 2, $m.PixelFormat)
            [Runtime.InteropServices.Marshal]::Copy($v, 8, $d.Scan0, $w * $t * 4); $m.UnlockBits($d)
            $q = New-Object J+R; [void][J]::GetWindowRect($h, [ref]$q); $w = [Math]::Min($w, $q.r - $q.l); $t = [Math]::Min($t, $q.b - $q.t); $m = $m.Clone((New-Object Drawing.Rectangle 0,0,$w,$t), $m.PixelFormat); $m.Save("$Pasta\$($a[1]).png"); "$($a[1]) ${w}x$t"; continue }
          $r = New-Object J+R; [void][J]::GetWindowRect($h, [ref]$r); $b = New-Object Drawing.Bitmap ($r.r-$r.l),($r.b-$r.t)
          $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($r.l,$r.t,0,0,$b.Size); $b.Save("$Pasta\$($a[1]).png"); "$($a[1]) $($r.l),$($r.t) $($r.r-$r.l)x$($r.b-$r.t)" }
  } }
Start-Sleep -Milliseconds 100
if ([J]::FindWindow($Classe, "PC Island") -eq [IntPtr]::Zero) { "ilha fechada" }
