[CmdletBinding()]
param(
    [string] $Version = "latest",
    [string] $InstallDir = ""
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$repository = if ($env:AER_REPOSITORY) { $env:AER_REPOSITORY } else { "yorkart/aer" }
if ($repository -notmatch "^[^/]+/[^/]+$") {
    throw "AER_REPOSITORY must use the owner/repository form"
}

if ([string]::IsNullOrWhiteSpace($InstallDir)) {
    if ([string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
        throw "LOCALAPPDATA is not set; pass -InstallDir explicitly"
    }
    $InstallDir = Join-Path $env:LOCALAPPDATA "Programs\aer\bin"
}
$InstallDir = [System.IO.Path]::GetFullPath($InstallDir)

if (-not [System.Runtime.InteropServices.RuntimeInformation]::IsOSPlatform(
        [System.Runtime.InteropServices.OSPlatform]::Windows
    )) {
    throw "This installer only supports Windows"
}

Write-Warning (
    "Windows support is experimental; the current AER CLI does not enable " +
    "the Windows restricted-token sandbox."
)

switch ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()) {
    "X64" {
        $target = "x86_64-pc-windows-msvc"
    }
    "Arm64" {
        $target = "aarch64-pc-windows-msvc"
    }
    default {
        throw "Unsupported CPU architecture: $([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture)"
    }
}

if ($Version -eq "latest") {
    $releasePath = "latest/download"
} else {
    $Version = $Version -replace '^v', ''
    if ($Version -notmatch '^[0-9A-Za-z][0-9A-Za-z.-]*$') {
        throw "Invalid version: $Version"
    }
    $releasePath = "download/v$Version"
}

$asset = "aer-$target.zip"
$baseUrl = "https://github.com/$repository/releases/$releasePath"
$tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("aer-install-" + [guid]::NewGuid())
$archive = Join-Path $tempDir $asset
$checksums = Join-Path $tempDir "SHA256SUMS"
$extractDir = Join-Path $tempDir "extract"

try {
    New-Item -ItemType Directory -Path $tempDir | Out-Null

    Write-Host "Downloading $asset..."
    Invoke-WebRequest -UseBasicParsing -Uri "$baseUrl/$asset" -OutFile $archive
    Invoke-WebRequest -UseBasicParsing -Uri "$baseUrl/SHA256SUMS" -OutFile $checksums

    $escapedAsset = [regex]::Escape($asset)
    $checksumLine = Get-Content -LiteralPath $checksums |
        Where-Object { $_ -match "^[0-9a-fA-F]{64}\s+\*?$escapedAsset$" } |
        Select-Object -First 1
    if (-not $checksumLine) {
        throw "SHA256SUMS does not contain $asset"
    }

    $expectedChecksum = ($checksumLine -split '\s+')[0].ToLowerInvariant()
    $actualChecksum = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actualChecksum -ne $expectedChecksum) {
        throw "Checksum verification failed for $asset"
    }

    New-Item -ItemType Directory -Path $extractDir | Out-Null
    Expand-Archive -LiteralPath $archive -DestinationPath $extractDir
    $source = Join-Path $extractDir "aer-$target\aer.exe"
    if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {
        throw "The release archive does not contain aer.exe"
    }

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    $destination = Join-Path $InstallDir "aer.exe"
    Copy-Item -LiteralPath $source -Destination $destination -Force

    $normalizedInstallDir = $InstallDir.TrimEnd('\')
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $pathEntries = @(
        $userPath -split ';' |
            Where-Object { -not [string]::IsNullOrWhiteSpace($_) } |
            ForEach-Object { $_.Trim().TrimEnd('\') }
    )
    if ($pathEntries -notcontains $normalizedInstallDir) {
        $newUserPath = if ([string]::IsNullOrWhiteSpace($userPath)) {
            $InstallDir
        } else {
            "$userPath;$InstallDir"
        }
        [Environment]::SetEnvironmentVariable("Path", $newUserPath, "User")
        Write-Host "Added $InstallDir to the user PATH. Open a new terminal to use it."
    }

    if (($env:Path -split ';') -notcontains $InstallDir) {
        $env:Path = "$InstallDir;$env:Path"
    }

    $installedVersion = & $destination --version
    if ($LASTEXITCODE -ne 0) {
        throw "Installed aer.exe did not pass the version check"
    }
    Write-Host "Installed $installedVersion to $InstallDir"
} finally {
    if (Test-Path -LiteralPath $tempDir) {
        Remove-Item -LiteralPath $tempDir -Recurse -Force
    }
}
