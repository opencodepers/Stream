# Run one sweep pass against the real Stream window.
#
# The window is activated ONCE at the start of the run, placed at 0,0 at
# 1280x800 and never put on top. Every step after that uses real SendInput
# events and the visible window frame (DWM extended bounds), so image pixels
# and click points are the same coordinates.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools/ui-sweep/sweep.ps1 -Steps tools/ui-sweep/steps-menu.txt
#
# A steps file has one action per line:
#   click 120 67 | hold 120 67 | release | dbl 120 67 | rclick 120 67
#   drag 300 300 420 340 | scroll 400 400 -3
#   type hello | key ^s | sleep 500
#   shot docs/checks/ui-sweep/name.png | close
param(
    [Parameter(Mandatory = $true)][string]$Steps,
    [string]$Out = "docs/checks/ui-sweep"
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms

Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Sweep {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    public struct POINT { public int X, Y; }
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
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("shcore.dll")] public static extern int SetProcessDpiAwareness(int value);
    [DllImport("user32.dll")] public static extern uint SendInput(uint count, INPUT[] inputs, int size);

    public const uint MOVE = 0x0001;
    public const uint LEFTDOWN = 0x0002;
    public const uint LEFTUP = 0x0004;
    public const uint RIGHTDOWN = 0x0008;
    public const uint RIGHTUP = 0x0010;
    public const uint WHEEL = 0x0800;
    public const uint ABSOLUTE = 0x8000;

    public static void Mouse(uint flags, int ax, int ay, int data = 0) {
        INPUT input = new INPUT();
        input.type = 0;
        input.mi.dx = ax; input.mi.dy = ay;
        input.mi.mouseData = (uint)data;
        input.mi.flags = flags;
        SendInput(1, new INPUT[] { input }, Marshal.SizeOf(typeof(INPUT)));
    }
}
"@
try { [Sweep]::SetProcessDpiAwareness(2) | Out-Null } catch { }

$script:Win = $null
$script:Activated = $false

function Get-StreamWindow {
    $h = [Sweep]::FindWindow($null, "Stream")
    if ($h -eq [IntPtr]::Zero) {
        $p = Get-Process stream -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
        if ($p) { $h = $p.MainWindowHandle }
    }
    if ($h -eq [IntPtr]::Zero) { throw "no Stream window" }
    return $h
}

function Get-Frame {
    $h = Get-StreamWindow
    $r = New-Object Sweep+RECT
    $null = [Sweep]::DwmGetWindowAttribute($h, 9, [ref]$r, 16)
    if ($r.Right -le $r.Left) { $null = [Sweep]::GetWindowRect($h, [ref]$r) }
    [pscustomobject]@{ H = $h; Left = [int]$r.Left; Top = [int]$r.Top; Width = [int]($r.Right - $r.Left); Height = [int]($r.Bottom - $r.Top) }
}

function Activate-Once {
    if ($script:Activated) { return }
    $h = Get-StreamWindow
    [Sweep]::SetWindowPos($h, [IntPtr](-2), 0, 0, 1280, 800, 0) | Out-Null
    Start-Sleep -Milliseconds 250
    [Sweep]::SetForegroundWindow($h) | Out-Null
    Start-Sleep -Milliseconds 400
    $script:Win = Get-Frame
    $script:Activated = $true
    "activated once, frame $($script:Win.Left),$($script:Win.Top) $($script:Win.Width)x$($script:Win.Height)"
}

function Move-To([int]$relX, [int]$relY) {
    $w = $script:Win
    $sx = $w.Left + $relX
    $sy = $w.Top + $relY
    $sw = [Sweep]::GetSystemMetrics(0)
    $sh = [Sweep]::GetSystemMetrics(1)
    $nx = [int][math]::Round($sx * 65535.0 / ($sw - 1))
    $ny = [int][math]::Round($sy * 65535.0 / ($sh - 1))
    [Sweep]::Mouse([Sweep]::MOVE -bor [Sweep]::ABSOLUTE, $nx, $ny)
    Start-Sleep -Milliseconds 90
    $p = New-Object Sweep+POINT
    $null = [Sweep]::GetCursorPos([ref]$p)
    if ([math]::Abs($p.X - $sx) -gt 2 -or [math]::Abs($p.Y - $sy) -gt 2) {
        throw "cursor did not reach $sx,$sy (it is at $($p.X),$($p.Y))"
    }
}

function Grab([string]$name) {
    if (-not $name) { throw "shot needs a file name" }
    $w = Get-Frame
    Start-Sleep -Milliseconds 150
    $bmp = New-Object System.Drawing.Bitmap $w.Width, $w.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($w.Left, $w.Top, 0, 0, (New-Object System.Drawing.Size $w.Width, $w.Height))
    $bmp.Save($name, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    "shot $name $($w.Width)x$($w.Height)"
}

foreach ($line in Get-Content -LiteralPath $Steps) {
    $line = $line.Trim()
    if (-not $line -or $line.StartsWith("#")) { continue }
    $parts = $line -split '\s+'
    $verb = $parts[0]
    switch ($verb) {
        "click" {
            Activate-Once | Out-Null
            Move-To ([int]$parts[1]) ([int]$parts[2])
            [Sweep]::Mouse([Sweep]::LEFTDOWN, 0, 0)
            Start-Sleep -Milliseconds 90
            [Sweep]::Mouse([Sweep]::LEFTUP, 0, 0)
            Start-Sleep -Milliseconds 450
            "click $($parts[1]),$($parts[2])"
        }
        "hold" {
            Activate-Once | Out-Null
            Move-To ([int]$parts[1]) ([int]$parts[2])
            [Sweep]::Mouse([Sweep]::LEFTDOWN, 0, 0)
            Start-Sleep -Milliseconds 300
            "hold $($parts[1]),$($parts[2])"
        }
        "release" {
            [Sweep]::Mouse([Sweep]::LEFTUP, 0, 0)
            Start-Sleep -Milliseconds 400
            "release"
        }
        "dbl" {
            Activate-Once | Out-Null
            Move-To ([int]$parts[1]) ([int]$parts[2])
            foreach ($n in 1..2) {
                [Sweep]::Mouse([Sweep]::LEFTDOWN, 0, 0)
                Start-Sleep -Milliseconds 40
                [Sweep]::Mouse([Sweep]::LEFTUP, 0, 0)
                Start-Sleep -Milliseconds 60
            }
            Start-Sleep -Milliseconds 400
            "double $($parts[1]),$($parts[2])"
        }
        "rclick" {
            Activate-Once | Out-Null
            Move-To ([int]$parts[1]) ([int]$parts[2])
            [Sweep]::Mouse([Sweep]::RIGHTDOWN, 0, 0)
            Start-Sleep -Milliseconds 90
            [Sweep]::Mouse([Sweep]::RIGHTUP, 0, 0)
            Start-Sleep -Milliseconds 450
            "right click $($parts[1]),$($parts[2])"
        }
        "drag" {
            Activate-Once | Out-Null
            $ax = [int]$parts[1]; $ay = [int]$parts[2]; $bx = [int]$parts[3]; $by = [int]$parts[4]
            Move-To $ax $ay
            [Sweep]::Mouse([Sweep]::LEFTDOWN, 0, 0)
            Start-Sleep -Milliseconds 120
            $sw = [Sweep]::GetSystemMetrics(0); $sh = [Sweep]::GetSystemMetrics(1)
            for ($i = 1; $i -le 10; $i++) {
                $ix = $ax + ($bx - $ax) * $i / 10.0
                $iy = $ay + ($by - $ay) * $i / 10.0
                $nx = [int][math]::Round(($script:Win.Left + $ix) * 65535.0 / ($sw - 1))
                $ny = [int][math]::Round(($script:Win.Top + $iy) * 65535.0 / ($sh - 1))
                [Sweep]::Mouse([Sweep]::MOVE -bor [Sweep]::ABSOLUTE, $nx, $ny)
                Start-Sleep -Milliseconds 35
            }
            [Sweep]::Mouse([Sweep]::LEFTUP, 0, 0)
            Start-Sleep -Milliseconds 450
            "drag $ax,$ay -> $bx,$by"
        }
        "scroll" {
            Activate-Once | Out-Null
            Move-To ([int]$parts[1]) ([int]$parts[2])
            $amount = [int]$parts[3]
            $step = if ($amount -lt 0) { 120 } else { -120 }
            for ($i = 0; $i -lt [Math]::Abs($amount); $i++) {
                [Sweep]::Mouse([Sweep]::WHEEL, 0, 0, $step)
                Start-Sleep -Milliseconds 80
            }
            Start-Sleep -Milliseconds 400
            "scroll $amount at $($parts[1]),$($parts[2])"
        }
        "type" {
            Activate-Once | Out-Null
            $text = $line.Substring(5)
            [System.Windows.Forms.SendKeys]::SendWait($text)
            Start-Sleep -Milliseconds 400
            "type $text"
        }
        "key" {
            Activate-Once | Out-Null
            [System.Windows.Forms.SendKeys]::SendWait($parts[1])
            Start-Sleep -Milliseconds 450
            "key $($parts[1])"
        }
        "sleep" {
            Start-Sleep -Milliseconds ([int]$parts[1])
            "sleep $($parts[1])"
        }
        "shot" {
            Activate-Once | Out-Null
            $name = $line.Substring(5).Trim()
            if (-not [System.IO.Path]::IsPathRooted($name)) {
                $dir = Split-Path -Parent $name
                if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
            }
            Grab $name
        }
        "close" {
            Get-Process stream -ErrorAction SilentlyContinue | Stop-Process -Force
            Start-Sleep -Milliseconds 800
            $left = Get-Process stream -ErrorAction SilentlyContinue
            if ($left) { "STILL RUNNING $($left.Id -join ',')" } else { "no stream.exe running" }
        }
        default { throw "unknown step: $line" }
    }
}
