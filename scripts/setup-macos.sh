#!/usr/bin/env bash
# One-time macOS setup for Lore's Python extraction sidecar and OCR language
# data. Creates a dedicated Python 3.11+ environment with PyMuPDF in Lore's
# Application Support folder (Lore discovers it automatically) and adds the
# German Tesseract language pack when Tesseract is installed.
#
#   bash scripts/setup-macos.sh
#   bash scripts/setup-macos.sh --python /opt/homebrew/bin/python3.14
#   bash scripts/setup-macos.sh --venv "$HOME/Library/Application Support/Lore/sidecar-venv"
#   bash scripts/setup-macos.sh --no-tesseract
#
# For source runs: the packaged Lore.app already bundles Python, PyMuPDF, Docling
# and Tesseract. See docs/LICENSING.md.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [ -f "$SCRIPT_DIR/../sidecar/requirements.txt" ]; then
    SIDECAR_DIR="$(cd "$SCRIPT_DIR/../sidecar" && pwd)"
elif [ -f "$SCRIPT_DIR/../../sidecar/requirements.txt" ]; then
    # Packaged app: Contents/Resources/scripts -> Contents/sidecar
    SIDECAR_DIR="$(cd "$SCRIPT_DIR/../../sidecar" && pwd)"
else
    echo "Could not find sidecar/requirements.txt next to $SCRIPT_DIR" >&2
    exit 1
fi

PYTHON_OVERRIDE="${PYTHON:-}"
VENV_PATH="$HOME/Library/Application Support/Lore/sidecar-venv"
RUN_TESSDATA=1

while [ "$#" -gt 0 ]; do
    case "$1" in
        --python)
            PYTHON_OVERRIDE="${2:?--python needs a path}"
            shift 2
            ;;
        --venv)
            VENV_PATH="${2:?--venv needs a path}"
            shift 2
            ;;
        --no-tesseract)
            RUN_TESSDATA=0
            shift
            ;;
        -h|--help)
            sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 2
            ;;
    esac
done

python_ok() {
    "$1" -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 11) else 1)' >/dev/null 2>&1
}

find_python() {
    local candidates=()
    [ -n "$PYTHON_OVERRIDE" ] && candidates+=("$PYTHON_OVERRIDE")
    for dir in /opt/homebrew/bin /usr/local/bin; do
        [ -d "$dir" ] || continue
        for candidate in "$dir"/python3 "$dir"/python3.[0-9]*; do
            [ -f "$candidate" ] || continue
            candidates+=("$candidate")
        done
    done
    if command -v python3 >/dev/null 2>&1; then
        candidates+=("$(command -v python3)")
    fi
    for candidate in "${candidates[@]}"; do
        if python_ok "$candidate"; then
            echo "$candidate"
            return 0
        fi
    done
    return 1
}

if [ -x "$VENV_PATH/bin/python" ]; then
    VENV_PYTHON="$VENV_PATH/bin/python"
else
    PYTHON="$(find_python || true)"
    if [ -z "$PYTHON" ]; then
        echo "Python 3.11+ was not found." >&2
        echo "Install one with Homebrew (brew install python) or set --python PATH." >&2
        exit 1
    fi
    echo "Creating sidecar environment at $VENV_PATH using $PYTHON ..."
    mkdir -p "$(dirname "$VENV_PATH")"
    "$PYTHON" -m venv "$VENV_PATH"
    VENV_PYTHON="$VENV_PATH/bin/python"
fi

echo
echo "License note: PyMuPDF is licensed under AGPL-3.0 or a commercial license."
echo "The self-contained packaged app bundles it; this script installs the pinned package from PyPI"
echo "into the private environment above. See docs/LICENSING.md for details."
echo
echo "Installing sidecar requirements (PyMuPDF) ..."
"$VENV_PYTHON" -m pip install --disable-pip-version-check -r "$SIDECAR_DIR/requirements.txt"
"$VENV_PYTHON" -c 'import pymupdf; print("PyMuPDF ready:", pymupdf.__file__)'

if [ "$RUN_TESSDATA" -eq 1 ]; then
    if command -v tesseract >/dev/null 2>&1 || [ -x /opt/homebrew/bin/tesseract ] || [ -x /usr/local/bin/tesseract ]; then
        echo
        echo "Tesseract found. German/English OCR language data is bundled in sidecar/tessdata."
    else
        echo
        echo "Tesseract was not found. For OCR install the binary with Homebrew:"
        echo "  brew install tesseract"
        echo "(German/English language data is already bundled with Lore.)"
    fi
fi

echo
echo "Done. Check the setup with:"
echo "  lore doctor"
