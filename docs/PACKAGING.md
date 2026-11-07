# Packaging

The application builds with `cargo build --release -p lore-app -p lore-cli`.
The vault, models, and llama.cpp binaries are deliberately not part of the
repository.

## Windows

Portable build:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/package.ps1
# optional: include tools\llama (~650 MB)
powershell -ExecutionPolicy Bypass -File scripts/package.ps1 -IncludeLlama
```

This produces `dist\Lore-<version>-windows-x64\` and a matching `.zip` with the
two executables, the Python sidecar, docs, licences, the desktop file/icon, and a
`RUN.txt`.

Installer: install [Inno Setup](https://jrsoftware.org/isinfo.php), build the
portable folder, then compile `packaging\lore.iss`. It writes
`dist\Lore-<version>-setup.exe`. Code signing is not configured; add a
`SignTool` directive to the `.iss` once a certificate exists.

## Linux

```bash
scripts/package.sh linux-x64
```

The tarball contains the app, CLI, sidecar and desktop files. A system install is:

```bash
sudo install -Dm755 lore-app /usr/local/bin/lore-app
sudo install -Dm644 packaging/lore.desktop /usr/share/applications/lore.desktop
sudo install -Dm644 packaging/lore.svg /usr/share/icons/hicolor/scalable/apps/lore.svg
```

## macOS

`scripts/package.sh macos-arm64` produces the same portable layout. A `.app`
bundle is not generated yet; the binary works from the folder. The tested build
machine is Windows; macOS CI runs on tags/manual only.

## Runtime dependencies

- Python 3.10+ with PyMuPDF (`python -m pip install pymupdf`) for extraction.
- Optional Tesseract 5 with `deu` and `eng` traineddata for OCR of scans. Lore
  finds `tesseract` on `PATH` or in the default install folders on Windows,
  macOS and Linux. The sidecar requests `deu+eng` and retries `eng` when German
  data is missing. `lore doctor` and the app Settings screen report whether OCR
  was found.
- Optional llama.cpp `tools\llama` for embeddings, reranking, captions and
  summaries. Models are downloaded from the Models screen.

## Cleaning

`lore gc` removes orphaned embeddings, vacuums SQLite, and deletes model
`.part` files that are older than a minute (so an active download is left
alone). `lore gc --dry-run` only reports.

## Not done yet

Code signing, auto-update, and a macOS `.app` bundle are future work.
