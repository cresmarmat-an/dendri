<#
    Checks that Dendri's see-through window is truly clear.

    A solid backdrop fills the screen, the release dendri.exe starts over it with
    its windows allowed in screenshots, and the screen under Dendri's window is
    captured. The mascot and its shadow sit inside the window, so every pixel on
    the window's edge must still be exactly the backdrop color. Any tint there,
    such as a glass or blur backdrop, a frame or a shadow cut off by the edge,
    fails the check. The capture is saved for the CI artifact either way.
#>
param(
    [string]$Target = "x86_64-pc-windows-msvc",
    [int]$StartSeconds = 30,
    [int]$SettleSeconds = 4,
    [int]$EdgePixels = 3,
    [string]$Capture = "target/clear-check/clear-check.png"
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class DendriClearCheck {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    public struct Point { public int X, Y; }
    [DllImport("user32.dll")]
    public static extern bool GetClientRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")]
    public static extern bool ClientToScreen(IntPtr window, ref Point point);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr FindWindow(string className, string title);
    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")]
    public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")]
    public static extern IntPtr GetDC(IntPtr window);
    [DllImport("user32.dll")]
    public static extern int ReleaseDC(IntPtr window, IntPtr context);
    [DllImport("user32.dll")]
    public static extern IntPtr GetWindowLongPtr(IntPtr window, int index);
    [DllImport("gdi32.dll")]
    public static extern uint GetPixel(IntPtr context, int x, int y);
    [DllImport("gdi32.dll")]
    public static extern bool BitBlt(IntPtr target, int x, int y, int width, int height, IntPtr source, int sourceX, int sourceY, uint operation);
}
"@
# Window rectangles and the capture then use the same physical pixels.
$null = [DendriClearCheck]::SetProcessDPIAware()

$exe = Join-Path "target/$Target/release" "dendri.exe"
# Mirrors AppPaths in dendri-core: the config and data_local folders of dev.Cresmar.Dendri.
$settings = Join-Path $env:APPDATA "Cresmar\Dendri\config\settings.toml"
$log = Join-Path $env:LOCALAPPDATA "Cresmar\Dendri\data\logs\dendri.log"
$drawnLine = "first frame drawn"
# Matches WINDOW_TITLE in app/src/main.rs.
$windowTitle = "Dendri"
$backdropColor = [System.Drawing.Color]::FromArgb(255, 255, 0, 255)

if (-not (Test-Path $exe)) { throw "No release build at $exe" }
if (Test-Path $log) { Remove-Item $log }

# Keeps any real settings and puts them back afterwards.
$savedSettings = if (Test-Path $settings) { Get-Content -Raw $settings } else { $null }
New-Item -ItemType Directory -Force -Path (Split-Path $settings) | Out-Null
Set-Content -Path $settings -Encoding utf8 -Value @"
[control]
ask_before_commands = true
include_own_ui_in_screenshots = true
"@

$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$backdrop = New-Object System.Windows.Forms.Form
$backdrop.FormBorderStyle = "None"
$backdrop.StartPosition = "Manual"
$backdrop.Bounds = $screen
$backdrop.BackColor = $backdropColor
$backdrop.ShowInTaskbar = $false
$backdrop.Show()

function Wait-Pumping([double]$Seconds) {
    $until = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $until) {
        [System.Windows.Forms.Application]::DoEvents()
        Start-Sleep -Milliseconds 50
    }
}

function Get-Dendri { Get-Process -Name "dendri" -ErrorAction SilentlyContinue }

$stray = $null
try {
    Wait-Pumping 1
    $null = Start-Process -FilePath $exe -PassThru
    $deadline = (Get-Date).AddSeconds($StartSeconds)
    $drawn = $false
    while ((Get-Date) -lt $deadline -and (Get-Dendri)) {
        Wait-Pumping 0.5
        if ((Test-Path $log) -and (Select-String -Path $log -SimpleMatch $drawnLine -Quiet)) {
            $drawn = $true
            break
        }
    }
    if (-not $drawn) { throw "Dendri never drew its first frame." }
    Wait-Pumping $SettleSeconds

    # PowerShell turns $null into an empty string, which would name a window class.
    $window = [DendriClearCheck]::FindWindow([NullString]::Value, $windowTitle)
    if ($window -eq [IntPtr]::Zero) { throw "No window titled $windowTitle." }
    $rect = New-Object DendriClearCheck+Rect
    if (-not [DendriClearCheck]::GetWindowRect($window, [ref]$rect)) { throw "Could not read the window's position." }

    # Dendri may peek in from the screen's edge, so only the part on screen is checked.
    $left = [Math]::Max($rect.Left, $screen.Left)
    $top = [Math]::Max($rect.Top, $screen.Top)
    $right = [Math]::Min($rect.Right, $screen.Right)
    $bottom = [Math]::Min($rect.Bottom, $screen.Bottom)
    $width = $right - $left
    $height = $bottom - $top
    if ($width -le 2 * $EdgePixels -or $height -le 2 * $EdgePixels) { throw "Dendri's window is not on the screen." }
    Write-Host "Dendri's window on screen: $left,$top ${width}x$height"

    $image = New-Object System.Drawing.Bitmap $width, $height
    $graphics = [System.Drawing.Graphics]::FromImage($image)
    # SRCCOPY with CAPTUREBLT, so layered and composited windows are in the copy.
    $sourceCopyWithLayers = 0x00CC0020 -bor 0x40000000
    $screenContext = [DendriClearCheck]::GetDC([IntPtr]::Zero)
    $imageContext = $graphics.GetHdc()
    try {
        if (-not [DendriClearCheck]::BitBlt($imageContext, 0, 0, $width, $height, $screenContext, $left, $top, $sourceCopyWithLayers)) {
            throw "Could not copy the screen."
        }
    } finally {
        $graphics.ReleaseHdc($imageContext)
        $null = [DendriClearCheck]::ReleaseDC([IntPtr]::Zero, $screenContext)
        $graphics.Dispose()
    }
    New-Item -ItemType Directory -Force -Path (Split-Path $Capture) | Out-Null
    $image.Save($Capture, [System.Drawing.Imaging.ImageFormat]::Png)

    $backdropArgb = $backdropColor.ToArgb()
    $stray = 0
    $firstStray = $null
    $strayBox = @{ Left = $width; Top = $height; Right = -1; Bottom = -1 }
    for ($y = 0; $y -lt $height; $y++) {
        $edgeRow = $y -lt $EdgePixels -or $y -ge $height - $EdgePixels
        for ($x = 0; $x -lt $width; $x++) {
            $edgeColumn = $x -lt $EdgePixels -or $x -ge $width - $EdgePixels
            if (-not ($edgeRow -or $edgeColumn)) { continue }
            $pixel = $image.GetPixel($x, $y)
            if ($pixel.ToArgb() -ne $backdropArgb) {
                $stray++
                if ($null -eq $firstStray) { $firstStray = "($x,$y) is $pixel" }
                $strayBox.Left = [Math]::Min($strayBox.Left, $x)
                $strayBox.Top = [Math]::Min($strayBox.Top, $y)
                $strayBox.Right = [Math]::Max($strayBox.Right, $x)
                $strayBox.Bottom = [Math]::Max($strayBox.Bottom, $y)
            }
        }
    }
    if ($stray -gt 0) {
        # What the screen shows around and inside the window, to tell a missing backdrop from a tinted window.
        $screenContext = [DendriClearCheck]::GetDC([IntPtr]::Zero)
        $outside = [DendriClearCheck]::GetPixel($screenContext, $screen.Left + 5, $screen.Top + 5)
        $null = [DendriClearCheck]::ReleaseDC([IntPtr]::Zero, $screenContext)
        $extendedStyle = [DendriClearCheck]::GetWindowLongPtr($window, -20).ToInt64()
        Write-Host "First stray pixel: $firstStray"
        Write-Host ("Stray pixels span x {0}..{1}, y {2}..{3}" -f $strayBox.Left, $strayBox.Right, $strayBox.Top, $strayBox.Bottom)
        $client = New-Object DendriClearCheck+Rect
        $origin = New-Object DendriClearCheck+Point
        if ([DendriClearCheck]::GetClientRect($window, [ref]$client) -and [DendriClearCheck]::ClientToScreen($window, [ref]$origin)) {
            Write-Host ("Client area on screen: {0},{1} {2}x{3}" -f $origin.X, $origin.Y, $client.Right, $client.Bottom)
        }
        Write-Host ("Backdrop away from the window reads 0x{0:X6} (BGR); magenta is 0xFF00FF." -f $outside)
        Write-Host ("Window extended style 0x{0:X8}" -f $extendedStyle)
        Write-Host ("Middle of the window: {0}" -f $image.GetPixel([int]($width / 2), [int]($height / 2)))
        $colors = @{}
        for ($y = 0; $y -lt $height; $y += 2) {
            for ($x = 0; $x -lt $width; $x += 2) {
                $key = $image.GetPixel($x, $y).ToArgb()
                $colors[$key] = 1 + [int]$colors[$key]
            }
        }
        $colors.GetEnumerator() | Sort-Object Value -Descending | Select-Object -First 5 | ForEach-Object {
            Write-Host ("Color 0x{0:X8} covers {1} sampled pixels" -f $_.Key, $_.Value)
        }
    }
    $image.Dispose()
} finally {
    Get-Dendri | Stop-Process -Force
    $backdrop.Close()
    if ($null -eq $savedSettings) { Remove-Item -ErrorAction SilentlyContinue $settings } else { Set-Content -Path $settings -NoNewline -Value $savedSettings }
    Write-Host "----- dendri.log -----"
    if (Test-Path $log) { Get-Content $log | Write-Host }
    Write-Host "----------------------"
}

if ($stray -gt 0) { throw "$stray pixels on the edge of Dendri's window are not clear. See $Capture." }
Write-Host "Every edge pixel of Dendri's window shows the backdrop untouched."
