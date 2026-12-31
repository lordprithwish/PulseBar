# Starts the bar, uses its logo with the real mouse pointer, measures it, then quits it.
# Moves the mouse and changes Pulsebar's settings, so run it on a test machine.
param([string]$Exe = "target\release\pulsebar.exe", [string]$Shot = "windows.png")
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Win {
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out Rect r);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
  [DllImport("user32.dll")] static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point p);
  [DllImport("user32.dll")] public static extern IntPtr SetProcessDpiAwarenessContext(IntPtr v);
  public static IntPtr Find(string c) { return FindWindow(c, null); }
  public static Rect Area(string c) { Rect r; GetWindowRect(Find(c), out r); return r; }
  public static bool MenuOpen() { IntPtr h = Find("#32768"); return h != IntPtr.Zero && IsWindowVisible(h); }
  public static IntPtr At(int x, int y) { Point p; p.X = x; p.Y = y; return WindowFromPoint(p); }
  public static void Move(int x, int y) { SetCursorPos(x, y); mouse_event(1, 0, 0, 0, UIntPtr.Zero); }
  public static void Down() { mouse_event(2, 0, 0, 0, UIntPtr.Zero); }
  public static void Up() { mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
  public static void Escape() { keybd_event(27, 0, 0, UIntPtr.Zero); keybd_event(27, 0, 2, UIntPtr.Zero); }
}
'@
[void][Win]::SetProcessDpiAwarenessContext([IntPtr](-4))
$conf = "$env:APPDATA\pulsebar.conf"
function Check($ok, $what) { if (-not $ok) { throw "FAILED: $what" }; "ok: $what" }
function Move-To($x, $y) { [Win]::Move($x, $y); Start-Sleep -Milliseconds 200 }
function Get-Logo { $r = [Win]::Area("PulsebarLogo"); [pscustomobject]@{ X = [int](($r.L + $r.R) / 2); Y = [int](($r.T + $r.B) / 2) } }
function Move-Logo($x, $y) {
  $l = Get-Logo
  Move-To $l.X $l.Y; [Win]::Down(); Start-Sleep -Milliseconds 200
  Move-To ([int](($l.X + $x) / 2)) ([int](($l.Y + $y) / 2)); Move-To $x $y
  [Win]::Up(); Start-Sleep -Milliseconds 500
}

$p = Start-Process $Exe -PassThru
Start-Sleep 15
$p.Refresh()
Check (-not $p.HasExited) "still running after 15 s"
"memory {0:N1} MB, CPU time {1:N2} s in 15 s, file {2:N2} MB" -f ($p.WorkingSet64 / 1MB), $p.TotalProcessorTime.TotalSeconds, ((Get-Item $Exe).Length / 1MB)

$bar = [Win]::Area("PulsebarOverlay")
$w = $bar.R - $bar.L; $h = $bar.B - $bar.T
"bar $w x $h at $($bar.L),$($bar.T)"
$b = New-Object Drawing.Bitmap $w, $h
$g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($bar.L, $bar.T, 0, 0, $b.Size); $b.Save("$PWD\$Shot")

$l = Get-Logo
Check ([Win]::At($l.X, $l.Y) -eq [Win]::Find("PulsebarLogo")) "the logo takes the mouse"
$under = [Win]::At([int](($bar.L + $bar.R) / 2), $l.Y)
Check ($under -ne [Win]::Find("PulsebarOverlay") -and $under -ne [Win]::Find("PulsebarLogo")) "the stats ignore the mouse"

Move-To $l.X $l.Y; [Win]::Down(); [Win]::Up(); Start-Sleep 1
Check ([Win]::MenuOpen()) "clicking the logo opens the menu"
[Win]::Escape(); Start-Sleep 1
Check (-not [Win]::MenuOpen()) "Escape closes the menu"

Move-Logo $l.X ($l.Y + 250)
Check ((Get-Content $conf) -match '^place=-?\d+,-?\d+$') "dragging the logo moves the bar"

# Back up to the top edge: close enough to a corner to snap.
Move-Logo $l.X ($l.Y + 6)
Check ((Get-Content $conf) -match '^place=top-') "dropping near a corner snaps"

Start-Process $Exe -ArgumentList "--corner bottom-left" -Wait; Start-Sleep 1
$bar = [Win]::Area("PulsebarOverlay"); $logo = [Win]::Area("PulsebarLogo")
Check ([Math]::Abs($logo.R - $bar.R) -le 1 -and $logo.T -eq $bar.T) "on the left, the logo is at the right end"

Start-Process $Exe -ArgumentList "--quit" -Wait
Check ($p.WaitForExit(5000)) "--quit stops it"
