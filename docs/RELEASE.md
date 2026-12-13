# Release checklist

## Private v1.0

Lore is a private, local-only application on a private GitHub repository. The
PyMuPDF/MuPDF AGPL terms are accepted for this private use only; no binary is
published outside the repository. See [`LICENSING.md`](LICENSING.md).

Build the private Windows release with:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package-windows.ps1
```

It produces `dist\Lore-<version>-windows-x64\` and a matching zip. The generated
`PRIVATE-BUILD.txt` states that the artifact is not for redistribution.

The zip contains the two binaries, sidecar source, install/fetch scripts, docs,
license files and third-party notices. It deliberately does **not** contain Python,
llama.cpp, model weights, Tesseract, a vault or publisher material.

## Private release steps

1. Run the full local gates:
   ```powershell
   cargo fmt --all --check
   cargo clippy --workspace --all-targets --locked -- -D warnings
   cargo test --workspace --locked
   $env:PYTHONPATH = 'sidecar'
   python -B -m unittest discover -s sidecar/lore_extract -p 'test_*.py'
   cargo build -p lore-cli -p lore-app --locked
   ```
2. Perform the real lesson-set acceptance test and native smoke. Do not include
   the real vault in the release.
3. Build and hash the artifact, inspect the zip for private/model content, and
   confirm the version shown by both binaries.
4. Create an annotated tag:
   ```powershell
   git tag -a v1.0.0 -m "Lore 1.0.0"
   git push origin v1.0.0
   ```
   CI runs macOS only for tags/manual dispatch. `v*` tags also build the
   private Windows portable zip and Inno Setup installer and attach them to the
   GitHub Release.
5. Optionally attach the zip to a **private** GitHub release after the tag and
   artifact checks pass. Do not make the release public.

## Before any public release

1. Resolve the PyMuPDF/MuPDF license path: AGPL distribution, commercial license,
   or a permissive replacement with extraction revalidation.
2. Decide whether Windows-only is explicitly supported. macOS/Linux are not
   claimed until native checks and packaging exist.
3. Make the release notes and third-party notices match the chosen distribution.

## Do not commit

`vault/`, `models/`, `dist/`, rendered media, logs and model weights are ignored
and must stay out of Git. Publisher material is private user data.
