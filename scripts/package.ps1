param(
    [switch]$IncludeLlama,
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$toml = Get-Content Cargo.toml -Raw
$version = [regex]::Match($toml, '(?s)\[workspace\.package\].*?version\s*=\s*"([^"]+)"').Groups[1].Value
if (-not $version) { throw "could not read the workspace version" }

$name = "Lore-$version-windows-x64"
$dist = Join-Path $root "dist\$name"
$zip = Join-Path $root "dist\$name.zip"

if (-not $SkipBuild) {
    cargo build --release --locked -p lore-app -p lore-cli
}

if (Test-Path $dist) { Remove-Item -Recurse -Force $dist }
New-Item -ItemType Directory -Force $dist | Out-Null

Copy-Item -Path @("target\release\lore-app.exe", "target\release\lore.exe") -Destination $dist
Copy-Item -Path @("README.md", "LICENSE", "LICENSE-APACHE", "LICENSE-MIT") -Destination $dist
Copy-Item -Recurse -Path "sidecar" -Destination (Join-Path $dist "sidecar")
Copy-Item -Path @("packaging\lore.desktop", "packaging\lore.svg") -Destination $dist
Copy-Item -Path "scripts\fetch-llama.ps1" -Destination $dist

Get-ChildItem -Path (Join-Path $dist "sidecar") -Recurse -Directory |
    Where-Object { $_.Name -in @("__pycache__", ".venv") } |
    Remove-Item -Recurse -Force

if ($IncludeLlama) {
    if (-not (Test-Path "tools\llama\llama-server.exe")) {
        throw "tools\llama is missing; run scripts/fetch-llama.ps1 first"
    }
    New-Item -ItemType Directory -Force (Join-Path $dist "tools") | Out-Null
    Copy-Item -Recurse -Path "tools\llama" -Destination (Join-Path $dist "tools\llama")
}

$readme = @"
Lore $version — Windows x64 portable build

Requirements
  - Windows 10/11 x64
  - Python 3.10+ with PyMuPDF:  python -m pip install pymupdf
  - Optional: Tesseract for OCR of scanned PDFs
  - Optional: CUDA runtime / llama.cpp binaries for local models

Run
  1. Start lore-app.exe
  2. Create or open a vault
  3. Models are downloaded from the Models screen

llama.cpp binaries are not bundled by default (they are ~650 MB).
Run scripts/fetch-llama.ps1 in the source tree, or copy tools\llama next to
the executable.
"@
Set-Content -Path (Join-Path $dist "RUN.txt") -Value $readme -Encoding UTF8

if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $dist -DestinationPath $zip -CompressionLevel Optimal

$size = [math]::Round((Get-Item $zip).Length / 1MB, 1)
Write-Output "package: $zip ($size MB)"
