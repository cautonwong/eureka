# Research: `packaging` Dependency (`packaging.version.parse`)

## Primary Sources
- `src/west/manifest.py:207,627` (`_MAX_SUPPORTED_SCHEMA_VER = parse_version(SCHEMA_VERSION)`, `manifest_version = parse_version(manifest_version_str)`)
- `src/west/commands.py` (`git_version_info` parses git versions with regex, does not use `packaging`)
- `src/west/version.py` (`__version__ = '1.5.99'`)

## Findings
- `packaging` is used **only** in `src/west/manifest.py` to parse PEP 440 version strings (`"0.6.99"`, `"0.7"`, `"0.8"`, `"0.9"`, `"0.10"`, `"0.12"`, `"0.13"`, `"1.0"`, `"1.2"`, or any user-supplied `manifest.version`) and compare `manifest_version > _MAX_SUPPORTED_SCHEMA_VER` (`1.2`).
- Invalid PEP 440 strings raise `packaging.version.InvalidVersion`.

## Semantic Traps
- Unquoted YAML floats like `0.10` become Python `float(0.1)` → `str(0.1)` = `"0.1"`, which is a valid PEP 440 version `<= 1.2` but NOT in `_VALID_SCHEMA_VERS`, so it raises `MalformedManifest` with the quoting hint.
- Float `1.0` becomes `"1.0"` in Python (`str(1.0)`), whereas Rust's `1.0_f64.to_string()` is `"1"`. Must format whole floats with `.0` before version checks.
- Pre-release (`1.2a1`, `1.2rc1`, `1.2.dev0`) sorts `< 1.2`; post-release (`1.2.post1`) sorts `> 1.2`; epoch (`1!0.1`) sorts `> 1.2`.

## Decision
Use a compact native Rust PEP 440 parser/comparator (already proven in `rust/validate-rs/src/port.rs`, zero extra dependencies).
