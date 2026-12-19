<#
    Builds an unsigned MSIX from a release build.

    The Microsoft Store signs the package when it is published, so Store uploads
    stay unsigned. To install a local build for testing, sign it with your own
    test certificate first (signtool sign /fd SHA256 /f cert.pfx Dendri.msix).

    Identity values come from Partner Center (Product identity page) through
    these environment variables. Without them a local test identity is used:
      DENDRI_MSIX_IDENTITY_NAME, DENDRI_MSIX_PUBLISHER, DENDRI_MSIX_PUBLISHER_DISPLAY_NAME
#>
param(
    [string]$Target = "x86_64-pc-windows-msvc",
    [string]$OutDir = "dist",
    # Dendri's own voice, filled by: python tools/voice/fetch.py --into target/voice
    [string]$VoiceDir = "target\voice"
)

$ErrorActionPreference = "Stop"
$Root = Resolve-Path (Join-Path $PSScriptRoot "..\..")
$PackagingDir = $PSScriptRoot

function Get-WorkspaceVersion {
    $manifest = Get-Content (Join-Path $Root "Cargo.toml") -Raw
    $match = [regex]::Match($manifest, '(?ms)^\[workspace\.package\].*?^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"')
    if (-not $match.Success) {
        throw "Could not read the version from [workspace.package] in Cargo.toml"
    }
    # The Store wants four parts and reserves the last one, so it is always 0.
    return "$($match.Groups[1].Value).$($match.Groups[2].Value).$($match.Groups[3].Value).0"
}

function Get-PackageArch([string]$RustTarget) {
    switch -Wildcard ($RustTarget) {
        "x86_64-*" { return "x64" }
        "aarch64-*" { return "arm64" }
        default { throw "No MSIX architecture for target $RustTarget" }
    }
}

function Get-EnvOrDefault([string]$Name, [string]$Default) {
    $value = [Environment]::GetEnvironmentVariable($Name)
    if ([string]::IsNullOrWhiteSpace($value)) { return $Default }
    return $value
}

function Find-MakeAppx {
    $kits = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin"
    $tool = Get-ChildItem -Path $kits -Filter makeappx.exe -Recurse -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -match '\\x64\\makeappx\.exe$' } |
        Sort-Object FullName |
        Select-Object -Last 1
    if (-not $tool) {
        throw "makeappx.exe not found. Install the Windows SDK."
    }
    return $tool.FullName
}

$Version = Get-WorkspaceVersion
$Arch = Get-PackageArch $Target
$Values = @{
    "IDENTITY_NAME"          = Get-EnvOrDefault "DENDRI_MSIX_IDENTITY_NAME" "Dendri.LocalTest"
    "PUBLISHER"              = Get-EnvOrDefault "DENDRI_MSIX_PUBLISHER" "CN=DendriLocalTest"
    "PUBLISHER_DISPLAY_NAME" = Get-EnvOrDefault "DENDRI_MSIX_PUBLISHER_DISPLAY_NAME" "Dendri local test"
    "VERSION"                = $Version
    "ARCH"                   = $Arch
}

$BuildDir = Join-Path $Root "target\$Target\release"
$Stage = Join-Path $Root "target\msix-stage\$Arch"
if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
New-Item -ItemType Directory -Force -Path $Stage | Out-Null

foreach ($exe in @("dendri.exe", "dendri-bridge.exe")) {
    $source = Join-Path $BuildDir $exe
    if (-not (Test-Path $source)) {
        throw "$exe is missing. Run: cargo build --release --locked --target $Target -p dendri -p dendri-agent"
    }
    Copy-Item $source $Stage
}
Copy-Item -Recurse (Join-Path $PackagingDir "Assets") (Join-Path $Stage "Assets")
$Voice = Join-Path $Root $VoiceDir
if (-not (Test-Path (Join-Path $Voice "voice.toml"))) {
    throw "Dendri's voice is missing from $Voice. Run: python tools/voice/fetch.py --into $VoiceDir"
}
Copy-Item -Recurse $Voice (Join-Path $Stage "voice")

$manifest = Get-Content (Join-Path $PackagingDir "AppxManifest.xml") -Raw
foreach ($key in $Values.Keys) {
    $manifest = $manifest.Replace("`$($key)", [System.Security.SecurityElement]::Escape($Values[$key]))
}
if ($manifest -match '\$\([A-Z_]+\)') {
    throw "AppxManifest.xml still has an unfilled value: $($Matches[0])"
}
Set-Content -Path (Join-Path $Stage "AppxManifest.xml") -Value $manifest -Encoding UTF8

New-Item -ItemType Directory -Force -Path (Join-Path $Root $OutDir) | Out-Null
$Package = Join-Path $Root "$OutDir\Dendri_$($Version)_$Arch.msix"
& (Find-MakeAppx) pack /d $Stage /p $Package /o
if ($LASTEXITCODE -ne 0) { throw "makeappx failed with exit code $LASTEXITCODE" }
Write-Host "Built $Package"
