# Build a portable Windows folder and zip. This is a staging script, not an
# installer: Python, llama.cpp, models and Tesseract remain user-installed.
#
#   powershell -ExecutionPolicy Bypass -File scripts/package-windows.ps1
#   powershell -ExecutionPolicy Bypass -File scripts/package-windows.ps1 -Version 1.0.0
#
# The output is a portable build for local use or packaging. Python, PyMuPDF,
# llama.cpp, models and Tesseract remain user-installed. See docs/LICENSING.md.

param(
    [string]$Version = "",
    [string]$OutDir = "dist",
    [switch]$SkipBuild,
    [switch]$SkipZip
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

    if (-not $SkipBuild) {
        cargo build --release --locked -p lore-cli -p lore-app
        if ($LASTEXITCODE -ne 0) { throw "release build failed" }
    }

    $stage = Join-Path $OutDir "Lore-$Version-windows-x64"
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
    New-Item -ItemType Directory -Force $stage | Out-Null

    Copy-Item "target\release\lore.exe" $stage
    Copy-Item "target\release\lore-app.exe" $stage
    Copy-Item "crates\lore-app\assets\lore.ico" $stage
    Copy-Item "README.md","LICENSE","LICENSE-APACHE","LICENSE-MIT","NOTICE","THIRD_PARTY_LICENSES.md" $stage
    Copy-Item "licenses" (Join-Path $stage "licenses") -Recurse
    Copy-Item "docs" (Join-Path $stage "docs") -Recurse
    Copy-Item "sidecar" (Join-Path $stage "sidecar") -Recurse
    Get-ChildItem (Join-Path $stage "sidecar") -Recurse -Directory -Filter "__pycache__" |
        Remove-Item -Recurse -Force
    Get-ChildItem (Join-Path $stage "sidecar") -Recurse -File -Include "*.pyc" |
        Remove-Item -Force
    New-Item -ItemType Directory -Force (Join-Path $stage "scripts") | Out-Null
    Copy-Item "scripts\fetch-llama.ps1","scripts\fetch-tessdata.ps1","scripts\install-docling.ps1" `
        (Join-Path $stage "scripts")

    $run = @"
Lore $Version - portable Windows build

Requirements
  1. Python 3.11+ on PATH (PyMuPDF 2.2 requires 3.11+).
  2. python -m pip install -r sidecar\requirements.txt
  3. Optional but recommended: install Docling and its OCR environment:
       powershell -ExecutionPolicy Bypass -File scripts\install-docling.ps1 -Persist
  4. Tesseract 5 for OCR (German/English language data is bundled in
     sidecar\tessdata; scripts\fetch-tessdata.ps1 can add custom data).
  5. Optional local models are not bundled:
       lore models list
       lore models pull <id>
  6. llama.cpp is installed from the app: Models → llama.cpp runtime →
     Download. Portable/CLI-only setups can still run:
       powershell -ExecutionPolicy Bypass -File scripts\fetch-llama.ps1

Quick start
  .\lore.exe --vault .\vault init
  .\lore.exe --vault .\vault doctor
  .\lore.exe --vault .\vault add material.pdf --subject English --grade 9 --type book
  .\lore-app.exe

Private data
  The vault folder is not included. Publisher materials, model weights, logs,
  generated media and .lore caches must not be redistributed.

Licensing
  Lore's own code is MIT OR Apache-2.0. Python, PyMuPDF, llama.cpp, models and
  Tesseract are not included in this folder. PyMuPDF is installed separately and
  is licensed under AGPL-3.0 or the Artifex commercial license; review
  docs\LICENSING.md before redistributing modified builds.
"@
    Set-Content -Path (Join-Path $stage "RUN.txt") -Value $run -Encoding utf8

    $candidate = @"
BUILD NOTICE

This folder was built from the Lore source tree.
Lore's own source is MIT OR Apache-2.0. This package does not include Python,
PyMuPDF/MuPDF, model weights, Tesseract, a vault or publisher material.
PyMuPDF is installed separately and is licensed under AGPL-3.0 or the Artifex
commercial license. See docs\LICENSING.md and THIRD_PARTY_LICENSES.md before
redistributing modified builds.

Version: $Version
Built:   $(Get-Date -Format o)
"@
    Set-Content -Path (Join-Path $stage "BUILD-NOTICE.txt") -Value $candidate -Encoding utf8

    Write-Output "staged: $stage"
    if (-not $SkipZip) {
        $zip = Join-Path $OutDir "Lore-$Version-windows-x64.zip"
        if (Test-Path $zip) { Remove-Item -Force $zip }
        Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip -CompressionLevel Optimal
        $hash = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLowerInvariant()
        Write-Output "zip:    $zip"
        Write-Output "sha256: $hash"
    }
} finally {
    Pop-Location
}
