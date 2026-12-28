# Installs the release build with install.ps1 the way a user does, updates it while it runs, and uninstalls it.
param(
    [string]$Target = "x86_64-pc-windows-msvc",
    [string]$VoiceDir = "target/voice"
)

$ErrorActionPreference = "Stop"
$install = Join-Path $PSScriptRoot "install.ps1"
$folder = Join-Path $env:LOCALAPPDATA "Programs\Dendri"
$shortcut = Join-Path ([Environment]::GetFolderPath("Programs")) "Dendri.lnk"
$entry = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Dendri"
$release = Join-Path ([IO.Path]::GetTempPath()) "dendri-install-check"
$zip = Join-Path $release "dendri-windows-x64.zip"
$sums = Join-Path $release "SHA256SUMS"

function Assert([bool]$holds, [string]$what) {
    if (-not $holds) { throw "Not so: $what" }
    Write-Host "ok: $what"
}

New-Item -ItemType Directory -Force $release | Out-Null
$built = "target/$Target/release"
Compress-Archive -Force -CompressionLevel Fastest -Path "$built/dendri.exe", "$built/dendri-bridge.exe", $VoiceDir, "licenses" -DestinationPath $zip
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()

# Windows PowerShell, which every Windows has, and not the newer one this check runs in.
function Install { powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File $install -From $release | Out-Host; $LASTEXITCODE }

Set-Content $sums "$('0' * 64)  dendri-windows-x64.zip"
Assert ((Install) -ne 0) "a download that does not match its SHA-256 is refused"
Assert (-not (Test-Path $folder)) "nothing is installed then"

Set-Content $sums "$hash  dendri-windows-x64.zip"
Assert ((Install) -eq 0) "the release installs"
foreach ($part in "dendri.exe", "dendri-bridge.exe", "voice\voice.toml", "licenses\Urbanist.txt", "uninstall.ps1") {
    Assert (Test-Path (Join-Path $folder $part)) "$part is in place"
}
Assert (Test-Path $shortcut) "Dendri is in the Start menu"
Assert ((Get-ItemProperty $entry).DisplayName -eq "Dendri") "Dendri is in Settings > Apps"

$before = Start-Process (Join-Path $folder "dendri.exe") -PassThru
Start-Sleep -Seconds 5
Assert (-not $before.HasExited) "the installed copy runs"
Assert ((Install) -eq 0) "an update installs over a running Dendri"
Assert $before.HasExited "the old copy was closed"
Start-Sleep -Seconds 5
$after = @(Get-Process dendri | Where-Object { $_.Path -eq (Join-Path $folder "dendri.exe") })
Assert ($after.Count -gt 0) "Dendri runs again after the update"
Assert (-not (Test-Path "$folder.old") -and -not (Test-Path "$folder.new")) "no leftovers beside it"

# Exactly what Settings > Apps runs.
cmd.exe /c (Get-ItemProperty $entry).UninstallString
Assert ($LASTEXITCODE -eq 0) "it uninstalls"
foreach ($item in $folder, $shortcut, $entry) { Assert (-not (Test-Path $item)) "$item is gone" }
Remove-Item -Recurse -Force $release
