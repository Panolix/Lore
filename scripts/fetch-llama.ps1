# Fetch llama.cpp Windows binaries for Lore.
#
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-llama.ps1
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-llama.ps1 -Backend cpu
#
# The CUDA build carries its own runtime DLLs; no CUDA toolkit is required.
# Output: tools/llama/llama-server.exe

param(
    [string]$Tag = "",
    [string]$Dest = "tools/llama",
    [ValidateSet("cuda", "cpu")]
    [string]$Backend = "cuda"
)

$ErrorActionPreference = "Stop"

if (-not $Tag) {
    $releases = Invoke-RestMethod `
        -Uri "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=1" `
        -Headers @{ "User-Agent" = "lore" }
    $Tag = $releases[0].tag_name
}

New-Item -ItemType Directory -Force $Dest | Out-Null

$assets = if ($Backend -eq "cuda") {
    @(
        "llama-$Tag-bin-win-cuda-12.4-x64.zip",
        "cudart-llama-$Tag-bin-win-cuda-12.4-x64.zip"
    )
} else {
    @("llama-$Tag-bin-win-cpu-x64.zip")
}

foreach ($asset in $assets) {
    $url = "https://github.com/ggml-org/llama.cpp/releases/download/$Tag/$asset"
    $zip = Join-Path $env:TEMP $asset
    Write-Output "downloading $asset"
    curl.exe -L --retry 3 -o $zip $url
    Expand-Archive -LiteralPath $zip -DestinationPath $Dest -Force
}

Write-Output "done: $(Resolve-Path $Dest)\llama-server.exe"
