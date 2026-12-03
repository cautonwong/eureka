# Port map: eureka

2 of 5 units have a Rust port; no original changed since it was recorded.

> This file counts rust-anything unit crates only. The lifted command layer is `rust/app/src/west/`. See `MAP.md` for the whole-app state.

## Ports

| Unit | Crate | In Rust | Kept in the original | Cases | Last diff | Original | Last change |
| --- | --- | --- | --- | ---: | ---: | --- | --- |
| `src/west/manifest.py` | `rust/validate-rs` | `validate` | `manifest_path`, `is_group`, `PFR`, `ProjectFilterElt`, `Submodule`, `MalformedManifest`, `ManifestImportFailed`, `ManifestVersionError`, `ImportFlag`, `Project`, `ManifestProject`, `Manifest` | 72 | 72/72 | unchanged | 2026-12-02: lifted to pure Rust (2 units), replay 46/46 |
| `src/west/util.py` | `rust/util-rs` | `escapes_directory`, `quote_sh_list`, `wrap`, `west_dir`, `expand_path` | `west_topdir`, `WestNotFound` | 553 | 553/553 | unchanged | 2026-12-02: lifted to pure Rust (2 units), replay 46/46 |

## Whole app

| Glue | Runs |
| --- | --- |
| `rust/app/src/units/util.rs` | Rust only |
| `rust/app/src/units/validate.rs` | Rust only |

## Not ported yet

In the order `analyze` suggests.

| Unit | Status | Lines | Exports | Readiness |
| --- | --- | ---: | ---: | ---: |
| `doc/` | ready | 65 | 3 | 98 |
| `src/west/app/` | caution | 3042 | 28 | 0 |
| `rust/` | ready | 8 | 0 | 100 |

Regenerate with `rust-anything map --write`. Commit this file: when the original changes upstream, the next map marks every port whose recording it outdated.
