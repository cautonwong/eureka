# Research: External Extension Commands (`src/west/commands.py`)

## Primary Sources
- `src/west/commands.py:600-811` (`extension_commands`, `_ext_specs_from_file`, `_ExtFactory`, `WestExtCommandSpec`)
- `src/west/west-commands-schema.yml`
- `src/west/app/main.py` (`load_extension_specs`, `run_command`)

## Findings
- Projects (and `manifest.self`) can declare `west-commands: <path>` (a string or list of strings) pointing to YAML files conforming to `west-commands-schema.yml`.
- Each entry declares `file` (relative path to a `.py` file) and `commands: [{name, class, help}]`.
- `west` lazily loads the Python module via `importlib.util.spec_from_file_location` only when the user actually runs that extension command (or `west help <ext>`).
- `west --help` lists discovered extension commands grouped by project using ONLY the YAML metadata (`name`, `help`) without importing any Python code!

## Semantic Traps
- Extension commands cannot shadow built-in commands (`west` warns and ignores shadows).
- Extension commands are disabled when `commands.allow_extensions` config is `false`.
- Outside a west workspace (or when manifest loading fails), extension discovery is skipped gracefully.

## Decision (ADR-002)
- Implement `west-commands.yml` discovery, schema validation, and `--help` listing 100% in pure Rust.
- When invoking an extension command, spawn `python3` to execute the discovered Python `WestCommand` class with the current workspace context and forwarded `argv`.
