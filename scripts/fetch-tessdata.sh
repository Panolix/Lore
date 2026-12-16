#!/usr/bin/env bash
# Download the German Tesseract language pack into Lore's per-user data folder
# on macOS/Linux. Tesseract itself only ships English by default; German
# umlauts and ß need deu.traineddata. Lore's sidecar reads this folder without
# administrator rights or changes to /opt/homebrew or /usr/share.
#
#   bash scripts/fetch-tessdata.sh
#   bash scripts/fetch-tessdata.sh --target "$HOME/Library/Application Support/Lore/tessdata"
#   bash scripts/fetch-tessdata.sh --force

set -euo pipefail

case "$(uname -s)" in
    Darwin) DEFAULT_TARGET="$HOME/Library/Application Support/Lore/tessdata" ;;
    *) DEFAULT_TARGET="${XDG_DATA_HOME:-$HOME/.local/share}/lore/tessdata" ;;
esac

TARGET="$DEFAULT_TARGET"
FORCE=0
while [ "$#" -gt 0 ]; do
    case "$1" in
        --target)
            TARGET="${2:?--target needs a path}"
            shift 2
            ;;
        --force)
            FORCE=1
            shift
            ;;
        -h|--help)
            sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 2
            ;;
    esac
done

find_tesseract() {
    local candidates=("${LORE_TESSERACT:-}" /opt/homebrew/bin/tesseract /usr/local/bin/tesseract /usr/bin/tesseract)
    if command -v tesseract >/dev/null 2>&1; then
        candidates+=("$(command -v tesseract)")
    fi
    for candidate in "${candidates[@]}"; do
        if [ -n "$candidate" ] && [ -x "$candidate" ]; then
            echo "$candidate"
            return 0
        fi
    done
    return 1
}

TESSERACT="$(find_tesseract || true)"
if [ -z "$TESSERACT" ]; then
    echo "Tesseract was not found. Install it first:" >&2
    echo "  brew install tesseract" >&2
    exit 1
fi

# Locate the tessdata directory belonging to this Tesseract installation.
DEFAULT_DATA=""
if LIST_OUTPUT="$("$TESSERACT" --list-langs 2>&1)"; then
    DEFAULT_DATA="$(printf '%s\n' "$LIST_OUTPUT" | head -n 1 | sed -n 's/.* in "\(.*\)".*/\1/p')"
fi
SOURCE_DATA=""
for candidate in \
    "$DEFAULT_DATA" \
    /opt/homebrew/share/tessdata \
    /opt/homebrew/opt/tesseract/share/tessdata \
    /usr/local/share/tessdata \
    /usr/share/tesseract-ocr/5/tessdata \
    /usr/share/tesseract-ocr/4.00/tessdata \
    /usr/share/tessdata \
    "$(dirname "$TESSERACT")/../share/tessdata" \
    "$(dirname "$TESSERACT")/tessdata"; do
    [ -n "$candidate" ] || continue
    if [ -f "$candidate/eng.traineddata" ] && [ -d "$candidate/configs" ]; then
        SOURCE_DATA="$candidate"
        break
    fi
done
if [ -z "$SOURCE_DATA" ]; then
    echo "Could not find the installed Tesseract tessdata folder (eng.traineddata + configs/)." >&2
    exit 1
fi
SOURCE_DATA="$(cd "$SOURCE_DATA" && pwd)"

DEU_URL="https://github.com/tesseract-ocr/tessdata_fast/raw/4.1.0/deu.traineddata"
DEU_SHA256="19d219bbb6672c869d20a9636c6816a81eb9a71796cb93ebe0cb1530e2cdb22d"

mkdir -p "$TARGET/configs"
DEU_PATH="$TARGET/deu.traineddata"
if [ "$FORCE" -eq 1 ] || [ ! -f "$DEU_PATH" ]; then
    echo "Downloading German OCR model (1.5 MB) ..."
    curl -fL --retry 3 --silent --show-error -o "$DEU_PATH.part" "$DEU_URL"
    if command -v shasum >/dev/null 2>&1; then
        ACTUAL="$(shasum -a 256 "$DEU_PATH.part" | awk '{print $1}')"
    else
        ACTUAL="$(sha256sum "$DEU_PATH.part" | awk '{print $1}')"
    fi
    if [ "$ACTUAL" != "$DEU_SHA256" ]; then
        rm -f "$DEU_PATH.part"
        echo "SHA-256 mismatch for deu.traineddata (got $ACTUAL)." >&2
        exit 1
    fi
    mv -f "$DEU_PATH.part" "$DEU_PATH"
else
    echo "German OCR model already present."
fi

for name in eng.traineddata osd.traineddata; do
    if [ -f "$SOURCE_DATA/$name" ]; then
        cp -f "$SOURCE_DATA/$name" "$TARGET/$name"
    fi
done
if [ -f "$SOURCE_DATA/configs/tsv" ]; then
    cp -R "$SOURCE_DATA/configs/." "$TARGET/configs/"
fi

echo
echo "OCR data: $TARGET"
"$TESSERACT" --tessdata-dir "$TARGET" --list-langs
