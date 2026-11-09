# Release checklist

## Current status

A private Windows release candidate can be built now:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package-windows.ps1
```

It produces `dist\Lore-<version>-windows-x64\` and a matching zip. The generated
`RELEASE-CANDIDATE.txt` marks it **private, not for redistribution** until the
PyMuPDF/AGPL decision in [`LICENSING.md`](LICENSING.md) is resolved.

The zip contains the two binaries, sidecar source, install/fetch scripts, docs,
license files and third-party notices. It deliberately does **not** contain Python,
llama.cpp, model weights, Tesseract, a vault or publisher material.

## Before a public release

1. Resolve the PyMuPDF/MuPDF license path: AGPL distribution, commercial license,
   or a permissive replacement with extraction revalidation.
2. Run the full local gates:
   ```powershell
   cargo fmt --all --check
   cargo clippy --workspace --all-targets --locked -- -D warnings
   cargo test --workspace --locked
   $env:PYTHONPATH = 'sidecar'
   python -B -m unittest discover -s sidecar/lore_extract -p 'test_*.py'
   cargo build -p lore-cli -p lore-app --locked
   ```
3. Perform the private lesson-set acceptance test and native smoke on a clean
   machine/profile. Do not include the real vault in the release.
4. Decide whether Windows-only is explicitly supported. macOS/Linux are not
   claimed until native checks and packaging exist.
5. Bump the workspace version, update the changelog/status docs and verify the
   version shown by both binaries.
6. Build and hash the artifact, inspect the zip for private/model content, and
   include the third-party notices.
7. Create an annotated tag after the artifact is accepted:
   ```powershell
   git tag -a v0.3.0 -m "Lore 0.3.0"
   git push origin v0.3.0
   ```
   CI runs macOS only for tags/manual dispatch. Do not tag until the public
   licensing path is actually chosen.
8. Publish the release only after the audit, license and packaging checks pass.

## Do not commit

`vault/`, `models/`, `dist/`, rendered media, logs and model weights are ignored
and must stay out of Git. Publisher material is private user data.
