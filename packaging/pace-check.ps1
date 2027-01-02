<#
    Opens and closes the prompt bar and Settings with the real mouse and prints
    how smoothly each animation played, from the log's "animation" lines.

    The CI machine has no graphics card, so how fast it draws says little about a
    real computer. The check fails only when an animation never played or came to
    a stop, which no graphics card would fix.
#>
param(
    [string]$Target = "x86_64-pc-windows-msvc",
    [int]$StartSeconds = 30,
    [int]$Rounds = 3,
    [double]$SettleSeconds = 2.5,
    [int]$LongestStallMs = 1000
)

$ErrorActionPreference = "Stop"
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class DendriPaceCheck {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr FindWindow(string className, string title);
    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")]
    public static extern bool PostMessage(IntPtr window, uint message, IntPtr wide, IntPtr extra);
    [DllImport("user32.dll")]
    public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")]
    public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")]
    public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
}
"@
$null = [DendriPaceCheck]::SetProcessDPIAware()

$exe = Join-Path "target/$Target/release" "dendri.exe"
# Mirrors AppPaths in dendri-core: the config and data_local folders of dev.Cresmar.Dendri.
$settings = Join-Path $env:APPDATA "Cresmar\Dendri\config\settings.toml"
$log = Join-Path $env:LOCALAPPDATA "Cresmar\Dendri\data\logs\dendri.log"
$drawnLine = "first frame drawn"
# Match WINDOW_TITLE in app/src/main.rs and TITLE in app/src/settings_window.rs.
$dendriTitle = "Dendri"
$settingsTitle = "Dendri settings"
$closeMessage = 0x0010
$leftButton = @(0x0002, 0x0004)
$rightButton = @(0x0008, 0x0010)

if (-not (Test-Path $exe)) { throw "No release build at $exe" }
if (Test-Path $log) { Remove-Item $log }

# Any settings file counts as an earlier use, so the welcome stays away. Real settings are put back afterwards.
$savedSettings = if (Test-Path $settings) { Get-Content -Raw $settings } else { $null }
New-Item -ItemType Directory -Force -Path (Split-Path $settings) | Out-Null
Set-Content -Path $settings -Encoding utf8 -Value "[control]`nask_before_commands = true"

function Get-Dendri { Get-Process -Name "dendri" -ErrorAction SilentlyContinue }

function Find-Window([string]$Title) {
    # PowerShell turns $null into an empty string, which would name a window class.
    return [DendriPaceCheck]::FindWindow([NullString]::Value, $Title)
}

function Press-Dendri([uint32[]]$Button) {
    $window = Find-Window $dendriTitle
    $rect = New-Object DendriPaceCheck+Rect
    if ($window -eq [IntPtr]::Zero -or -not [DendriPaceCheck]::GetWindowRect($window, [ref]$rect)) { throw "No window titled $dendriTitle." }
    # Toward the side that stays on the screen when Dendri is tucked in, at the height of its body.
    $x = $rect.Left + [int](0.35 * ($rect.Right - $rect.Left))
    $y = $rect.Top + [int](0.62 * ($rect.Bottom - $rect.Top))
    $null = [DendriPaceCheck]::SetCursorPos($x, $y)
    Start-Sleep -Milliseconds 900
    foreach ($step in $Button) {
        [DendriPaceCheck]::mouse_event($step, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 60
    }
    Start-Sleep -Seconds $SettleSeconds
}

try {
    $null = Start-Process -FilePath $exe -PassThru
    $deadline = (Get-Date).AddSeconds($StartSeconds)
    while (-not ((Test-Path $log) -and (Select-String -Path $log -SimpleMatch $drawnLine -Quiet))) {
        if ((Get-Date) -ge $deadline -or -not (Get-Dendri)) { throw "Dendri never drew its first frame." }
        Start-Sleep -Milliseconds 500
    }
    Start-Sleep -Seconds $SettleSeconds
    for ($round = 1; $round -le $Rounds; $round++) {
        Press-Dendri $leftButton
        Press-Dendri $rightButton
        $window = Find-Window $settingsTitle
        if ($window -eq [IntPtr]::Zero) { throw "Settings did not open." }
        $null = [DendriPaceCheck]::PostMessage($window, $closeMessage, [IntPtr]::Zero, [IntPtr]::Zero)
        Start-Sleep -Seconds $SettleSeconds
        Press-Dendri $leftButton
    }
    if (-not (Get-Dendri)) { throw "Dendri closed while its windows were moving." }
} finally {
    Get-Dendri | Stop-Process -Force
    if ($null -eq $savedSettings) { Remove-Item -ErrorAction SilentlyContinue $settings } else { Set-Content -Path $settings -NoNewline -Value $savedSettings }
    Write-Host "----- dendri.log -----"
    if (Test-Path $log) { Get-Content $log | Write-Host }
    Write-Host "----------------------"
}

$lines = Select-String -Path $log -SimpleMatch "animation what=" | ForEach-Object { $_.Line }
foreach ($what in @("prompt bar opening", "prompt bar closing", "Settings opening", "Settings closing")) {
    $played = @($lines | Where-Object { $_ -match "what=`"$what`"" })
    if ($played.Count -eq 0) { throw "No `"$what`" in the log." }
    foreach ($line in $played) {
        if ($line -match "worst_ms=([\d.]+)" -and [double]$Matches[1] -gt $LongestStallMs) { throw "`"$what`" stood still for $($Matches[1]) ms." }
    }
    Write-Host "${what}: $($played.Count) times"
}
