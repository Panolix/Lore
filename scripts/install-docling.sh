#!/usr/bin/env bash
# Install Docling into its own Python environment for Lore on macOS/Linux.
#
# Docling brings PyTorch, layout and table models plus RapidOCR (a few GB). It
# must not be installed into the system interpreter next to PyMuPDF, so this
# script creates a dedicated environment in Lore's application-support folder,
# which the sidecar detects automatically. On Apple Silicon PyTorch uses MPS
# when Docling supports it; otherwise Docling runs its models on the CPU.
#
#   bash scripts/install-docling.sh
#   bash scripts/install-docling.sh --python /opt/homebrew/bin/python3.14
#   bash scripts/install-docling.sh --target "$HOME/Library/Application Support/Lore/docling-venv"
#
# Windows uses scripts/install-docling.ps1 instead.

set -euo pipefail

case "$(uname -s)" in
    Darwin)
        DEFAULT_TARGET="$HOME/Library/Application Support/Lore/docling-venv"
        APPLICATION_SUPPORT_TARGET="$DEFAULT_TARGET"
        ;;
    *)
        DEFAULT_TARGET="${XDG_DATA_HOME:-$HOME/.local/share}/lore/docling-venv"
        APPLICATION_SUPPORT_TARGET=""
        ;;
esac

PYTHON_OVERRIDE="${PYTHON:-}"
TARGET="$DEFAULT_TARGET"
DOCLING_VERSION="2.158.0"

while [ "$#" -gt 0 ]; do
    case "$1" in
        --python)
            PYTHON_OVERRIDE="${2:?--python needs a path}"
            shift 2
            ;;
        --target)
            TARGET="${2:?--target needs a path}"
            shift 2
            ;;
        --version)
            DOCLING_VERSION="${2:?--version needs a value}"
            shift 2
            ;;
        -h|--help)
            sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'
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

if [ -x "$TARGET/bin/python" ]; then
    VENV_PYTHON="$TARGET/bin/python"
else
    PYTHON="$(find_python || true)"
    if [ -z "$PYTHON" ]; then
        echo "Python 3.11+ was not found. Install one with Homebrew (brew install python) or pass --python PATH." >&2
        exit 1
    fi
    echo "Creating Docling environment at $TARGET using $PYTHON ..."
    mkdir -p "$(dirname "$TARGET")"
    "$PYTHON" -m venv "$TARGET"
    VENV_PYTHON="$TARGET/bin/python"
fi

echo "Installing Docling $DOCLING_VERSION (this downloads several hundred MB) ..."
"$VENV_PYTHON" -m pip install --disable-pip-version-check "docling==$DOCLING_VERSION"

"$VENV_PYTHON" -c 'import docling, torch; print("Docling ready:", getattr(docling, "__version__", "unknown"), "torch", torch.__version__, "mps", torch.backends.mps.is_available() if hasattr(torch.backends, "mps") else False)'

echo
echo "Docling environment: $VENV_PYTHON"
if [ "$TARGET" != "$APPLICATION_SUPPORT_TARGET" ]; then
    echo "Set this in the shell that starts Lore:"
    echo "  export LORE_DOCLING_PYTHON=\"$VENV_PYTHON\""
fi
echo "Check with: lore doctor and choose Docling in Settings -> Extraction if needed."
