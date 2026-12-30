# Abre uma ilha, captura só o retângulo da janela dela e fecha o processo que abriu.
param([string]$Exe, [string]$Saida, [string]$Modo = "")
Add-Type -A System.Drawing
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public class J { public delegate bool E(IntPtr h, IntPtr l); public struct R { public int l,t,r,b; }
[DllImport("user32")] public static extern bool EnumWindows(E e, IntPtr l);
[DllImport("user32")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
[DllImport("user32")] public static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32")] public static extern bool GetWindowRect(IntPtr h, out R r);
[DllImport("user32")] public static extern int GetWindowLong(IntPtr h, int i);
[DllImport("user32")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
public static IntPtr Acha(uint pid) { IntPtr a = IntPtr.Zero; EnumWindows((h,l)=>{ uint p; GetWindowThreadProcessId(h, out p); if (p==pid && IsWindowVisible(h)) { a=h; return false; } return true; }, IntPtr.Zero); return a; } }
"@
[void][J]::SetProcessDpiAwarenessContext([IntPtr](-4))
$p = if ($Modo) { Start-Process $Exe $Modo -PassThru } else { Start-Process $Exe -PassThru }
Start-Sleep 4
if ($p.HasExited) { "saiu com codigo $($p.ExitCode)"; exit }
$h = [J]::Acha($p.Id); $r = New-Object J+R; [void][J]::GetWindowRect($h, [ref]$r)
$w = $r.r - $r.l; $a = $r.b - $r.t
"janela $h  $($r.l),$($r.t) ${w}x$a  topmost=$(([J]::GetWindowLong($h,-20) -band 8) -ne 0)"
if ($w -gt 0) { $b = New-Object Drawing.Bitmap $w,$a; $g=[Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($r.l,$r.t,0,0,$b.Size); $b.Save($Saida) }
Stop-Process -Id $p.Id
