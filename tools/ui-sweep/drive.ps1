# Drive the real Stream window on this PC with real input (SendInput).
#
# Every mouse move is absolute and converted to the 0..65535 grid SendInput
# wants, and the cursor position is read back so a failed move is loud instead
# of silent. The window is placed at 0,0 at 1280x800 and is never put on top.
#
#   drive.ps1 launch
#   drive.ps1 place                 # 0,0 1280x800, no topmost, activate once
#   drive.ps1 shot   -Name out.png
#   drive.ps1 click  -X 40 -Y 30
#   drive.ps1 hold   -X 40 -Y 30    # press and keep the button down
#   drive.ps1 release
#   drive.ps1 dblclick / rclick
#   drive.ps1 drag   -X 10 -Y 10 -X2 80 -Y2 80
#   drive.ps1 scroll -X 400 -Y 400 -Amount -3
#   drive.ps1 type   -Text "box"
#   drive.ps1 key    -Key "^s"
#   drive.ps1 rect | cursor | close
#
# X and Y are relative to the top left of the Stream window (title bar included),
# which matches the PNG from `shot`.
param(
    [Parameter(Position = 0)][string]$Cmd = "rect",
    [int]$X = 0,
    [int]$Y = 0,
    [int]$X2 = 0,
    [int]$Y2 = 0,
    [int]$Amount = 1,
    [string]$Name = "",
    [string]$Text = "",
    [string]$Key = "",
    [int]$Wait = 400
)

$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms

Add-Type @"
using System;
using System.Runtime.InteropServices;
public class SweepInput {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    public struct MOUSEINPUT { public int dx, dy; public uint mouseData; public uint flags; public uint time; public IntPtr extra; }
    [StructLayout(LayoutKind.Sequential)]
    public struct INPUT { public uint type; public MOUSEINPUT mi; }

    [DllImport("user32.dll")] public static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int attr, out RECT value, int size);
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("shcore.dll")] public static extern int SetProcessDpiAwareness(int value);
    [DllImport("user32.dll")] public static extern uint SendInput(uint count, INPUT[] inputs, int size);

    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }

    public const uint MOVE = 0x0001;
    public const uint LEFTDOWN = 0x0002;
    public const uint LEFTUP = 0x0004;
    public const uint RIGHTDOWN = 0x0008;
    public const uint RIGHTUP = 0x0010;
    public const uint WHEEL = 0x0800;
    public const uint ABSOLUTE = 0x8000;

    public static void Mouse(uint flags, int absoluteX, int absoluteY, int data = 0) {
        INPUT input = new INPUT();
        input.type = 0;
        input.mi.dx = absoluteX;
        input.mi.dy = absoluteY;
        input.mi.mouseData = (uint)data;
        input.mi.flags = flags;
        INPUT[] batch = new INPUT[] { input };
        SendInput(1, batch, Marshal.SizeOf(typeof(INPUT)));
    }
}
"@

try { [SweepInput]::SetProcessDpiAwareness(2) | Out-Null } catch { }

function Get-Stream {
    $h = [SweepInput]::FindWindow($null, "Stream")
    if ($h -eq [IntPtr]::Zero) {
        $p = Get-Process stream -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
        if ($p) { $h = $p.MainWindowHandle }
    }
    if ($h -eq [IntPtr]::Zero) { throw "no Stream window; run: drive.ps1 launch" }
    return $h
}

function Get-Window {
    $h = Get-Stream
    $r = New-Object SweepInput+RECT
    # DWMWA_EXTENDED_FRAME_BOUNDS = 9: the visible frame, with no invisible
    # resize border, so image pixels and click points agree.
    $null = [SweepInput]::DwmGetWindowAttribute($h, 9, [ref]$r, 16)
    if ($r.Right -le $r.Left) { $null = [SweepInput]::GetWindowRect($h, [ref]$r) }
    [pscustomobject]@{
        Handle = $h
        Left   = [int]$r.Left
        Top    = [int]$r.Top
        Width  = [int]($r.Right - $r.Left)
        Height = [int]($r.Bottom - $r.Top)
    }
}

function Move-To($win, $relX, $relY) {
    $sx = $win.Left + [int]$relX
    $sy = $win.Top + [int]$relY
    $sw = [SweepInput]::GetSystemMetrics(0)
    $sh = [SweepInput]::GetSystemMetrics(1)
    $nx = [int]([math]::Round($sx * 65535.0 / ($sw - 1)))
    $ny = [int]([math]::Round($sy * 65535.0 / ($sh - 1)))
    [SweepInput]::Mouse([SweepInput]::MOVE -bor [SweepInput]::ABSOLUTE, $nx, $ny)
    Start-Sleep -Milliseconds 90
    $p = New-Object SweepInput+POINT
    $null = [SweepInput]::GetCursorPos([ref]$p)
    if ([math]::Abs($p.X - $sx) -gt 2 -or [math]::Abs($p.Y - $sy) -gt 2) {
        throw "cursor did not move to $sx,$sy (it is at $($p.X),$($p.Y))"
    }
    return @($sx, $sy)
}

switch ($Cmd) {
    "launch" {
        $e = Get-Process stream -ErrorAction SilentlyContinue
        if ($e) { "already running: $($e.Id -join ',')"; break }
        Start-Process -FilePath "C:\Users\sophi\stream\target\release\stream.exe" -WorkingDirectory "C:\Users\sophi\stream"
        for ($i = 0; $i -lt 60; $i++) {
            Start-Sleep -Milliseconds 500
            $p = Get-Process stream -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
            if ($p) { "window ready after $($i * 500) ms, pid $($p.Id)"; break }
        }
    }
    "place" {
        $win = Get-Window
        # 0,0 1280x800, no activate, no topmost. One activation for the whole run.
        [SweepInput]::SetWindowPos($win.Handle, [IntPtr](-2), 0, 0, 1280, 800, 0x0010) | Out-Null
        Start-Sleep -Milliseconds 300
        [SweepInput]::SetForegroundWindow($win.Handle) | Out-Null
        Start-Sleep -Milliseconds 300
        $win = Get-Window
        "placed at $($win.Left),$($win.Top) $($win.Width)x$($win.Height)"
    }
    "close" {
        Get-Process stream -ErrorAction SilentlyContinue | Stop-Process -Force
        Start-Sleep -Milliseconds 700
        $left = Get-Process stream -ErrorAction SilentlyContinue
        if ($left) { "STILL RUNNING $($left.Id -join ',')" } else { "no stream.exe running" }
    }
    "rect" {
        $win = Get-Window
        "left=$($win.Left) top=$($win.Top) width=$($win.Width) height=$($win.Height)"
    }
    "cursor" {
        $p = New-Object SweepInput+POINT
        $null = [SweepInput]::GetCursorPos([ref]$p)
        "cursor at $($p.X),$($p.Y)"
    }
    "shot" {
        $win = Get-Window
        Start-Sleep -Milliseconds 150
        $bmp = New-Object System.Drawing.Bitmap $win.Width, $win.Height
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        $g.CopyFromScreen($win.Left, $win.Top, 0, 0, (New-Object System.Drawing.Size $win.Width, $win.Height))
        $dir = Split-Path -Parent $Name
        if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
        $full = if ($dir) { (Resolve-Path -LiteralPath $dir).Path + "\" + (Split-Path -Leaf $Name) } else { $Name }
        $bmp.Save($full, [System.Drawing.Imaging.ImageFormat]::Png)
        $g.Dispose(); $bmp.Dispose()
        "wrote $Name $($win.Width)x$($win.Height)"
    }
    "click" {
        $win = Get-Window
        $p = Move-To $win $X $Y
        [SweepInput]::Mouse([SweepInput]::LEFTDOWN, 0, 0)
        Start-Sleep -Milliseconds 80
        [SweepInput]::Mouse([SweepInput]::LEFTUP, 0, 0)
        Start-Sleep -Milliseconds $Wait
        "clicked $($p[0]),$($p[1])"
    }
    "hold" {
        $win = Get-Window
        $p = Move-To $win $X $Y
        [SweepInput]::Mouse([SweepInput]::LEFTDOWN, 0, 0)
        Start-Sleep -Milliseconds 250
        "holding at $($p[0]),$($p[1])"
    }
    "release" {
        [SweepInput]::Mouse([SweepInput]::LEFTUP, 0, 0)
        Start-Sleep -Milliseconds $Wait
        "released"
    }
    "dblclick" {
        $win = Get-Window
        $p = Move-To $win $X $Y
        foreach ($n in 1..2) {
            [SweepInput]::Mouse([SweepInput]::LEFTDOWN, 0, 0)
            Start-Sleep -Milliseconds 40
            [SweepInput]::Mouse([SweepInput]::LEFTUP, 0, 0)
            Start-Sleep -Milliseconds 50
        }
        Start-Sleep -Milliseconds $Wait
        "double clicked $($p[0]),$($p[1])"
    }
    "rclick" {
        $win = Get-Window
        $p = Move-To $win $X $Y
        [SweepInput]::Mouse([SweepInput]::RIGHTDOWN, 0, 0)
        Start-Sleep -Milliseconds 80
        [SweepInput]::Mouse([SweepInput]::RIGHTUP, 0, 0)
        Start-Sleep -Milliseconds $Wait
        "right clicked $($p[0]),$($p[1])"
    }
    "drag" {
        $win = Get-Window
        $a = Move-To $win $X $Y
        [SweepInput]::Mouse([SweepInput]::LEFTDOWN, 0, 0)
        Start-Sleep -Milliseconds 120
        for ($i = 1; $i -le 10; $i++) {
            $ix = $X + ($X2 - $X) * $i / 10.0
            $iy = $Y + ($Y2 - $Y) * $i / 10.0
            $sw = [SweepInput]::GetSystemMetrics(0)
            $sh = [SweepInput]::GetSystemMetrics(1)
            $nx = [int]([math]::Round(($win.Left + $ix) * 65535.0 / ($sw - 1)))
            $ny = [int]([math]::Round(($win.Top + $iy) * 65535.0 / ($sh - 1)))
            [SweepInput]::Mouse([SweepInput]::MOVE -bor [SweepInput]::ABSOLUTE, $nx, $ny)
            Start-Sleep -Milliseconds 30
        }
        [SweepInput]::Mouse([SweepInput]::LEFTUP, 0, 0)
        Start-Sleep -Milliseconds $Wait
        "dragged from $($a[0]),$($a[1]) to $X2,$Y2"
    }
    "scroll" {
        $win = Get-Window
        $p = Move-To $win $X $Y
        $step = if ($Amount -lt 0) { 120 } else { -120 }
        for ($i = 0; $i -lt [Math]::Abs($Amount); $i++) {
            [SweepInput]::Mouse([SweepInput]::WHEEL, 0, 0, $step)
            Start-Sleep -Milliseconds 80
        }
        Start-Sleep -Milliseconds $Wait
        "scrolled $Amount at $($p[0]),$($p[1])"
    }
    "type" {
        $win = Get-Window
        [System.Windows.Forms.SendKeys]::SendWait($Text)
        Start-Sleep -Milliseconds $Wait
        "typed $Text"
    }
    "key" {
        $win = Get-Window
        [System.Windows.Forms.SendKeys]::SendWait($Key)
        Start-Sleep -Milliseconds $Wait
        "sent $Key"
    }
    default { throw "unknown action $Cmd" }
}
