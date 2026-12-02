# Research: `pyyaml` Dependency

## Primary Sources
- `src/west/util.py:17-20,52-57` (`CSafeLoader` / `SafeLoader`)
- `src/west/manifest.py:226-230` (`_load`), `Manifest.as_yaml` / `as_frozen_yaml` (`yaml.safe_dump(..., sort_keys=False)`)
- `src/west/app/project.py` (`west manifest --resolve`, `--freeze`, `--out`)

## Findings
- `west` uses `yaml.load(..., Loader=CSafeLoader)` for reading `west.yml` and `west-commands.yml`, and `yaml.safe_dump(..., sort_keys=False)` for `west manifest --resolve` and `--freeze`.
- `west` never round-trips comments; key insertion order is preserved (`sort_keys=False`).

## Semantic Traps
- YAML 1.1 booleans (`yes`/`no`/`on`/`off`/`true`/`false`) vs YAML 1.2 (`serde_yaml_ng` uses YAML 1.2 by default; `west` manifests rarely rely on `on`/`off`, except `submodules: true/false` and `import: true/false`).
- Unquoted integer SHAs (e.g., `revision: 123456`) load as integers in YAML and are normalized to strings (`str(revision)`) in `Project.__init__`.
- `yaml.scanner.ScannerError` is caught in `_load()` and converted to `MalformedManifest`, whereas `yaml.parser.ParserError` propagates directly.
- `west manifest --resolve` / `--freeze` dumps a YAML document with `manifest:` top-level key and `sort_keys=False`.

## Decision
Use `serde_yaml_ng` (or `serde_json` with `preserve_order` + YAML emitter) in `rust/app` for full YAML parsing and deterministic `safe_dump`-compatible emission, keeping `validate-rs`'s zero-dep parser for fast schema validation.
