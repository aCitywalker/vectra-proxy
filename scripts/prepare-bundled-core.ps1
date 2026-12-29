# Verifies and stages the pinned official Mihomo Windows x64 binary into src-tauri/resources/core/mihomo.exe
# before building the Windows NSIS installer. Fails hard if missing, wrong version, or SHA-256 mismatch.
param(
    [string]$SourceExe = "$env:APPDATA\app.vectra.proxy\core\mihomo.exe"
)

$ErrorActionPreference = "Stop"

$ExpectedVersion = "v1.19.36"
$ExpectedSha256  = "b52a72e207ada0074425e75e7bdf8c0cfdf30d5db507a6d9bc52acd7efa1a74b"
$ProjectRoot     = Split-Path -Parent $PSScriptRoot
$TargetDir       = Join-Path $ProjectRoot "src-tauri\resources\core"
$TargetExe       = Join-Path $TargetDir "mihomo.exe"

New-Item -ItemType Directory -Force -Path $TargetDir | Out-Null

if (-not (Test-Path $TargetExe)) {
    if (Test-Path $SourceExe) {
        Write-Host "Staging verified Mihomo binary from $SourceExe -> $TargetExe"
        Copy-Item -Path $SourceExe -Destination $TargetExe -Force
    } else {
        Write-Error "Bundled Mihomo core missing at $TargetExe (and fallback $SourceExe not found). Place official Mihomo $ExpectedVersion (SHA-256: $ExpectedSha256) at $TargetExe before building."
        exit 1
    }
}

$actualSha256 = (Get-FileHash -Path $TargetExe -Algorithm SHA256).Hash.ToLowerInvariant()
if ($actualSha256 -ne $ExpectedSha256) {
    Write-Error "Bundled Mihomo SHA-256 mismatch!`n  Expected: $ExpectedSha256`n  Actual:   $actualSha256"
    exit 1
}

$versionOut = (& $TargetExe -v | Out-String).Trim()
if ($versionOut -notmatch [regex]::Escape($ExpectedVersion)) {
    Write-Error "Bundled Mihomo version check failed!`n  Expected token: $ExpectedVersion`n  Actual output:  $versionOut"
    exit 1
}

$sizeMB = [math]::Round((Get-Item $TargetExe).Length / 1MB, 2)
Write-Host "Bundled Mihomo verified OK: $versionOut | $sizeMB MB | SHA-256=$actualSha256"
