<#
    Builds an unsigned MSIX from a release build.

    The Microsoft Store signs the package when it is published, so Store uploads
    stay unsigned. To install a local build for testing, sign it with your own
    test certificate first (signtool sign /fd SHA256 /f cert.pfx Dendri.msix).

    The identity values are the ones on Partner Center's Product identity page,
    kept in identity.json beside this script, so every build matches the Store.
    To sign a local build with a test certificate of your own, these
    environment variables replace them for that build only:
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

function Find-SdkTool([string]$Name) {
    $kits = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin"
    $tool = Get-ChildItem -Path $kits -Filter $Name -Recurse -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -match "\\x64\\$([regex]::Escape($Name))$" } |
        Sort-Object FullName |
        Select-Object -Last 1
    if (-not $tool) {
        throw "$Name not found. Install the Windows SDK."
    }
    return $tool.FullName
}

<#
    Builds resources.pri, the index Windows reads to pick each logo's scale or
    target size. Without it the qualified names in Assets mean nothing, and
    Windows draws the icon on a square of the accent color.
#>
function New-ResourceIndex([string]$Stage) {
    $makepri = Find-SdkTool "makepri.exe"
    $config = Join-Path ([System.IO.Path]::GetTempPath()) "dendri-priconfig.xml"
    & $makepri createconfig /cf $config /dq en-US /pv 10.0.0 /o
    if ($LASTEXITCODE -ne 0) { throw "makepri createconfig failed with exit code $LASTEXITCODE" }
    <#
        The default config splits scales into resources.scale-N.pri files meant
        for resource packs in a bundle. Dendri ships one MSIX, where those files
        are never read and every tile would fall back to its 100% picture, so
        every scale goes into the one index.
    #>
    [xml]$settings = Get-Content $config -Raw
    foreach ($packaging in @($settings.SelectNodes("//packaging"))) {
        [void]$packaging.ParentNode.RemoveChild($packaging)
    }
    $settings.Save($config)
    & $makepri new /pr $Stage /cf $config /mn (Join-Path $Stage "AppxManifest.xml") /of (Join-Path $Stage "resources.pri") /o
    if ($LASTEXITCODE -ne 0) { throw "makepri new failed with exit code $LASTEXITCODE" }
    Remove-Item $config
    # The taskbar reads the unplated logos and high-DPI tiles the larger scales, so the index must hold both.
    $dump = Join-Path ([System.IO.Path]::GetTempPath()) "dendri-pri-dump.xml"
    & $makepri dump /if (Join-Path $Stage "resources.pri") /of $dump /o
    if ($LASTEXITCODE -ne 0) { throw "makepri dump failed with exit code $LASTEXITCODE" }
    foreach ($logo in @("Square44x44Logo.targetsize-24_altform-unplated.png", "Square150x150Logo.scale-200.png")) {
        if (-not (Select-String -Path $dump -SimpleMatch $logo -Quiet)) {
            throw "resources.pri does not list $logo"
        }
    }
    Remove-Item $dump
    $split = @(Get-ChildItem $Stage -File | Where-Object { $_.Name -match '^resources\..+\.pri$' })
    if ($split.Count -gt 0) {
        throw "makepri split the index into $($split.Name -join ', '), which a single MSIX never reads"
    }
}

function Read-StoreIdentity {
    $file = Join-Path $PackagingDir "identity.json"
    $identity = Get-Content $file -Raw | ConvertFrom-Json
    foreach ($key in @("IDENTITY_NAME", "PUBLISHER", "PUBLISHER_DISPLAY_NAME")) {
        if ([string]::IsNullOrWhiteSpace($identity.$key)) {
            throw "identity.json has no $key. Copy it from Partner Center, Product identity."
        }
    }
    return $identity
}

$Version = Get-WorkspaceVersion
$Arch = Get-PackageArch $Target
$Store = Read-StoreIdentity
$Values = @{
    "IDENTITY_NAME"          = Get-EnvOrDefault "DENDRI_MSIX_IDENTITY_NAME" $Store.IDENTITY_NAME
    "PUBLISHER"              = Get-EnvOrDefault "DENDRI_MSIX_PUBLISHER" $Store.PUBLISHER
    "PUBLISHER_DISPLAY_NAME" = Get-EnvOrDefault "DENDRI_MSIX_PUBLISHER_DISPLAY_NAME" $Store.PUBLISHER_DISPLAY_NAME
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
# The licenses of the fonts inside dendri.exe, which must travel with them.
Copy-Item -Recurse (Join-Path $Root "licenses") (Join-Path $Stage "licenses")

$manifest = Get-Content (Join-Path $PackagingDir "AppxManifest.xml") -Raw
foreach ($key in $Values.Keys) {
    $manifest = $manifest.Replace("`$($key)", [System.Security.SecurityElement]::Escape($Values[$key]))
}
if ($manifest -match '\$\([A-Z_]+\)') {
    throw "AppxManifest.xml still has an unfilled value: $($Matches[0])"
}
# The Store rejects a package whose identity differs from Partner Center's, so check the filled manifest.
$filled = [xml]$manifest
$checks = @{
    "Identity Name"          = @($filled.Package.Identity.Name, $Values.IDENTITY_NAME)
    "Identity Publisher"     = @($filled.Package.Identity.Publisher, $Values.PUBLISHER)
    "PublisherDisplayName"   = @($filled.Package.Properties.PublisherDisplayName, $Values.PUBLISHER_DISPLAY_NAME)
    "Version"                = @($filled.Package.Identity.Version, $Values.VERSION)
}
foreach ($name in $checks.Keys) {
    if ($checks[$name][0] -ne $checks[$name][1]) {
        throw "The package's $name is '$($checks[$name][0])', expected '$($checks[$name][1])'"
    }
}
Write-Host "Package identity: $($Values.IDENTITY_NAME), $($Values.PUBLISHER), $($Values.PUBLISHER_DISPLAY_NAME), $Version"
Set-Content -Path (Join-Path $Stage "AppxManifest.xml") -Value $manifest -Encoding UTF8
New-ResourceIndex $Stage

New-Item -ItemType Directory -Force -Path (Join-Path $Root $OutDir) | Out-Null
$Package = Join-Path $Root "$OutDir\Dendri_$($Version)_$Arch.msix"
& (Find-SdkTool "makeappx.exe") pack /d $Stage /p $Package /o
if ($LASTEXITCODE -ne 0) { throw "makeappx failed with exit code $LASTEXITCODE" }
Write-Host "Built $Package"
