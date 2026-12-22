# Release checklist

## Windows and macOS builds

Lore's Windows installer and macOS DMG/zip are built locally or by the tag
workflow. Both are self-contained for the extraction stack: standalone Python
3.12, PyMuPDF 2.2, Docling 2.159.1, Tesseract 5 with its runtime libraries and
Apache-2.0 `tessdata_fast` data (`sidecar/tessdata`). The Apple Silicon (arm64)
macOS bundle includes the llama.cpp Metal runtime; the Windows installer bundles
the pinned llama.cpp CPU runtime under `tools\llama` and keeps CUDA 13/CUDA 12
builds downloadable from **Models**. Neither package bundles GGUF model weights,
a vault or publisher material. Intel Macs are no longer supported. Build machines need network access; Windows
packaging also uses `tar.exe` and `curl.exe` from windows-latest. Prebuilt
installers are distributed under AGPL-3.0; see [`BINARY-LICENSING.md`](../BINARY-LICENSING.md)
and [`LICENSING.md`](LICENSING.md) for the bundled stack and corresponding source.

### macOS bundle

Build prerequisites on the Apple Silicon build Mac: Rust 1.99.1, network access,
and Tesseract for bundling (`brew install tesseract`).

```bash
bash scripts/package-macos.sh
```

This builds the release binaries, stages `dist/Lore-<version>-macos-arm64/Lore.app`
(desktop app and CLI plus bundled llama.cpp in `Contents/MacOS`, sidecar +
tessdata in `Contents/sidecar`, bundled Python/PyMuPDF/Docling in
`Contents/Resources/python`, Tesseract in `Contents/Resources/tesseract`,
docs/licenses in `Contents/Resources`, generated `lore.icns` and
`Info.plist`), ad-hoc signs the bundle and writes:

- `dist/Lore-<version>-macos-arm64.dmg` (Lore.app + Applications shortcut)
- `dist/Lore-<version>-macos-arm64.zip`
- `dist/SHA256SUMS-macos-arm64.txt` (SHA-256 of both DMG and zip)


The script supports Apple Silicon (`arm64`) only. The DMG contains `Lore.app` and an `Applications` shortcut; the zip contains the staged folder with the same app and notes. GGUF model weights are not part of
the bundle and are downloaded from **Models**; Docling downloads its own model
weights on first Office/image import.

### Windows installer

Build the per-user Windows installer locally with:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
```

This builds the release binaries, stages the app under
`dist\Lore-<version>-windows-x64\`, compiles the Inno Setup installer, and
writes:

- `dist\Lore-<version>-windows-x64-setup.exe`
- `dist\SHA256SUMS.txt` (SHA-256 of the setup executable only)

The installer is strictly per-user (`PrivilegesRequired=lowest`,
`%LOCALAPPDATA%\Programs\Lore`), uses the stable AppId
`{8E9A5D1B-4C72-4D90-9A1F-6B2F7E3D8C10}`, closes running Lore processes before
updating, and detects/uninstalls legacy all-users installs by AppId before
continuing. The staged folder and installer include `LICENSE`, `NOTICE`,
`COMMERCIAL.md`, `CLA.md`, `THIRD_PARTY_LICENSES.md`, `BINARY-LICENSING.md`,
`licenses/` (with `AGPL-3.0.txt` and `licenses/python-stack/`), and `RELEASE-LICENSING.txt`.
The generated `BUILD-NOTICE.txt` records the build version and points to the
licensing documentation.

`scripts\package-windows.ps1` can still build the staged portable folder plus
an optional local portable zip; **portable zips are not published as release
assets**. The canonical published release installers are:

- `Lore-<version>-windows-x64-setup.exe`
- `Lore-<version>-macos-arm64.dmg`

The local packaging scripts still create checksum files and a macOS zip in
`dist/` for verification, but those files are not attached to GitHub releases.

The staged app contains the two binaries, bundled Python/PyMuPDF/Docling,
bundled Tesseract with DLLs, the bundled llama.cpp CPU runtime, sidecar source
and tessdata, scripts, docs, license files and third-party notices. It
deliberately does **not** contain GGUF model weights, a vault or publisher
material; CUDA 13/CUDA 12 runtimes are installed on demand for NVIDIA GPUs.

## Release steps

1. Bump the workspace version and synchronized metadata (`Cargo.toml`,
   `Cargo.lock`, `crates/lore-cli/src/mcp.rs`, `installer/Lore.iss`, sidecar
   metadata as applicable). Write `docs/releases/v<version>.md`.
2. Run the full local gates:
   ```powershell
   cargo fmt --all --check
   git diff --check
   cargo clippy --workspace --all-targets --locked -- -D warnings
   cargo test --workspace --locked
   $env:PYTHONPATH = 'sidecar'
   python -B -m unittest discover -s sidecar/lore_extract -p 'test_*.py'
   ```
3. Perform the real lesson-set acceptance test and native smoke when relevant.
   Do not include the real vault in the release.
4. Build the installer and checksum locally (step above), inspect the staged
   folder for private/model content, and confirm `lore.exe --version` and the
   installer metadata match the release version.
5. Commit the release changes and create/push the matching tag, then publish the
   GitHub release with only the Windows setup executable and macOS DMG:
   ```powershell
   git tag -a v<version> -m "Lore <version>"
   git push origin main v<version>
   gh release create v<version> --title "Lore v<version>" `
     --notes-file docs/releases/v<version>.md `
     "dist/Lore-<version>-windows-x64-setup.exe" "dist/Lore-<version>-macos-arm64.dmg"
   ```
   The tag workflow in `.github/workflows/ci.yml` also builds the Windows
   installer and macOS DMG and attaches those two installers to the release if
   Actions runners are available; the local builds above are the fallback when
   they are not.
6. Verify the locally generated SHA-256 values in `dist\SHA256SUMS.txt` and
   `dist/SHA256SUMS-macos-<arch>.txt`, and smoke-launch `Lore.app` on macOS.

## Bundled dependency policy

1. The installers bundle Python, PyMuPDF/MuPDF, Docling, Tesseract and the
   appropriate llama.cpp tool runtime; they never bundle GGUF model weights,
   vault data or publisher material.
   - PyMuPDF/MuPDF, pymupdf-layout and pymupdf4llm are AGPL-3.0 or commercial
     from Artifex. The bundled installers are released as a combined work under
     AGPL-3.0 with the pinned Python stack (`sidecar/requirements-bundle-*.txt`)
     and collected notices (`licenses/python-stack/`) included; see
     `BINARY-LICENSING.md`. Any other distribution path must keep the AGPL
     obligations met (complete corresponding source and notices) or use an
     Artifex commercial license.
2. Windows x64 and Apple Silicon macOS (arm64) are supported; Intel Macs and
   Linux packaging are not claimed.
3. Model weights download on demand (Models screen for GGUF, Docling cache on
   first Office/image import) and keep their own licenses.
4. Make release notes, `NOTICE`, `THIRD_PARTY_LICENSES.md`, `BINARY-LICENSING.md`,
   `licenses/` (including `AGPL-3.0.txt` and `licenses/python-stack/`) and the
   generated `RELEASE-LICENSING.txt` match the distribution contents for both
   Windows and macOS.

## Do not commit

`vault/`, `models/`, `dist/`, rendered media, logs and model weights are ignored
and must stay out of Git. Publisher material is private user data.
