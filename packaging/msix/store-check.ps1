<#
    Checks the MSIX the way the Store installs it.

    The package is signed with a throwaway test certificate made for the
    Store identity, installed, and Dendri is started from the Start menu
    entry. Then, from a process outside the package, as a CLI such as Claude
    Code runs, the bridge command Dendri hands to CLIs is started and asked
    for Dendri's tools over MCP. The check fails unless the tools come back,
    which is what a CLI model needs to use the computer.

    Dendri writes that command to runtime\claude-mcp.json in its data folder,
which from 0.1.1 is the package's LocalCache folder. For comparison the check
also tries what Dendri 0.1.0 gave CLIs, the bridge inside the package with no
arguments, and reports what that did without failing on it.

    Needs an administrator shell, to trust the test certificate.
#>
param(
    [string]$Target = "x86_64-pc-windows-msvc",
    [string]$OutDir = "dist",
    [int]$StartSeconds = 60,
    [int]$ReplySeconds = 20
)

$ErrorActionPreference = "Stop"
$Root = Resolve-Path (Join-Path $PSScriptRoot "..\..")
$Identity = Get-Content (Join-Path $PSScriptRoot "identity.json") -Raw | ConvertFrom-Json
$AppId = "Dendri"

function Find-SdkTool([string]$Name) {
    $kits = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin"
    $tool = Get-ChildItem -Path $kits -Filter $Name -Recurse -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -match "\\x64\\$([regex]::Escape($Name))$" } |
        Sort-Object FullName |
        Select-Object -Last 1
    if (-not $tool) { throw "$Name not found. Install the Windows SDK." }
    return $tool.FullName
}

function Install-TestPackage([string]$Package) {
    $cert = New-SelfSignedCertificate -Type Custom -Subject $Identity.PUBLISHER `
        -KeyUsage DigitalSignature -FriendlyName "Dendri store check" `
        -CertStoreLocation "Cert:\CurrentUser\My" `
        -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}")
    $pfx = Join-Path $env:RUNNER_TEMP "dendri-store-check.pfx"
    $password = ConvertTo-SecureString -String "store-check" -Force -AsPlainText
    Export-PfxCertificate -Cert $cert -FilePath $pfx -Password $password | Out-Null
    $cer = Join-Path $env:RUNNER_TEMP "dendri-store-check.cer"
    Export-Certificate -Cert $cert -FilePath $cer | Out-Null
    Import-Certificate -FilePath $cer -CertStoreLocation "Cert:\LocalMachine\TrustedPeople" | Out-Null

    $signed = Join-Path $env:RUNNER_TEMP "Dendri-store-check.msix"
    Copy-Item $Package $signed -Force
    & (Find-SdkTool "signtool.exe") sign /fd SHA256 /f $pfx /p "store-check" $signed
    if ($LASTEXITCODE -ne 0) { throw "signtool failed with exit code $LASTEXITCODE" }
    Add-AppxPackage -Path $signed
    return Get-AppxPackage -Name $Identity.IDENTITY_NAME
}

# Where Windows keeps what the packaged Dendri writes under AppData.
function Get-PackageData($Installed) {
    $cache = Join-Path $env:LOCALAPPDATA "Packages\$($Installed.PackageFamilyName)\LocalCache"
    return Join-Path $cache "Local\Cresmar\Dendri\data"
}

function Wait-ForLine([string]$Log, [string]$Line, [int]$Seconds) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $deadline) {
        if ((Test-Path $Log) -and (Select-String -Path $Log -SimpleMatch $Line -Quiet)) { return $true }
        Start-Sleep -Seconds 1
    }
    return $false
}

# The command and arguments a CLI is told to start for Dendri's tools.
function Get-BridgeCommand([string]$Data) {
    $config = Join-Path $Data "runtime\claude-mcp.json"
    if (-not (Test-Path $config)) { return $null }
    $server = (Get-Content $config -Raw | ConvertFrom-Json).mcpServers.dendri
    return @{ Command = $server.command; Args = @($server.args) }
}

# What a tools/list reply holds: the number of tools, or the problem.
function Read-Tools($Outcome) {
    $list = $Outcome.Replies | Where-Object { $_ -match '"id":2' } | Select-Object -First 1
    if (-not $list) { return @{ Count = 0; Problem = "no answer to tools/list. $($Outcome.Errors)" } }
    $tools = ($list | ConvertFrom-Json).result.tools
    if (-not $tools) { return @{ Count = 0; Problem = $list } }
    return @{ Count = $tools.Count; Problem = $null }
}

# Starts the bridge from this shell, outside the package, and asks it for Dendri's tools.
function Request-Tools($Bridge) {
    $start = New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName = $Bridge.Command
    foreach ($arg in $Bridge.Args) { $start.ArgumentList.Add([string]$arg) }
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    try {
        $process = [System.Diagnostics.Process]::Start($start)
    } catch {
        return @{ Replies = @(); Errors = "could not start it: $($_.Exception.Message)" }
    }
    $requests = @(
        '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"store-check","version":"1"}}}',
        '{"jsonrpc":"2.0","method":"notifications/initialized"}',
        '{"jsonrpc":"2.0","id":2,"method":"tools/list"}'
    )
    foreach ($request in $requests) { $process.StandardInput.WriteLine($request) }
    $process.StandardInput.Flush()
    $replies = @()
    $deadline = (Get-Date).AddSeconds($ReplySeconds)
    while ($replies.Count -lt 2 -and (Get-Date) -lt $deadline) {
        $read = $process.StandardOutput.ReadLineAsync()
        $left = [Math]::Max(0, [int]($deadline - (Get-Date)).TotalMilliseconds)
        if (-not $read.Wait($left)) { break }
        if ($null -eq $read.Result) { break }
        $replies += $read.Result
    }
    $process.StandardInput.Close()
    if (-not $process.WaitForExit(5000)) { $process.Kill() }
    $errors = $process.StandardError.ReadToEnd()
    return @{ Replies = $replies; Errors = $errors }
}

$Version = (Select-String -Path (Join-Path $Root "Cargo.toml") -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
$Package = Join-Path $Root "$OutDir\Dendri_$($Version).0_x64.msix"
if (-not (Test-Path $Package)) { throw "No package at $Package. Run pack.ps1 first." }

$Installed = Install-TestPackage $Package
Write-Host "Installed $($Installed.PackageFullName) at $($Installed.InstallLocation)"
$Data = Get-PackageData $Installed
$Log = Join-Path $Data "logs\dendri.log"

# A fresh PC has no Dendri folders yet. Earlier CI steps ran the zip build, so clear what they left.
foreach ($folder in @((Join-Path $env:LOCALAPPDATA "Cresmar\Dendri"), (Join-Path $env:APPDATA "Cresmar\Dendri"))) {
    if (Test-Path $folder) { Remove-Item -Recurse -Force $folder }
}
$RealLog = Join-Path $env:LOCALAPPDATA "Cresmar\Dendri\data\logs\dendri.log"

Start-Process "shell:AppsFolder\$($Installed.PackageFamilyName)!$AppId"
$up = Wait-ForLine $Log "window is up" $StartSeconds
Write-Host "Dendri processes: $((Get-Process -Name 'dendri' -ErrorAction SilentlyContinue | ForEach-Object { $_.Path }) -join ', ')"
Write-Host "Log in the package's LocalCache: $(Test-Path $Log). Log in the real AppData folder: $(Test-Path $RealLog)"
$found = $null
$old = $null
if ($up) {
    $oldBridge = @{ Command = (Join-Path $Installed.InstallLocation "dendri-bridge.exe"); Args = @() }
    $old = Read-Tools (Request-Tools $oldBridge)
    $Bridge = Get-BridgeCommand $Data
    if ($Bridge) {
        Write-Host "Bridge command: $($Bridge.Command) $($Bridge.Args -join ' ')"
        $found = Read-Tools (Request-Tools $Bridge)
    }
}

Write-Host "----- dendri.log -----"
if (Test-Path $Log) { Get-Content $Log | Write-Host } else { Write-Host "No log at $Log" }
Write-Host "----------------------"
Get-Process -Name "dendri" -ErrorAction SilentlyContinue | Stop-Process -Force
# Read now: removing the package removes its folder.
$madeDatabase = Test-Path (Join-Path $Data "dendri.db")
$lostData = (Test-Path $Log) -and (Select-String -Path $Log -SimpleMatch "the saved data could not be opened" -Quiet)
Remove-AppxPackage -Package $Installed.PackageFullName

if (-not $up) { throw "The installed package's window never came up." }
if ($old.Problem) {
    Write-Host "As 0.1.0 set it up, a CLI could not reach Dendri's tools: $($old.Problem)"
} else {
    Write-Host "As 0.1.0 set it up, a CLI reached $($old.Count) tools on this machine."
}
if (-not $madeDatabase) { throw "Dendri made no database for its saved data in $Data." }
if ($lostData) { throw "The packaged Dendri could not open its saved data." }
if (-not $found) { throw "Dendri wrote no MCP config for CLIs at $(Join-Path $Data 'runtime\claude-mcp.json')." }
if ($found.Problem) { throw "A CLI outside the package cannot reach Dendri's tools: $($found.Problem)" }
Write-Host "A CLI outside the package reaches $($found.Count) of Dendri's tools."
