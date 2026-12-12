# Download the German Tesseract language pack into Lore's user data folder.
#
# The Tesseract installer ships English only. German umlauts and ß need
# deu.traineddata; without it OCR silently falls back to English and writes
# "Ubung" for "Übung". The sidecar looks in %LOCALAPPDATA%\Lore\tessdata first,
# so no administrator rights and no Program Files changes are needed.
#
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-tessdata.ps1
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-tessdata.ps1 -Target D:\lore\tessdata

param(
    [string]$Target = (Join-Path $env:LOCALAPPDATA 'Lore\tessdata'),
    [switch]$Force
)

$ErrorActionPreference = 'Stop'

$pathCmd = Get-Command tesseract -ErrorAction SilentlyContinue
$tesseract = @(
    $env:LORE_TESSERACT,
    $(if ($pathCmd) { $pathCmd.Source }),
    (Join-Path $env:ProgramFiles 'Tesseract-OCR\tesseract.exe'),
    (Join-Path ${env:ProgramFiles(x86)} 'Tesseract-OCR\tesseract.exe'),
    (Join-Path $env:LOCALAPPDATA 'Tesseract-OCR\tesseract.exe')
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1

if (-not $tesseract) {
    throw 'Tesseract was not found. Install it first (UB Mannheim build), then run this script again.'
}

$installData = Join-Path (Split-Path $tesseract) 'tessdata'
$deuUrl = 'https://github.com/tesseract-ocr/tessdata_fast/raw/4.1.0/deu.traineddata'
$deuSha256 = '19D219BBB6672C869D20A9636C6816A81EB9A71796CB93EBE0CB1530E2CDB22D'

New-Item -ItemType Directory -Force -Path $Target | Out-Null

$deuPath = Join-Path $Target 'deu.traineddata'
if ($Force -or -not (Test-Path $deuPath)) {
    Write-Host "Downloading German OCR model (1.5 MB)..."
    $temp = Join-Path $Target 'deu.traineddata.part'
    Invoke-WebRequest -Uri $deuUrl -OutFile $temp -UseBasicParsing
    $hash = (Get-FileHash $temp -Algorithm SHA256).Hash
    if ($hash -ne $deuSha256) {
        Remove-Item $temp -Force
        throw "SHA-256 mismatch for deu.traineddata (got $hash)."
    }
    Move-Item -Force $temp $deuPath
} else {
    Write-Host "German OCR model already present."
}

foreach ($name in @('eng.traineddata', 'osd.traineddata')) {
    $source = Join-Path $installData $name
    if (Test-Path $source) {
        Copy-Item $source (Join-Path $Target $name) -Force
    }
}

$configSource = Join-Path $installData 'configs'
if (Test-Path $configSource) {
    $configTarget = Join-Path $Target 'configs'
    New-Item -ItemType Directory -Force -Path $configTarget | Out-Null
    Copy-Item (Join-Path $configSource '*') $configTarget -Recurse -Force
}

$languages = & $tesseract --tessdata-dir $Target --list-langs
Write-Host ''
Write-Host "OCR data: $Target"
$languages
