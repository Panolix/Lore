# Release checklist

## Private Windows builds

Lore is a private, local-first application on a private GitHub repository. The
PyMuPDF/MuPDF AGPL terms are accepted for this private use only; do not
redistribute binaries or packages outside this private repository until the
public-distribution license path is resolved. See [`LICENSING.md`](LICENSING.md).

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
`THIRD_PARTY_LICENSES.md`, and `licenses/`. The generated `PRIVATE-BUILD.txt`
marks the artifact as private and not for redistribution.

`scripts\package-windows.ps1` can still build the staged portable folder plus
an optional local portable zip; **portable zips are not published as release
assets**. The canonical release assets are only:

- `Lore-<version>-windows-x64-setup.exe`
- `SHA256SUMS.txt`

The staged app contains the two binaries, sidecar source, install/fetch
scripts, docs, license files and third-party notices. It deliberately does
**not** contain Python, model weights, Tesseract, a vault or publisher material.
The llama.cpp runtime is installed on demand from the app.

## Private release steps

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
   private GitHub release with only the setup executable and `SHA256SUMS.txt`:
   ```powershell
   git tag -a v<version> -m "Lore <version>"
   git push origin main v<version>
   gh release create v<version> --title "Lore v<version>" `
     --notes-file docs/releases/v<version>.md `
     "dist/Lore-<version>-windows-x64-setup.exe" "dist/SHA256SUMS.txt"
   ```
   The tag workflow in `.github/workflows/ci.yml` also builds these two assets
   and attaches them to the release if Actions runners are available; the local
   build above is the fallback when they are not. Do not make the release
   public.
6. Verify the uploaded SHA-256 against `dist\SHA256SUMS.txt`.

## Before any public release

1. Resolve the PyMuPDF/MuPDF license path: AGPL distribution, commercial license,
   or a permissive replacement with extraction revalidation.
2. Decide whether Windows-only is explicitly supported. macOS/Linux releases are
   not claimed until native checks and packaging exist.
3. Make release notes, `NOTICE`, `THIRD_PARTY_LICENSES.md`, and bundled
   `licenses/` match the chosen distribution.

## Do not commit

`vault/`, `models/`, `dist/`, rendered media, logs and model weights are ignored
and must stay out of Git. Publisher material is private user data.
