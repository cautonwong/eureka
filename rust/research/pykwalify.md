# Research: `pykwalify` Dependency

## Primary Sources
- `src/west/manifest-schema.yml` (167 lines)
- `src/west/west-commands-schema.yml` (34 lines)
- `src/west/manifest.py:638-642`
- `src/west/commands.py` (`_load_west_commands`)
- Installed `pykwalify.types` (`is_text`, `is_string`, `is_int`, `is_float`, `is_bool`, `is_any`)

## Findings
`pykwalify` is used in only two places, both with static schemas shipped inside `west`:
1. `manifest-schema.yml`: root `map` (`version`, `defaults`, `remotes`, `projects`, `group-filter`, `self`), plus reusable `groups-schema` (`seq` of `str | int | float`).
2. `west-commands-schema.yml`: `west-commands` sequence of `{file: str, commands: [{name: str, class: str, help: str}]}`.

## Semantic Traps
- In `pykwalify.types`, `is_int` explicitly rejects `bool` (`isinstance(obj, int) and not isinstance(obj, bool)`).
- `is_text` accepts `str`, `int`, `float` (and numeric strings), rejecting `bool`.
- Optional keys (`required: false`) with YAML `null` (`None`) pass validation.
- Required keys (`required: true`) reject both missing keys and `null`.

## Decision
Use native Rust schema validators for both fixed schemas (no external schema crate; already proven 41.5x faster in `rust/validate-rs`).
