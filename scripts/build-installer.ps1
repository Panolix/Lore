# Build the per-user Windows Inno Setup installer and its SHA256SUMS.txt.
# Portable staging still happens in dist, but no portable zip is produced or
# published as a release asset by this script.
#
#   powershell -ExecutionPolicy Bypass -File scripts/build-installer.ps1
#   powershell -ExecutionPolicy Bypass -File scripts/build-installer.ps1 -SkipBuild

param(
    [string]$Version = "",
    [string]$OutDir = "dist",
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
    $workspaceVersion = (Select-String -Path "Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' |
        Select-Object -First 1).Matches[0].Groups[1].Value
    if (-not $workspaceVersion) { throw "could not read workspace version from Cargo.toml" }
    if (-not $Version) {
        $Version = $workspaceVersion
    } elseif ($Version -ne $workspaceVersion) {
        throw "Version '$Version' does not match Cargo.toml '$workspaceVersion'; bump the workspace version first."
    }

    $packArgs = @{ Version = $Version; OutDir = $OutDir; SkipZip = $true }
    if ($SkipBuild) { $packArgs.SkipBuild = $true }
    $global:LASTEXITCODE = 0
    & "$PSScriptRoot\package-windows.ps1" @packArgs
    if ($LASTEXITCODE -ne 0) { throw "portable packaging failed" }

    $iscc = $null
    $cmd = Get-Command iscc -ErrorAction SilentlyContinue
    if ($cmd) {
        $iscc = $cmd.Source
    } else {
        foreach ($candidate in @(
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
            "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
            "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
        )) {
            if (Test-Path $candidate) {
                $iscc = $candidate
                break
            }
        }
    }
    if (-not $iscc) {
        throw "Inno Setup 6 (ISCC.exe) not found. Install Inno Setup 6 or run the GitHub Actions release workflow."
    }

    $stage = (Resolve-Path (Join-Path $OutDir "Lore-$Version-windows-x64")).Path
    $outPath = (Resolve-Path $OutDir).Path
    & $iscc "/DAppVersion=$Version" "/DStageDir=$stage" "/DOutputDir=$outPath" "installer\Lore.iss"
    if ($LASTEXITCODE -ne 0) { throw "Inno Setup compilation failed" }

    $setupName = "Lore-$Version-windows-x64-setup.exe"
    $setup = Join-Path $OutDir $setupName
    $hash = (Get-FileHash -Algorithm SHA256 $setup).Hash.ToLowerInvariant()
    $checksumPath = Join-Path $OutDir "SHA256SUMS.txt"
    "$hash  $setupName" | Set-Content -Path $checksumPath -Encoding ascii
    Write-Output "installer: $setup"
    Write-Output "sha256:    $hash"
    Write-Output "checksums: $checksumPath"
} finally {
    Pop-Location
}
