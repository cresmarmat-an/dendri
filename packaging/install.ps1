<#
.SYNOPSIS
    Installs Dendri for the current user, or updates it. No administrator rights needed.
.DESCRIPTION
    Downloads the newest release from GitHub, checks it against the release's
    SHA-256, puts it in %LOCALAPPDATA%\Programs\Dendri and adds Dendri to the
    Start menu and to Settings > Apps, where it can be uninstalled. Settings, notes and
    history are kept elsewhere and stay through updates and uninstalling.

    irm https://raw.githubusercontent.com/cresmarmat-an/dendri/main/packaging/install.ps1 | iex
.PARAMETER Tag
    The release to install, such as v0.1.2. The newest one when left out.
.PARAMETER From
    A folder with a release's zip and SHA256SUMS, to install without downloading.
.PARAMETER Uninstall
    Removes Dendri again.
#>
param(
    [string]$Tag,
    [string]$From,
    [switch]$Uninstall
)

function Install-Dendri([string]$Tag, [string]$From) {
    $ErrorActionPreference = "Stop"
    # Windows PowerShell draws a progress bar for every few bytes, which makes a download many times slower.
    $ProgressPreference = "SilentlyContinue"
    $repository = "cresmarmat-an/dendri"
    $zipName = "dendri-windows-x64.zip"
    $parts = @("dendri.exe", "dendri-bridge.exe", "voice\voice.toml")
    $folder = Join-Path $env:LOCALAPPDATA "Programs\Dendri"
    $fresh = "$folder.new"
    $previous = "$folder.old"

    if (-not [Environment]::Is64BitOperatingSystem) { throw "Dendri needs 64-bit Windows." }

    $work = Join-Path ([IO.Path]::GetTempPath()) ("dendri-" + [Guid]::NewGuid())
    New-Item -ItemType Directory -Path $work | Out-Null
    try {
        if ($From) {
            Copy-Item (Join-Path $From $zipName), (Join-Path $From "SHA256SUMS") $work
        } else {
            # Windows PowerShell may not offer GitHub the TLS version it asks for by itself.
            [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
            if (-not $Tag) {
                $Tag = (Invoke-RestMethod "https://api.github.com/repos/$repository/releases/latest").tag_name
            }
            Write-Host "Downloading Dendri $Tag"
            foreach ($name in $zipName, "SHA256SUMS") {
                Invoke-WebRequest -UseBasicParsing "https://github.com/$repository/releases/download/$Tag/$name" -OutFile (Join-Path $work $name)
            }
        }

        $zip = Join-Path $work $zipName
        $line = Get-Content (Join-Path $work "SHA256SUMS") | Where-Object { ($_ -split "\s+\*?", 2)[1] -eq $zipName }
        if (-not $line) { throw "The release has no SHA-256 for $zipName, so it was not installed." }
        $expected = ($line -split "\s+")[0]
        $found = (Get-FileHash $zip -Algorithm SHA256).Hash
        if ($found -ne $expected) { throw "The download does not match the release's SHA-256, so it was not installed. Try again." }

        # The new version is whole and in place beside the old one before the old one is touched.
        foreach ($leftover in $fresh, $previous) {
            if (Test-Path $leftover) { Remove-Item -Recurse -Force $leftover }
        }
        Expand-Archive $zip $fresh
        foreach ($part in $parts) {
            if (-not (Test-Path (Join-Path $fresh $part))) { throw "The release is missing $part, so it was not installed." }
        }
        Set-Content -Path (Join-Path $fresh "uninstall.ps1") -Encoding UTF8 -Value "$(${function:Uninstall-Dendri})"

        $wasRunning = Stop-Dendri $folder
        if (Test-Path $folder) { Rename-Item $folder (Split-Path -Leaf $previous) }
        try {
            Rename-Item $fresh (Split-Path -Leaf $folder)
        } catch {
            if (Test-Path $previous) { Rename-Item $previous (Split-Path -Leaf $folder) }
            throw
        }
        if (Test-Path $previous) { Remove-Item -Recurse -Force $previous -ErrorAction SilentlyContinue }
    } finally {
        Remove-Item -Recurse -Force $work
    }

    $exe = Join-Path $folder "dendri.exe"
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut((Join-Path ([Environment]::GetFolderPath("Programs")) "Dendri.lnk"))
    $shortcut.TargetPath = $exe
    $shortcut.WorkingDirectory = $folder
    $shortcut.Save()

    $entry = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Dendri"
    $size = (Get-ChildItem -Recurse -File $folder | Measure-Object Length -Sum).Sum
    New-Item -Path $entry -Force | Out-Null
    @{
        DisplayName     = "Dendri"
        DisplayIcon     = $exe
        DisplayVersion  = "$((Get-Item $exe).VersionInfo.ProductVersion)"
        Publisher       = "Cresmar Mat-an"
        InstallLocation = $folder
        UninstallString = "powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File `"$(Join-Path $folder 'uninstall.ps1')`""
    }.GetEnumerator() | ForEach-Object { Set-ItemProperty -Path $entry -Name $_.Key -Value $_.Value }
    foreach ($name in "NoModify", "NoRepair") { Set-ItemProperty -Path $entry -Name $name -Value 1 -Type DWord }
    Set-ItemProperty -Path $entry -Name "EstimatedSize" -Value ([int]($size / 1KB)) -Type DWord

    if ($wasRunning) { Start-Process $exe }
    Write-Host "Dendri is installed. Open it from the Start menu."
}

# Closes the copy of Dendri in $folder and returns whether it was running.
function Stop-Dendri([string]$folder) {
    $running = @(Get-Process -Name "dendri", "dendri-bridge" -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and $_.Path.StartsWith("$folder\", [StringComparison]::OrdinalIgnoreCase) })
    if ($running.Count -eq 0) { return $false }
    Write-Host "Closing Dendri"
    $running | Stop-Process -Force
    $running | Wait-Process -Timeout 15
    return [bool]($running | Where-Object { $_.Name -eq "dendri" })
}

# Also saved beside Dendri as uninstall.ps1, so it uses nothing else from this file.
function Uninstall-Dendri {
    $ErrorActionPreference = "Stop"
    $folder = Join-Path $env:LOCALAPPDATA "Programs\Dendri"
    $running = @(Get-Process -Name "dendri", "dendri-bridge" -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and $_.Path.StartsWith("$folder\", [StringComparison]::OrdinalIgnoreCase) })
    if ($running.Count -gt 0) {
        $running | Stop-Process -Force
        $running | Wait-Process -Timeout 15
    }
    $shortcut = Join-Path ([Environment]::GetFolderPath("Programs")) "Dendri.lnk"
    $entry = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Dendri"
    foreach ($item in $folder, $shortcut, $entry) {
        if (Test-Path $item) { Remove-Item -Recurse -Force $item }
    }
    Write-Host "Dendri is uninstalled. Your settings, notes and history are still in $env:APPDATA\Cresmar\Dendri and $env:LOCALAPPDATA\Cresmar\Dendri; delete those folders to remove them too."
}

if ($Uninstall) { Uninstall-Dendri } else { Install-Dendri -Tag $Tag -From $From }
