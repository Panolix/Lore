# Install Docling into its own Python environment for Lore.
#
# Docling brings PyTorch, layout and table models plus RapidOCR (a few GB). It
# must not be installed into the system interpreter next to PyMuPDF, so this
# script creates a dedicated environment and prints LORE_DOCLING_PYTHON for the
# sidecar to use.
#
#   powershell -ExecutionPolicy Bypass -File scripts/install-docling.ps1
#   powershell -ExecutionPolicy Bypass -File scripts/install-docling.ps1 -Cuda $false
#   powershell -ExecutionPolicy Bypass -File scripts/install-docling.ps1 -Persist
#
# -Persist also writes LORE_DOCLING_PYTHON as a user environment variable, so
# the GUI and a new shell pick it up without exporting it by hand.

param(
    [string]$Target = (Join-Path $env:LOCALAPPDATA 'Lore\docling-venv'),
    [bool]$Cuda = $true,
    [string]$TorchIndex = 'https://download.pytorch.org/whl/cu130',
    [string]$DoclingVersion = '2.159.1',
    [switch]$Persist
)

$ErrorActionPreference = 'Stop'

$python = (Get-Command python -ErrorAction SilentlyContinue).Source
if (-not $python) {
    throw 'Python 3.11+ was not found on PATH.'
}
$version = & $python -c "import sys; print(f'{sys.version_info.major}.{sys.version_info.minor}')"
if ([version]$version -lt [version]'3.11') {
    throw "Python $version is too old; Lore requires Python 3.11 or newer."
}

if (-not (Test-Path $Target)) {
    Write-Host "Creating $Target ..."
    & $python -m venv $Target
    if ($LASTEXITCODE -ne 0) { throw "Failed to create virtual environment at $Target" }
}

$venvPython = Join-Path $Target 'Scripts\python.exe'
& $venvPython -m pip install --upgrade pip
if ($LASTEXITCODE -ne 0) { throw 'Failed to upgrade pip.' }

$hasCudaGpu = $false
if ($Cuda) {
    $gpu = Get-Command nvidia-smi -ErrorAction SilentlyContinue
    if ($gpu) {
        $hasCudaGpu = $true
        Write-Host "Installing CUDA PyTorch from $TorchIndex ..."
        & $venvPython -m pip install torch torchvision --index-url $TorchIndex
        if ($LASTEXITCODE -ne 0) { throw 'Failed to install CUDA PyTorch.' }
    } else {
        Write-Host 'No NVIDIA GPU found; Docling will run its layout models on the CPU.'
    }
}

Write-Host 'Installing Docling (this downloads several hundred MB)...'
& $venvPython -m pip install "docling==$DoclingVersion"
if ($LASTEXITCODE -ne 0) { throw 'Failed to install Docling.' }

if ($hasCudaGpu) {
    Write-Host 'Enabling onnxruntime-gpu for CUDA RapidOCR / ONNX acceleration...'
    & $venvPython -m pip uninstall -y onnxruntime
    & $venvPython -m pip install --upgrade onnxruntime-gpu
    if ($LASTEXITCODE -ne 0) { throw 'Failed to install onnxruntime-gpu.' }
}

$probe = & $venvPython -c "import docling, torch, onnxruntime as ort; print('docling', docling.__version__, 'torch', torch.__version__, 'cuda', torch.cuda.is_available(), 'ort_providers', ort.get_available_providers())"
if ($LASTEXITCODE -ne 0) { throw 'Docling probe failed after installation.' }
Write-Host ''
Write-Host $probe
Write-Host ''
Write-Host "Docling environment: $venvPython"

if ($Persist) {
    [Environment]::SetEnvironmentVariable('LORE_DOCLING_PYTHON', $venvPython, 'User')
    $env:LORE_DOCLING_PYTHON = $venvPython
    Write-Host 'Saved LORE_DOCLING_PYTHON for this user.'
}

if (-not $env:LORE_DOCLING_PYTHON) {
    Write-Host ''
    Write-Host 'Set it for the current shell before extracting:'
    Write-Host "  `$env:LORE_DOCLING_PYTHON = '$venvPython'"
}
Write-Host ''
Write-Host 'Check with: lore doctor'
