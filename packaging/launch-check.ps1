# Starts the release dendri.exe the way a double-click does and fails unless its window comes up and stays up.
param(
    [string]$Target = "x86_64-pc-windows-msvc",
    [int]$StartSeconds = 30,
    [int]$StaySeconds = 5
)

$ErrorActionPreference = "Stop"
$exe = Join-Path "target/$Target/release" "dendri.exe"
# Mirrors AppPaths in dendri-core: the data_local folder of dev.Cresmar.Dendri, then logs.
$log = Join-Path $env:LOCALAPPDATA "Cresmar\Dendri\data\logs\dendri.log"
$upLine = "window is up"
# wgpu must run on Direct3D 12 here: Vulkan cannot present a see-through window and crashes some drivers.
$graphicsLine = "backend=Dx12"
$failLines = @("Dendri crashed", "Dendri could not start", "the saved data could not be opened")

if (-not (Test-Path $exe)) { throw "No release build at $exe" }
if (Test-Path $log) { Remove-Item $log }

$process = Start-Process -FilePath $exe -PassThru
# Reading the handle now keeps the exit code readable after the process ends.
$null = $process.Handle

# Dendri may start itself again with another renderer, so any dendri process counts.
function Get-Dendri { Get-Process -Name "dendri" -ErrorAction SilentlyContinue }

$deadline = (Get-Date).AddSeconds($StartSeconds)
$up = $false
while ((Get-Date) -lt $deadline -and (Get-Dendri)) {
    Start-Sleep -Seconds 1
    if ((Test-Path $log) -and (Select-String -Path $log -SimpleMatch $upLine -Quiet)) {
        $up = $true
        break
    }
}
if ($up) { Start-Sleep -Seconds $StaySeconds }

$alive = [bool](Get-Dendri)
$failed = (Test-Path $log) -and (Select-String -Path $log -SimpleMatch $failLines -Quiet)

Write-Host "----- dendri.log -----"
if (Test-Path $log) { Get-Content $log | Write-Host } else { Write-Host "No log at $log" }
Write-Host "----------------------"

if ($alive) {
    Get-Dendri | Stop-Process -Force
} else {
    Write-Host ("The first dendri.exe exited with code 0x{0:X8}" -f $process.ExitCode)
}

if (-not $up) { throw "Dendri's window never came up." }
if (-not $alive) { throw "Dendri exited after its window came up." }
if ($failed) { throw "Dendri logged a failure while starting." }
if (-not (Select-String -Path $log -SimpleMatch $graphicsLine -Quiet)) { throw "Dendri did not draw with Direct3D 12." }
Write-Host "Dendri started and stayed up."
