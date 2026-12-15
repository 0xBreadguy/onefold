# Install a prebuilt kith binary from GitHub Releases on Windows with SHA-256 verification.
#
# Usage:
#   irm https://raw.githubusercontent.com/0xBreadguy/kith/v0.2.1/scripts/install.ps1 | iex
#
# Optional environment overrides:
#   $env:KITH_VERSION     = "v0.2.1"
#   $env:KITH_INSTALL_DIR = "$env:LOCALAPPDATA\kith\bin"

$ErrorActionPreference = "Stop"

$Repo = "0xBreadguy/kith"
$Version = if ($env:KITH_VERSION) { $env:KITH_VERSION } else { "v0.2.1" }
$InstallDir = if ($env:KITH_INSTALL_DIR) { $env:KITH_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "kith\bin" }

if ([Environment]::Is64BitOperatingSystem -ne $true) {
    throw "kith prebuilt Windows binaries require 64-bit Windows (x86_64)."
}

$Target = "x86_64-pc-windows-msvc"
$Archive = "kith-$Version-$Target.zip"
$BaseUrl = "https://github.com/$Repo/releases/download/$Version"

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("kith-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $TmpDir -Force | Out-Null

try {
    $ArchivePath = Join-Path $TmpDir $Archive
    $SumsPath = Join-Path $TmpDir "SHA256SUMS.txt"

    Write-Host "Downloading $Archive..."
    Invoke-WebRequest -Uri "$BaseUrl/$Archive" -OutFile $ArchivePath -UseBasicParsing
    Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS.txt" -OutFile $SumsPath -UseBasicParsing

    $Expected = $null
    foreach ($Line in Get-Content -Path $SumsPath) {
        if ($Line -match '^([0-9a-fA-F]{64})\s+\*?(.+)$') {
            if ($Matches[2].Trim() -eq $Archive) {
                $Expected = $Matches[1].ToLowerInvariant()
                break
            }
        }
    }
    if (-not $Expected) {
        throw "Checksum entry for $Archive not found in SHA256SUMS.txt"
    }

    $Actual = (Get-FileHash -Path $ArchivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($Actual -ne $Expected) {
        throw "SHA-256 mismatch for $Archive (expected $Expected, got $Actual)"
    }
    Write-Host "Verified SHA-256: $Actual"

    $ExtractDir = Join-Path $TmpDir "extract"
    Expand-Archive -Path $ArchivePath -DestinationPath $ExtractDir -Force

    $SrcBin = Join-Path $ExtractDir "kith-$Version-$Target\kith.exe"
    if (-not (Test-Path -Path $SrcBin -PathType Leaf)) {
        throw "Archive did not contain expected binary: $SrcBin"
    }

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    $DestBin = Join-Path $InstallDir "kith.exe"
    Copy-Item -Path $SrcBin -Destination $DestBin -Force

    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $PathParts = if ($UserPath) { $UserPath -split ';' } else { @() }
    if ($PathParts -notcontains $InstallDir) {
        $NewUserPath = if ($UserPath) { "$UserPath;$InstallDir" } else { $InstallDir }
        [Environment]::SetEnvironmentVariable("Path", $NewUserPath, "User")
        $env:Path = "$env:Path;$InstallDir"
        Write-Host "Added $InstallDir to your user PATH (restart existing terminals to pick it up)."
    }

    $InstalledVer = & $DestBin --version
    Write-Host "Installed $InstalledVer"
    Write-Host "Location:  $DestBin"
}
finally {
    if (Test-Path -Path $TmpDir) {
        Remove-Item -Path $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
