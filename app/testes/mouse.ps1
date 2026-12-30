# Encosta o cursor real na ilha, sem clicar, e o devolve ao lugar. Desiste se o mouse estiver em uso.
Add-Type @"
using System; using System.Runtime.InteropServices;
public class K { public struct P { public int x,y; } public struct R { public int l,t,r,b; } public struct I { public uint n; public uint t; }
[DllImport("user32")] public static extern bool GetLastInputInfo(ref I i); [DllImport("user32")] public static extern bool GetCursorPos(out P p); [DllImport("user32")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t); [DllImport("user32")] public static extern bool GetWindowRect(IntPtr h, out R r);
[DllImport("user32")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v); }
"@
[void][K]::SetProcessDpiAwarenessContext([IntPtr](-4))
$i = New-Object K+I; $i.n = 8; [void][K]::GetLastInputInfo([ref]$i); $o = [Environment]::TickCount - $i.t
if ($o -lt 10000) { "mouse em uso ($o ms), teste adiado"; exit }
$h = [K]::FindWindow("PCIsland", "PC Island"); $r = New-Object K+R; $p = New-Object K+P; [void][K]::GetCursorPos([ref]$p)
function T($n) { [void][K]::GetWindowRect($h, [ref]$r); "{0,-22} {1}x{2}" -f $n, ($r.r-$r.l), ($r.b-$r.t) }
T 'antes'; [void][K]::GetWindowRect($h, [ref]$r); $x = [int](($r.l+$r.r)/2)
[void][K]::SetCursorPos($x, 0); Start-Sleep -Milliseconds 60; [void][K]::SetCursorPos($p.x, $p.y); Start-Sleep -Milliseconds 400; T 'passada de 60 ms'
[void][K]::SetCursorPos($x, 0); Start-Sleep -Milliseconds 700; T 'parado na borda'
[void][K]::SetCursorPos($x, 200); Start-Sleep -Milliseconds 600; T 'sobre a lista'
[void][K]::SetCursorPos($p.x, $p.y); Start-Sleep -Milliseconds 900; T 'mouse saiu'
