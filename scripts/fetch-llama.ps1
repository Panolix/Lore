# Fetch llama.cpp Windows binaries for Lore.
#
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-llama.ps1
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-llama.ps1 -CudaVersion 13
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-llama.ps1 -Backend cpu
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-llama.ps1 -Tag b12189 `
#       -ExpectedSha256 @{ "llama-b12189-bin-win-cuda-12.4-x64.zip" = "..." }
#
# The CUDA zip and the CUDA runtime zip are separate downloads and must be
# extracted into the same folder. Asset names are read from the release instead
# of being guessed. Output: tools/llama/llama-server.exe

param(
    [string]$Tag = "",
    [string]$Dest = "tools/llama",
    [ValidateSet("cuda", "cpu")]
    [string]$Backend = "cuda",
    [ValidateSet("12", "13")]
    [string]$CudaVersion = "12",
    # Optional asset-name -> SHA-256 table. The script refuses a mismatch.
    [hashtable]$ExpectedSha256 = @{}
)

$ErrorActionPreference = "Stop"

function Get-Release([string]$tag) {
    $uri = if ($tag) {
        "https://api.github.com/repos/ggml-org/llama.cpp/releases/tags/$tag"
    } else {
        "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=1"
    }
    $result = Invoke-RestMethod -Uri $uri -Headers @{ "User-Agent" = "lore" }
    if ($tag) { $result } else { $result[0] }
}

$release = Get-Release $Tag
$Tag = $release.tag_name

$cudaMajor = if ($CudaVersion -eq "13") { "13" } else { "12" }
$llamaPattern = if ($Backend -eq "cuda") {
    "^llama-.*-bin-win-cuda-$cudaMajor\.\d+-x64\.zip$"
} else {
    "^llama-.*-bin-win-cpu-x64\.zip$"
}
$cudartPattern = "^cudart-llama-(?:.*-)?bin-win-cuda-$cudaMajor\.\d+-x64\.zip$"

$names = @($release.assets | ForEach-Object { $_.name })
$selected = @()
$llamaAssets = @($names | Where-Object { $_ -match $llamaPattern })
if ($llamaAssets.Count -eq 0) {
    throw "No llama.cpp asset matches $llamaPattern in release $Tag. Assets: $($names -join ', ')"
}
$selected += $llamaAssets[0]

if ($Backend -eq "cuda") {
    $cudart = @($names | Where-Object { $_ -match $cudartPattern })
    if ($cudart.Count -eq 0) {
        throw "No CUDA runtime asset matches $cudartPattern in release $Tag. Assets: $($names -join ', ')"
    }
    $selected += $cudart[0]
}

New-Item -ItemType Directory -Force $Dest | Out-Null
$work = Join-Path $env:TEMP ("lore-llama-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force $work | Out-Null

try {
    foreach ($asset in $selected) {
        $url = "https://github.com/ggml-org/llama.cpp/releases/download/$Tag/$asset"
        $zip = Join-Path $work $asset
        Write-Output "downloading $asset"
        curl.exe -L --retry 3 --fail -o $zip $url
        if ($LASTEXITCODE -ne 0) {
            throw "Failed to download $asset (curl exit $LASTEXITCODE)"
        }

        $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash.ToLowerInvariant()
        Write-Output "  sha256 $actual"
        if ($ExpectedSha256.ContainsKey($asset)) {
            $expected = $ExpectedSha256[$asset].ToLowerInvariant()
            if ($actual -ne $expected) {
                throw "SHA-256 mismatch for $asset`: expected $expected, got $actual"
            }
            Write-Output "  hash verified"
        } else {
            Write-Output "  warning: no expected hash supplied; pin this value in the release notes"
        }

        Expand-Archive -LiteralPath $zip -DestinationPath $Dest -Force
    }
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}

$server = Join-Path $Dest "llama-server.exe"
if (-not (Test-Path -LiteralPath $server)) {
    throw "llama-server.exe was not extracted into $Dest"
}

Write-Output "done: $(Resolve-Path $Dest)\llama-server.exe"
Write-Output "sha256 $(Get-FileHash -Algorithm SHA256 -LiteralPath $server | ForEach-Object { $_.Hash.ToLowerInvariant() })"
