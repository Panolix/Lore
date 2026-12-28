# Dependency and distribution audit

Audited **10 November 2026**, refreshed **17 December 2026** after a full
compatible lockfile refresh and the `serde-saphyr` migration, against the RustSec
advisory database. The locked workspace has **zero vulnerabilities** and six
unmaintained-crate warnings, all transitive except the `chrono` metadata note
below. CI's audit job runs the
`cargo audit` CLI and blocks on vulnerabilities; unmaintained advisories are
warnings.

## Rust advisories

| Crate | Advisory | Path | Reachability | Decision |
|---|---|---|---|---|
| `ttf-parser 0.25.1` | RUSTSEC-2026-0192 | `eframe → egui → epaint → ab_glyph`; Linux also via `winit → sctk-adwaita` | UI font parsing of bundled fonts, not document fonts | Track eframe 0.35; no runtime exploit path found |
| `chrono 0.4.46` | RUSTSEC-2026-0543 | direct `lore-core` dependency; timestamps and local-time backup names | Formatting/parsing local timestamps, no untrusted arithmetic | Track `jiff`/std replacement; no vulnerability reported |
| `zbus_names 4.3.5` | RUSTSEC-2026-0371 | `accesskit_unix → atspi → zbus` | Linux/BSD accessibility only; absent from Windows binary | Accepted for the Windows build; revisit before Linux distribution |
| `zvariant 5.15.1` | RUSTSEC-2026-0370 | same Linux accessibility path | Linux/BSD runtime only | Same as above |
| `zvariant_derive 5.15.1` | RUSTSEC-2026-0372 | same Linux path | Build-time proc macro | Same as above |
| `paste 1.0.15` | RUSTSEC-2024-0436 | `metal 0.32 → paste` | macOS build-time only; absent from shipped binaries | Accepted build-time-only; revisit when upstream replaces it |

No direct workspace dependency has an active vulnerability advisory. Curriculum
YAML is parsed and written with `serde-saphyr` (safe Rust), which replaced
`serde_yaml` and its `unsafe-libyaml` dependency. The 17 December compatible
lockfile refresh moved `serde` 1.0.229 → 1.0.230, `owned_ttf_parser`
0.25.1 → 0.25.3 (new `ab_glyph`), `chrono` 0.4.45 → 0.4.46, `rmcp` 3.9 → 3.16
and other semver-compatible crates; the yanked pins are gone. The lockfile
already has fixed versions of the recent `bytes`,
`quick-xml`, `rmcp`, `rustls`, `tokio`, `libsqlite3-sys`, `memmap2`,
`event-listener` and `webbrowser` advisories.

## Distribution-sensitive dependencies

- **PyMuPDF 2.2** (Python sidecar) is the only AGPL/commercial runtime dependency.
  The self-contained Windows and macOS bundles include it and are distributed
  as a combined work under AGPL-3.0 (`licenses/AGPL-3.0.txt`); each release
  ships its pinned Python stack and collected notices under
  `licenses/python-stack/`. See [`BINARY-LICENSING.md`](../BINARY-LICENSING.md)
  and [`LICENSING.md`](LICENSING.md).
  - Current tree drift: `sidecar/requirements.txt` and `sidecar/pyproject.toml`
    pin `pymupdf==2.3`, while the prebuilt bundle lock files still pin
    `pymupdf==2.2` (and the installed bundle reports 2.2). Regenerate both
    bundle locks deliberately together with the release docs before shipping
    the 2.3 source pin.
- PyMuPDF **2.2 requires Python 3.11+** even though older docs said 3.10+. Keep the
  interpreter floor and pinned wheel aligned; 3.10 would resolve to a vulnerable
  older PyMuPDF.
- **Python 3.12.16** (python-build-standalone, PSF License) is bundled in the
  self-contained Windows and macOS installers together with PyMuPDF/Docling and
  their Python dependencies. Tesseract 5 with its runtime libraries is bundled
  there too (Apache-2.0/BSD-style licenses); the language data is Apache-2.0
  `tessdata_fast`.
- Model weights and publisher material are user-supplied and keep their own terms.
- Embedded Inter and egui default fonts need their OFL/UFL/MIT notices in a
  distributed installer or zip.

## Verification

```powershell
cargo install cargo-audit --locked
cargo audit
cargo tree -i ttf-parser
cargo tree -i serde-saphyr
cargo tree -i zbus_names
```

Rust dependencies added for macOS runtime installation are `tar 0.4` and
`flate2 1.x` (gzip tarballs), plus `libc` for Unix process-group cleanup. They
are permissive (MIT/Apache-2.0) and covered by the same `cargo audit` gate.

Keep `cargo audit` blocking for vulnerabilities. Do not add blanket ignores for
the unmaintained crates; track them here and remove them when upstream upgrades
land.
