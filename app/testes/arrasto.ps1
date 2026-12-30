# Arrasta a ilha com o cursor real até a lateral e de volta. Desiste se o mouse estiver em uso.
Add-Type @"
using System; using System.Runtime.InteropServices;
public class K { public struct P { public int x,y; } public struct R { public int l,t,r,b; } public struct I { public uint n; public uint t; }
[DllImport("user32")] public static extern bool GetLastInputInfo(ref I i); [DllImport("user32")] public static extern bool GetCursorPos(out P p); [DllImport("user32")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32")] public static extern void mouse_event(uint f, int x, int y, uint d, IntPtr e); [DllImport("user32")] public static extern IntPtr WindowFromPoint(P p);
[DllImport("user32", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t); [DllImport("user32")] public static extern bool GetWindowRect(IntPtr h, out R r);
[DllImport("user32")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v); }
"@
[void][K]::SetProcessDpiAwarenessContext([IntPtr](-4))
$i = New-Object K+I; $i.n = 8; [void][K]::GetLastInputInfo([ref]$i); $o = [Environment]::TickCount - $i.t
if ($o -lt 15000) { "mouse em uso ($o ms), teste adiado"; exit }
$h = [K]::FindWindow("PCIsland", "PC Island"); $r = New-Object K+R; $p = New-Object K+P; [void][K]::GetCursorPos([ref]$p)
function T($n) { [void][K]::GetWindowRect($h, [ref]$r); "{0,-26} x={1}..{2} y={3}..{4}" -f $n, $r.l, $r.r, $r.t, $r.b }
function Arrasta($x, $y) {
  [void][K]::GetWindowRect($h, [ref]$r); $a = New-Object K+P; $a.x = [int](($r.l+$r.r)/2); $a.y = [int](($r.t+$r.b)/2)
  [void][K]::SetCursorPos($a.x, $a.y); Start-Sleep -Milliseconds 40
  if ([K]::WindowFromPoint($a) -ne $h) { "a ilha nao esta sob o cursor"; return }
  [K]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero)
  foreach ($k in 1..20) { [void][K]::SetCursorPos([int]($a.x+($x-$a.x)*$k/20), [int]($a.y+($y-$a.y)*$k/20)); Start-Sleep -Milliseconds 16 }
  [K]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 400 }
T 'antes'; Arrasta 4 700; T 'solta na esquerda'
[void][K]::SetCursorPos(400, 300); Start-Sleep -Milliseconds 700; [void][K]::SetCursorPos(1, 700); Start-Sleep -Milliseconds 700; T 'mouse na borda: abriu'
[void][K]::SetCursorPos(1200, 300); Start-Sleep -Milliseconds 900; T 'mouse saiu: fechou'
Arrasta 1722 8; T 'de volta ao centro'
[void][K]::SetCursorPos($p.x, $p.y)
