#!/usr/bin/env bash
# Build a self-contained Lore.app bundle and zip for macOS (Apple Silicon).
#
#   bash scripts/package-macos.sh
#   bash scripts/package-macos.sh --skip-build
#   bash scripts/package-macos.sh --version 1.0.0 --out-dir dist
#
# The bundle contains the Rust desktop app and CLI, the sidecar source and
# bundled assets, and the complete extraction/inference stack:
#   - standalone Python 3.12 (python-build-standalone) with PyMuPDF and Docling
#   - Tesseract 5 with its relocatable dylibs and Apache-2.0 tessdata
#   - the pinned llama.cpp Metal runtime
# GGUF model weights are still downloaded from the existing Models screen.
#
# Output:
#   dist/Lore-<version>-macos-arm64/Lore.app
#   dist/Lore-<version>-macos-arm64.zip
#   dist/Lore-<version>-macos-arm64.dmg
#   dist/SHA256SUMS-macos-arm64.txt

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$ROOT"

VERSION=""
OUT_DIR="dist"
SKIP_BUILD=0
SKIP_ZIP=0

while [ "$#" -gt 0 ]; do
    case "$1" in
        --version)
            VERSION="${2:?--version needs a value}"
            shift 2
            ;;
        --out-dir)
            OUT_DIR="${2:?--out-dir needs a path}"
            shift 2
            ;;
        --skip-build)
            SKIP_BUILD=1
            shift
            ;;
        --skip-zip)
            SKIP_ZIP=1
            shift
            ;;
        -h|--help)
            sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 2
            ;;
    esac
done

if [ "$(uname -s)" != "Darwin" ]; then
    echo "package-macos.sh must run on macOS." >&2
    exit 1
fi
if [ "$(uname -m)" != "arm64" ]; then
    echo "This bundle currently packages Apple Silicon (arm64) only." >&2
    exit 1
fi
ARCH="arm64"

WORKSPACE_VERSION="$(awk -F'"' '/^version[[:space:]]*=/{print $2; exit}' Cargo.toml)"
if [ -z "$WORKSPACE_VERSION" ]; then
    echo "Could not read workspace version from Cargo.toml" >&2
    exit 1
fi
if [ -z "$VERSION" ]; then
    VERSION="$WORKSPACE_VERSION"
elif [ "$VERSION" != "$WORKSPACE_VERSION" ]; then
    echo "Version '$VERSION' does not match Cargo.toml '$WORKSPACE_VERSION'; bump the workspace version first." >&2
    exit 1
fi

if [ "$SKIP_BUILD" -eq 0 ]; then
    cargo build --release --locked -p lore-app -p lore-cli
fi
if [ ! -x "target/release/lore-app" ] || [ ! -x "target/release/lore" ]; then
    echo "Release binaries are missing; run without --skip-build or build first." >&2
    exit 1
fi

STAGE="$OUT_DIR/Lore-$VERSION-macos-$ARCH"
APP="$STAGE/Lore.app"
ZIP="$OUT_DIR/Lore-$VERSION-macos-$ARCH.zip"
DMG="$OUT_DIR/Lore-$VERSION-macos-$ARCH.dmg"
CACHE_DIR="$OUT_DIR/.cache/macos"
if [ -e "$STAGE" ]; then
    rm -rf "$STAGE"
fi
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$APP/Contents/sidecar" "$APP/Contents/Resources/scripts" "$APP/Contents/Resources/licenses" "$CACHE_DIR"

install -m 755 target/release/lore-app "$APP/Contents/MacOS/lore-app"
install -m 755 target/release/lore "$APP/Contents/MacOS/lore"

if command -v rsync >/dev/null 2>&1; then
    rsync -a \
        --exclude '.venv' \
        --exclude '.pytest_cache' \
        --exclude '__pycache__' \
        --exclude '*.pyc' \
        --exclude '.DS_Store' \
        "$ROOT/sidecar/" "$APP/Contents/sidecar/"
else
    cp -R "$ROOT/sidecar/." "$APP/Contents/sidecar/"
    find "$APP/Contents/sidecar" \( -name '__pycache__' -o -name '.venv' -o -name '.pytest_cache' \) -type d -prune -exec rm -rf {} +
    find "$APP/Contents/sidecar" -name '*.pyc' -delete
fi

for file in README.md LICENSE NOTICE COMMERCIAL.md CLA.md THIRD_PARTY_LICENSES.md BINARY-LICENSING.md; do
    cp "$ROOT/$file" "$APP/Contents/Resources/$file"
done
cp -R "$ROOT/docs" "$APP/Contents/Resources/docs"
cp -R "$ROOT/licenses/." "$APP/Contents/Resources/licenses/"
for script in setup-macos.sh fetch-tessdata.sh install-docling.sh; do
    install -m 755 "$ROOT/scripts/$script" "$APP/Contents/Resources/scripts/$script"
done

# ------------------------------------------------------------- bundled Python
PYTHON_TAG="20261215"
PYTHON_FILE="cpython-3.12.16+20261215-aarch64-apple-darwin-install_only.tar.gz"
PYTHON_URL="https://github.com/astral-sh/python-build-standalone/releases/download/$PYTHON_TAG/cpython-3.12.16%2B20261215-aarch64-apple-darwin-install_only.tar.gz"
PYTHON_SHA256="8f49cf65aeaf5f9e412ba809c8fd298bdd062e51995dcbe68fc566d70495ead4"
PYTHON_TARBALL="$CACHE_DIR/$PYTHON_FILE"
if [ ! -f "$PYTHON_TARBALL" ]; then
    echo "downloading standalone Python 3.12 ..."
    curl -fL --retry 3 --silent --show-error -o "$PYTHON_TARBALL.part" "$PYTHON_URL"
    mv -f "$PYTHON_TARBALL.part" "$PYTHON_TARBALL"
fi
ACTUAL="$(shasum -a 256 "$PYTHON_TARBALL" | awk '{print $1}')"
if [ "$ACTUAL" != "$PYTHON_SHA256" ]; then
    echo "SHA-256 mismatch for $PYTHON_FILE" >&2
    exit 1
fi
tar -xzf "$PYTHON_TARBALL" -C "$STAGE"
mv "$STAGE/python" "$APP/Contents/Resources/python"
BUNDLED_PY="$APP/Contents/Resources/python/bin/python3"
chmod +x "$BUNDLED_PY"

BUNDLE_LOCK="$ROOT/sidecar/requirements-bundle-macos-arm64.txt"
if [ ! -f "$BUNDLE_LOCK" ]; then
    echo "Missing pinned bundle lock: $BUNDLE_LOCK" >&2
    exit 1
fi
DOCLING_VERSION="$(sed -n 's/^docling==\([0-9][0-9.]*\).*/\1/p' "$BUNDLE_LOCK" | head -1)"
if [ -z "$DOCLING_VERSION" ]; then
    echo "Could not read the pinned Docling version from $BUNDLE_LOCK" >&2
    exit 1
fi
PYMUPDF_VERSION="$(sed -n 's/^pymupdf==\([0-9][0-9.]*\).*/\1/p' "$BUNDLE_LOCK" | head -1)"
if [ -z "$PYMUPDF_VERSION" ]; then
    echo "Could not read the pinned PyMuPDF version from $BUNDLE_LOCK" >&2
    exit 1
fi
echo "installing bundled Python packages from $(basename "$BUNDLE_LOCK") (PyMuPDF + Docling $DOCLING_VERSION) ..."
PIP_CACHE_DIR="$CACHE_DIR/pip" "$BUNDLED_PY" -m pip install \
    --disable-pip-version-check \
    --no-input \
    --progress-bar off \
    -r "$BUNDLE_LOCK"
"$BUNDLED_PY" -c 'import pymupdf, docling; print("bundled python:", pymupdf.__version__, "docling", docling.__version__)'

# Record the exact Python stack and collect third-party licence notices into
# licenses/python-stack/ (AGPL corresponding-source and notices).
PY_LICENSES="$APP/Contents/Resources/licenses/python-stack"
mkdir -p "$PY_LICENSES"
"$BUNDLED_PY" "$ROOT/scripts/collect_python_licenses.py" "$PY_LICENSES" --lock "$BUNDLE_LOCK"

# ---------------------------------------------------------- bundled Tesseract
TESSERACT_BIN="${LORE_TESSERACT:-}"
if [ -z "$TESSERACT_BIN" ]; then
    for candidate in /opt/homebrew/bin/tesseract /usr/local/bin/tesseract; do
        if [ -x "$candidate" ]; then
            TESSERACT_BIN="$candidate"
            break
        fi
    done
fi
if [ -z "$TESSERACT_BIN" ] && command -v tesseract >/dev/null 2>&1; then
    TESSERACT_BIN="$(command -v tesseract)"
fi
if [ -z "$TESSERACT_BIN" ] || [ ! -x "$TESSERACT_BIN" ]; then
    echo "Build-time Tesseract not found. Install it first with: brew install tesseract" >&2
    exit 1
fi
mkdir -p "$APP/Contents/Resources/tesseract/bin"
"$BUNDLED_PY" "$ROOT/scripts/bundle-macos-tesseract.py" "$TESSERACT_BIN" "$APP/Contents/Resources/tesseract/bin"

# ------------------------------------------------------- bundled llama.cpp Metal
LLAMA_FILE="llama-b13171-bin-macos-arm64.tar.gz"
LLAMA_URL="https://github.com/ggml-org/llama.cpp/releases/download/b13171/$LLAMA_FILE"
LLAMA_SHA256="2aabc6be47f7287c30c734c6af2118a765b8e1db17bde84af3a34c134561d84b"
LLAMA_TARBALL="$CACHE_DIR/$LLAMA_FILE"
if [ ! -f "$LLAMA_TARBALL" ]; then
    echo "downloading llama.cpp Metal runtime ..."
    curl -fL --retry 3 --silent --show-error -o "$LLAMA_TARBALL.part" "$LLAMA_URL"
    mv -f "$LLAMA_TARBALL.part" "$LLAMA_TARBALL"
fi
ACTUAL="$(shasum -a 256 "$LLAMA_TARBALL" | awk '{print $1}')"
if [ "$ACTUAL" != "$LLAMA_SHA256" ]; then
    echo "SHA-256 mismatch for $LLAMA_FILE" >&2
    exit 1
fi
LLAMA_TMP="$STAGE/.llama-tmp"
mkdir -p "$LLAMA_TMP" "$APP/Contents/MacOS/tools/llama"
tar -xzf "$LLAMA_TARBALL" -C "$LLAMA_TMP"
LLAMA_ROOT="$(find "$LLAMA_TMP" -mindepth 1 -maxdepth 1 -type d | head -1)"
if [ -z "$LLAMA_ROOT" ] || [ ! -f "$LLAMA_ROOT/llama-server" ]; then
    echo "Unexpected llama.cpp archive layout in $LLAMA_FILE" >&2
    exit 1
fi
ditto "$LLAMA_ROOT/." "$APP/Contents/MacOS/tools/llama/"
rm -rf "$LLAMA_TMP"

# Application icon: resize the bundled PNG with sips and convert with iconutil.
ICONSET="$STAGE/lore.iconset"
mkdir -p "$ICONSET"
SOURCE_ICON="$ROOT/crates/lore-app/assets/lore.png"
for pair in \
    "16 icon_16x16.png" \
    "32 icon_16x16@2x.png" \
    "32 icon_32x32.png" \
    "64 icon_32x32@2x.png" \
    "128 icon_128x128.png" \
    "256 icon_128x128@2x.png" \
    "256 icon_256x256.png" \
    "512 icon_256x256@2x.png" \
    "512 icon_512x512.png" \
    "1024 icon_512x512@2x.png"; do
    set -- $pair
    sips -z "$1" "$1" "$SOURCE_ICON" --out "$ICONSET/$2" >/dev/null
done
if command -v iconutil >/dev/null 2>&1; then
    iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/lore.icns"
else
    echo "iconutil not found; building without .icns icon." >&2
fi
rm -rf "$ICONSET"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>Lore</string>
    <key>CFBundleExecutable</key>
    <string>lore-app</string>
    <key>CFBundleIconFile</key>
    <string>lore.icns</string>
    <key>CFBundleIdentifier</key>
    <string>com.panolix.lore</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>Lore</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$VERSION</string>
    <key>CFBundleVersion</key>
    <string>$VERSION</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.education</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSHumanReadableCopyright</key>
    <string>Copyright © 2026 Panagiotis Smponias. Source: CC BY-NC-SA 4.0; release binaries: AGPL-3.0.</string>
</dict>
</plist>
PLIST

cat > "$STAGE/RUN-MACOS.txt" <<EOF
Lore $VERSION - self-contained macOS (Apple Silicon) build

Bundled inside Lore.app
  - Python 3.12 ($PYTHON_TAG, python-build-standalone) with PyMuPDF $PYMUPDF_VERSION and Docling $DOCLING_VERSION
  - Tesseract 5 with relocatable dylibs and Apache-2.0 tessdata (deu, eng, osd, configs)
  - llama.cpp b13171 Metal runtime (Apple Silicon / Accelerate)
  - sidecar sources, docs, license texts and notices

Not bundled
  - GGUF model weights: download them from the Models screen (Einrichten /
    Set up downloads the recommended set, or pick individual models).
  - Docling layout/OCR model weights: downloaded automatically by Docling on
    first Office/image import into its standard user cache.

Run
  Move Lore.app to /Applications (or ~/Applications), double-click it, or use
  the CLI inside the bundle:
       Lore.app/Contents/MacOS/lore --vault ./vault init
       Lore.app/Contents/MacOS/lore --vault ./vault doctor
       Lore.app/Contents/MacOS/lore --vault ./vault add material.pdf --subject English --grade 9 --type book
  No Python, Tesseract, Homebrew or network setup is needed for PDF/OCR
  extraction or local llama.cpp inference.

Notes
  This build is ad-hoc signed. If macOS quarantines a downloaded copy, use
  System Settings -> Privacy & Security -> Open Anyway. The default vault is
  ~/Documents/Lore; macOS may ask for Documents folder access the first time,
  or choose another vault folder in the app.

Licensing
  Lore's source code is licensed under CC BY-NC-SA 4.0 (see LICENSE).
  This prebuilt distribution bundles PyMuPDF $PYMUPDF_VERSION, pymupdf-layout $PYMUPDF_VERSION and
  pymupdf4llm $PYMUPDF_VERSION (AGPL-3.0 or Artifex commercial) together with Docling $DOCLING_VERSION,
  Python, Tesseract, llama.cpp and their dependencies. The combined work is
  distributed under the GNU Affero General Public License v3.0 (AGPL-3.0).
  Full AGPL text: Lore.app/Contents/Resources/licenses/AGPL-3.0.txt
  Corresponding source: https://github.com/Panolix/Lore/tree/v$VERSION and the
  pinned Python stack in Lore.app/Contents/Resources/licenses/python-stack/.
  See BINARY-LICENSING.md, NOTICE, THIRD_PARTY_LICENSES.md and docs/LICENSING.md.
EOF

cat > "$STAGE/RELEASE-LICENSING.txt" <<EOF
Lore $VERSION - release licensing

Lore's source code is licensed under CC BY-NC-SA 4.0 (see LICENSE).
This prebuilt distribution bundles PyMuPDF 2.2, pymupdf-layout 2.2 and
pymupdf4llm 2.2 (AGPL-3.0 or Artifex commercial) together with Docling,
Python, Tesseract, llama.cpp and their dependencies. The combined work is
distributed under the GNU Affero General Public License v3.0 (AGPL-3.0).
Full AGPL text: Lore.app/Contents/Resources/licenses/AGPL-3.0.txt

Corresponding source: https://github.com/Panolix/Lore/tree/v$VERSION and the
pinned Python stack and collected notices in
Lore.app/Contents/Resources/licenses/python-stack/ and
sidecar/requirements-bundle-macos-arm64.txt.
See BINARY-LICENSING.md, NOTICE, THIRD_PARTY_LICENSES.md and docs/LICENSING.md.
EOF

if command -v codesign >/dev/null 2>&1; then
    codesign --force --deep --sign - "$APP"
    # Verification is a release gate: an invalid signature must fail the build.
    codesign --verify --deep --strict "$APP"
fi

echo "staged: $STAGE"

if [ "$SKIP_ZIP" -eq 0 ]; then
    mkdir -p "$OUT_DIR"
    if [ -e "$ZIP" ]; then
        rm -f "$ZIP"
    fi
    ditto -c -k --keepParent "$STAGE" "$ZIP"

    # Drag-to-Applications disk image with the standard Finder layout.
    DMG_STAGE="$STAGE/.dmg"
    rm -rf "$DMG_STAGE"
    mkdir -p "$DMG_STAGE"
    ditto "$APP" "$DMG_STAGE/Lore.app"
    ln -s /Applications "$DMG_STAGE/Applications"
    VOLNAME="Lore"
    APP_NAME="Lore.app"
    RW_DMG="$STAGE/.dmg-rw.dmg"
    rm -f "$DMG" "$RW_DMG"
    hdiutil create -volname "$VOLNAME" -srcfolder "$DMG_STAGE" -fs HFS+ -ov -format UDRW "$RW_DMG" >/dev/null
    MOUNT_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/lore-dmg-mount.XXXXXX")"
    MOUNT_DIR="$MOUNT_ROOT/$VOLNAME"
    detach_dmg() {
        local target="$1"
        local attempt
        for attempt in 1 2 3 4 5 6 7 8 9 10; do
            if hdiutil detach "$target" >/dev/null 2>&1; then
                return 0
            fi
            sleep 1
        done
        hdiutil detach "$target" -force >/dev/null 2>&1 || return 1
    }
    mkdir -p "$MOUNT_DIR"
    hdiutil attach "$RW_DMG" -readwrite -noverify -noautoopen -mountpoint "$MOUNT_DIR" >/dev/null
    layout_ok=0
    for attempt in 1 2 3; do
        if osascript <<EOF
tell application "Finder"
  tell disk "$VOLNAME"
    open
    set current view of container window to icon view
    set toolbar visible of container window to false
    set statusbar visible of container window to false
    set the bounds of container window to {10, 274, 670, 674}
    set theViewOptions to the icon view options of container window
    set arrangement of theViewOptions to not arranged
    set icon size of theViewOptions to 128
    set text size of theViewOptions to 16
    set label position of theViewOptions to bottom
    set position of item "$APP_NAME" of container window to {180, 170}
    set position of item "Applications" of container window to {480, 170}
    update without registering applications
    delay 1
    close container window
  end tell
end tell
EOF
        then
            layout_ok=1
            break
        fi
        sleep 1
    done
    sync
    if [ "$layout_ok" -ne 1 ]; then
        detach_dmg "$MOUNT_DIR" || true
        rm -rf "$MOUNT_ROOT"
        echo "Failed to apply Finder layout to $DMG" >&2
        exit 1
    fi
    detach_dmg "$MOUNT_DIR"

    # Apply the custom volume icon in a separate -nobrowse pass after Finder
    # finishes writing .DS_Store, matching the Tauri DMG pipeline.
    if [ ! -f "$APP/Contents/Resources/lore.icns" ]; then
        rm -rf "$MOUNT_ROOT"
        echo "Missing app icon for DMG volume icon: $APP/Contents/Resources/lore.icns" >&2
        exit 1
    fi
    if ! command -v SetFile >/dev/null 2>&1 || ! command -v GetFileInfo >/dev/null 2>&1; then
        rm -rf "$MOUNT_ROOT"
        echo "SetFile/GetFileInfo are required to set and verify the DMG volume icon" >&2
        exit 1
    fi
    ICON_DIR="$MOUNT_ROOT/icon"
    mkdir -p "$ICON_DIR"
    hdiutil attach "$RW_DMG" -readwrite -noverify -noautoopen -nobrowse -mountpoint "$ICON_DIR" >/dev/null
    cp "$APP/Contents/Resources/lore.icns" "$ICON_DIR/.VolumeIcon.icns"
    SetFile -c icnC "$ICON_DIR/.VolumeIcon.icns"
    SetFile -a C "$ICON_DIR"
    sync
    detach_dmg "$ICON_DIR"

    hdiutil convert "$RW_DMG" -format UDZO -imagekey zlib-level=9 -ov -o "$DMG" >/dev/null

    # Verify the custom volume icon persisted into the final compressed DMG.
    VERIFY_DIR="$MOUNT_ROOT/verify"
    mkdir -p "$VERIFY_DIR"
    hdiutil attach "$DMG" -readonly -nobrowse -noverify -noautoopen -mountpoint "$VERIFY_DIR" >/dev/null
    if [ ! -f "$VERIFY_DIR/.VolumeIcon.icns" ] || \
       ! GetFileInfo -a "$VERIFY_DIR" | grep -q 'C' || \
       ! GetFileInfo -c "$VERIFY_DIR/.VolumeIcon.icns" | grep -q 'icnC'; then
        detach_dmg "$VERIFY_DIR" || true
        rm -rf "$MOUNT_ROOT"
        echo "Final DMG failed volume icon verification: $DMG" >&2
        exit 1
    fi
    # Verify the signed app copy that is actually inside the final DMG, not
    # only the staging copy that was signed earlier.
    if command -v codesign >/dev/null 2>&1 && \
       ! codesign --verify --deep --strict "$VERIFY_DIR/$APP_NAME"; then
        detach_dmg "$VERIFY_DIR" || true
        rm -rf "$MOUNT_ROOT"
        echo "Final DMG app failed code signature verification: $DMG" >&2
        exit 1
    fi
    if [ ! -x "$VERIFY_DIR/$APP_NAME/Contents/MacOS/lore-app" ] || \
       [ ! -x "$VERIFY_DIR/$APP_NAME/Contents/MacOS/lore" ]; then
        detach_dmg "$VERIFY_DIR" || true
        rm -rf "$MOUNT_ROOT"
        echo "Final DMG is missing a packaged app binary: $DMG" >&2
        exit 1
    fi
    if ! "$VERIFY_DIR/$APP_NAME/Contents/Resources/python/bin/python3" -B \
        "$ROOT/scripts/smoke_package.py" "$VERIFY_DIR/$APP_NAME/Contents/MacOS/lore"; then
        detach_dmg "$VERIFY_DIR" || true
        echo "Final DMG extraction smoke test failed" >&2
        exit 1
    fi
    detach_dmg "$VERIFY_DIR"
    rm -rf "$MOUNT_ROOT"
    rm -rf "$DMG_STAGE" "$RW_DMG"

    (cd "$OUT_DIR" && shasum -a 256 "$(basename "$ZIP")" "$(basename "$DMG")" > "SHA256SUMS-macos-$ARCH.txt")
    echo "zip:    $ZIP"
    echo "dmg:    $DMG"
    echo "sums:   $OUT_DIR/SHA256SUMS-macos-$ARCH.txt"
    cat "$OUT_DIR/SHA256SUMS-macos-$ARCH.txt"
fi
