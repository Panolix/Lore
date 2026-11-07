#!/usr/bin/env bash
# Build a portable tarball for Linux or macOS.
# Usage: scripts/package.sh [target]   (target defaults to linux-x64)
set -euo pipefail

cd "$(dirname "$0")/.."
target="${1:-linux-x64}"
version=$(sed -n '/^\[workspace\.package\]/,/^\[/p' Cargo.toml | sed -n 's/^version = "\(.*\)"/\1/p' | head -1)
name="Lore-${version}-${target}"
dist="dist/${name}"

cargo build --release --locked -p lore-app -p lore-cli

rm -rf "$dist"
mkdir -p "$dist"
cp target/release/lore-app target/release/lore "$dist/"
cp README.md LICENSE LICENSE-APACHE LICENSE-MIT "$dist/"
cp -r sidecar "$dist/sidecar"
find "$dist/sidecar" -type d \( -name __pycache__ -o -name .venv \) -prune -exec rm -rf {} +
cp packaging/lore.desktop packaging/lore.svg "$dist/"
cp scripts/fetch-llama.ps1 "$dist/" 2>/dev/null || true

cat > "$dist/RUN.txt" <<EOF
Lore ${version} — ${target} portable build

Requirements
  - Python 3.10+ with PyMuPDF:  python -m pip install pymupdf
  - Optional: Tesseract for OCR of scanned PDFs
  - Optional: llama.cpp binaries and the GGUF models for local inference

Run
  ./lore-app
  ./lore --vault ./vault doctor

llama.cpp binaries are not bundled by default.
EOF

tar -czf "dist/${name}.tar.gz" -C dist "$name"
echo "package: dist/${name}.tar.gz"
