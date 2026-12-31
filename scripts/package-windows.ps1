# Build a self-contained portable Windows folder and zip (used by the Inno
# Setup installer). Bundles standalone Python 3.12 with PyMuPDF + Docling,
# Tesseract 5 with its DLLs and Apache-2.0 tessdata, and the Rust binaries.
# The llama.cpp runtime and GGUF models stay downloadable from the app's
# Models screen.
#
#   powershell -ExecutionPolicy Bypass -File scripts/package-windows.ps1
#   powershell -ExecutionPolicy Bypass -File scripts/package-windows.ps1 -Version 1.0.0
#
# Build machine needs network access and Windows tar.exe + curl.exe (included
# with GitHub windows-latest). See docs/LICENSING.md.

param(
    [string]$Version = "",
    [string]$OutDir = "dist",
    [switch]$SkipBuild,
    [switch]$SkipZip
)

$ErrorActionPreference = "Stop"

function Get-PinnedFile {
    param(
        [string]$Url,
        [string]$Destination,
        [string]$Sha256
    )
    $expected = $Sha256.ToLowerInvariant()
    if (Test-Path -LiteralPath $Destination) {
        $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $Destination).Hash.ToLowerInvariant()
        if ($actual -eq $expected) { return }
        Remove-Item -Force -LiteralPath $Destination
    }
    $parent = Split-Path -Parent $Destination
    if ($parent) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
    $part = "$Destination.part"
    if (Test-Path -LiteralPath $part) { Remove-Item -Force -LiteralPath $part }
    Write-Output "downloading $(Split-Path -Leaf $Destination) ..."
    & curl.exe -L --retry 3 --fail --silent --show-error -o $part $Url
    if ($LASTEXITCODE -ne 0) { throw "Failed to download $Url" }
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $part).Hash.ToLowerInvariant()
    if ($actual -ne $expected) {
        Remove-Item -Force -LiteralPath $part
        throw "SHA-256 mismatch for $Destination (got $actual, expected $expected)"
    }
    Move-Item -Force -LiteralPath $part -Destination $Destination
}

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
    Copy-Item "README.md","LICENSE","NOTICE","COMMERCIAL.md","CLA.md","THIRD_PARTY_LICENSES.md","BINARY-LICENSING.md" $stage
    Copy-Item "licenses" (Join-Path $stage "licenses") -Recurse
    Copy-Item "docs" (Join-Path $stage "docs") -Recurse
    Copy-Item "sidecar" (Join-Path $stage "sidecar") -Recurse
    foreach ($excluded in @(".venv", "venv", "__pycache__", ".pytest_cache")) {
        Get-ChildItem (Join-Path $stage "sidecar") -Recurse -Directory -Filter $excluded -ErrorAction SilentlyContinue |
            Remove-Item -Recurse -Force
    }
    Get-ChildItem (Join-Path $stage "sidecar") -Recurse -File -Include "*.pyc" |
        Remove-Item -Force
    New-Item -ItemType Directory -Force (Join-Path $stage "scripts") | Out-Null
    Copy-Item "scripts\fetch-llama.ps1","scripts\fetch-tessdata.ps1","scripts\install-docling.ps1" `
        (Join-Path $stage "scripts")

    # ------------------------------------------------------- bundled Python
    $cacheDir = Join-Path $OutDir ".cache\windows"
    New-Item -ItemType Directory -Force -Path $cacheDir | Out-Null
    $pythonArchive = Join-Path $cacheDir "cpython-3.12.16+20261215-x86_64-pc-windows-msvc-install_only.tar.gz"
    Get-PinnedFile `
        -Url "https://github.com/astral-sh/python-build-standalone/releases/download/20261215/cpython-3.12.16%2B20261215-x86_64-pc-windows-msvc-install_only.tar.gz" `
        -Destination $pythonArchive `
        -Sha256 "b5bd28026facbca690b9bd546d98e638a1fa9351298de0896f0d31073c4e7a81"
    $pythonTemp = Join-Path $stage ".python-tmp"
    if (Test-Path $pythonTemp) { Remove-Item -Recurse -Force $pythonTemp }
    New-Item -ItemType Directory -Force $pythonTemp | Out-Null
    & tar.exe -x -z -f $pythonArchive -C $pythonTemp
    if ($LASTEXITCODE -ne 0) { throw "Failed to extract bundled Python" }
    $extractedPython = Join-Path $pythonTemp "python"
    if (-not (Test-Path (Join-Path $extractedPython "python.exe"))) {
        throw "Unexpected Python archive layout: python.exe missing"
    }
    Move-Item -LiteralPath $extractedPython -Destination (Join-Path $stage "python")
    Remove-Item -Recurse -Force $pythonTemp
    $bundledPython = Join-Path $stage "python\python.exe"

    $bundleLock = "sidecar\requirements-bundle-win-x64.txt"
    if (-not (Test-Path $bundleLock)) { throw "missing pinned bundle lock $bundleLock" }
    $doclingMatch = Select-String -Path $bundleLock -Pattern '^docling==([0-9][0-9.]*)' |
        Select-Object -First 1
    if (-not $doclingMatch) { throw "could not read the pinned Docling version from $bundleLock" }
    $doclingVersion = $doclingMatch.Matches[0].Groups[1].Value
    $pymupdfMatch = Select-String -Path $bundleLock -Pattern '^pymupdf==([0-9][0-9.]*)' |
        Select-Object -First 1
    if (-not $pymupdfMatch) { throw "could not read the pinned PyMuPDF version from $bundleLock" }
    $pymupdfVersion = $pymupdfMatch.Matches[0].Groups[1].Value
    $env:PIP_CACHE_DIR = Join-Path $cacheDir "pip"
    Write-Output "installing bundled Python packages from $bundleLock (PyMuPDF $pymupdfVersion + Docling $doclingVersion) ..."
    & $bundledPython -m pip install --disable-pip-version-check --no-input --progress-bar off `
        -r $bundleLock
    if ($LASTEXITCODE -ne 0) { throw "bundled Python pip install failed" }
    & $bundledPython -c "import pymupdf, docling; print('bundled python:', pymupdf.__version__, 'docling', docling.__version__)"
    if ($LASTEXITCODE -ne 0) { throw "bundled Python verification failed" }

    # Record the exact Python stack and collect third-party licence notices
    # into licenses\python-stack\ (AGPL corresponding-source and notices).
    $pyLicenses = Join-Path $stage "licenses\python-stack"
    & $bundledPython "scripts\collect_python_licenses.py" $pyLicenses --lock $bundleLock
    if ($LASTEXITCODE -ne 0) { throw "bundled Python licence collection failed" }

    # ---------------------------------------------------- bundled Tesseract
    $tessInstaller = Join-Path $cacheDir "tesseract-ocr-w64-setup-5.5.3.20260724.exe"
    Get-PinnedFile `
        -Url "https://github.com/tesseract-ocr/tesseract/releases/download/5.5.3/tesseract-ocr-w64-setup-5.5.3.20260724.exe" `
        -Destination $tessInstaller `
        -Sha256 "bee9e3434bd94fd65387d9be28cd467a41f61b1275383b55b0f59a1331270ae4"
    $tessBase = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [System.IO.Path]::GetTempPath() }
    $tessTemp = Join-Path $tessBase ("lore-tess-" + [guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force $tessTemp | Out-Null
    # Inno Setup's /D= switch takes a raw path (quoting it becomes part of the
    # path). If TEMP contains spaces, fall back to its 8.3 short path.
    $tessDirArg = $tessTemp
    if ($tessTemp -match '\s') {
        try {
            $short = (& cmd.exe /c "for %I in (`"$tessTemp`") do @echo %~sI" | Select-Object -Last 1)
            if ($short) { $short = $short.Trim() }
            if ($short -and (Test-Path -LiteralPath $short)) { $tessDirArg = $short }
        } catch {
            $tessDirArg = $tessTemp
        }
    }
    $tessArgs = @("/S", "/D=$tessDirArg")
    $tessProc = Start-Process -FilePath $tessInstaller -ArgumentList $tessArgs -Wait -PassThru
    if ($tessProc.ExitCode -ne 0 -or -not (Test-Path (Join-Path $tessTemp "tesseract.exe"))) {
        throw "Silent Tesseract install failed (exit $($tessProc.ExitCode))"
    }
    # Copy rather than Move-Item: TEMP and the repo may be on different drives.
    New-Item -ItemType Directory -Force (Join-Path $stage "tesseract") | Out-Null
    Copy-Item -Path (Join-Path $tessTemp "*") -Destination (Join-Path $stage "tesseract") -Recurse -Force
    Remove-Item -LiteralPath $tessTemp -Recurse -Force -ErrorAction SilentlyContinue

    # ------------------------------------------------ bundled llama.cpp CPU
    # Bundle the pinned CPU runtime so embeddings/reranking work offline right
    # after installation. CUDA 13/12 builds remain downloadable from Models.
    $llamaZipName = "llama-b13171-bin-win-cpu-x64.zip"
    $llamaArchive = Join-Path $cacheDir $llamaZipName
    Get-PinnedFile `
        -Url "https://github.com/ggml-org/llama.cpp/releases/download/b13171/$llamaZipName" `
        -Destination $llamaArchive `
        -Sha256 "5d91f747a77f5418ba825ec7f6b7a51c31fdbada720a51ad6ba3c3982525fbef"
    $llamaTemp = Join-Path $stage ".llama-tmp"
    if (Test-Path $llamaTemp) { Remove-Item -Recurse -Force $llamaTemp }
    New-Item -ItemType Directory -Force $llamaTemp | Out-Null
    Expand-Archive -LiteralPath $llamaArchive -DestinationPath $llamaTemp -Force
    $llamaServer = Get-ChildItem $llamaTemp -Recurse -File -Filter "llama-server.exe" |
        Select-Object -First 1
    if (-not $llamaServer) { throw "Unexpected llama.cpp archive layout: llama-server.exe missing" }
    $llamaDir = Join-Path $stage "tools\llama"
    New-Item -ItemType Directory -Force $llamaDir | Out-Null
    Copy-Item -Path (Join-Path $llamaServer.DirectoryName "*") -Destination $llamaDir -Recurse -Force
    Remove-Item -Recurse -Force $llamaTemp

    & $bundledPython -B "scripts\smoke_package.py" (Join-Path $stage "lore.exe")
    if ($LASTEXITCODE -ne 0) { throw "staged Windows extraction smoke test failed" }

    $run = @"
Lore $Version - self-contained portable Windows build

Bundled in this folder
  - standalone Python 3.12.16 with PyMuPDF $pymupdfVersion and Docling $doclingVersion
  - Tesseract 5.5.3 with DLLs and Apache-2.0 tessdata (deu, eng, osd, configs)
  - llama.cpp b13171 CPU llama-server runtime under tools\llama
  - sidecar sources, scripts, docs, license texts and notices

Downloaded from the app
  - GGUF model weights: Models -> Set up recommended models, or pull ids with
    `lore models pull <id>`
  - optional CUDA 13/CUDA 12 llama.cpp runtime builds for NVIDIA GPUs
    (Models -> llama.cpp runtime)
  - Docling layout/OCR weights download automatically on first Office/image
    import into the standard user cache.

Quick start
  .\lore.exe --vault .\vault init
  .\lore.exe --vault .\vault doctor
  .\lore.exe --vault .\vault add material.pdf --subject English --grade 9 --type book
  .\lore-app.exe

Private data
  The vault folder is not included. Publisher materials, model weights, logs,
  generated media and .lore caches must not be redistributed.

Licensing
  Lore's source code is CC BY-NC-SA 4.0. This release distribution bundles
  PyMuPDF/pymupdf-layout/pymupdf4llm (AGPL-3.0 or Artifex commercial),
  Python (PSF), Docling and Tesseract (Apache-2.0), and is distributed as a
  combined work under AGPL-3.0. See RELEASE-LICENSING.txt, BINARY-LICENSING.md,
  docs\LICENSING.md, licenses\AGPL-3.0.txt and licenses\python-stack\.
"@
    Set-Content -Path (Join-Path $stage "RUN.txt") -Value $run -Encoding utf8

    $releaseLicense = @"
Lore $Version - release licensing

Lore's source code is licensed under CC BY-NC-SA 4.0 (see LICENSE).
This prebuilt distribution bundles PyMuPDF $pymupdfVersion, pymupdf-layout $pymupdfVersion and
pymupdf4llm $pymupdfVersion (AGPL-3.0 or Artifex commercial) together with Docling $doclingVersion,
Python, Tesseract, llama.cpp and their dependencies. The combined work is
distributed under the GNU Affero General Public License v3.0 (AGPL-3.0).
Full AGPL text: licenses\AGPL-3.0.txt

Corresponding source: https://github.com/Panolix/Lore/tree/v$Version, the
pinned Python stack and collected notices in licenses\python-stack\, and
sidecar\requirements-bundle-win-x64.txt.
See BINARY-LICENSING.md, NOTICE, THIRD_PARTY_LICENSES.md and docs\LICENSING.md.
"@
    Set-Content -Path (Join-Path $stage "RELEASE-LICENSING.txt") -Value $releaseLicense -Encoding utf8

    $candidate = @"
BUILD NOTICE

This folder was built from the Lore source tree.
Lore's source code is CC BY-NC-SA 4.0. This prebuilt distribution bundles
Python, PyMuPDF/MuPDF (with pymupdf-layout and pymupdf4llm), Docling and
Tesseract; it is distributed as a combined work under AGPL-3.0. It does not
include model weights, a vault or publisher material. For recipients of this
binary, Lore's own code at the matching tag is additionally offered under
AGPL-3.0. See RELEASE-LICENSING.txt, BINARY-LICENSING.md and
docs\LICENSING.md.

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
