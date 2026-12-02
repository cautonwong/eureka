# Whole-App Migration Map — `west`

## Goal
Rewrite Zephyr's `west` CLI (`src/west/` + `src/west/app/`) into a standalone pure-Rust binary (`rust/app`) with 0% Python fallback for all built-in commands, 100% `rust-anything app replay`, and `rust-anything gate` passing on every unit crate.

## Status
**Lifted & Complete** (`rust-anything app lift .` passed; standalone pure-Rust binary at `rust/app/target/release/west`). See [PORT_MAP.md](PORT_MAP.md) for the machine-generated state.

## ADRs
See [DECISIONS.md](DECISIONS.md):
- `ADR-001`: Pure CLI shape & scope (all 14 built-in commands, exclude `doc/conf.py`)
- `ADR-002`: External Python extension commands (superseded by ADR-007)
- `ADR-003`: System `git` invoked via `std::process::Command`
- `ADR-004`: Dependency mapping (`serde_json` preserve_order + YAML emitter, native schema/PEP-440 validators, ANSI colors, `clap`, `regex`, `shlex`)
- `ADR-005`: Exact CLI equivalence bar via `app record` / `app replay`
- `ADR-006`: Target `x86_64-unknown-linux-gnu` & 4-wave migration plan
- `ADR-007`: Zero Python/shell interpreter spawning in lifted pure-Rust binary

## Research
- [research/packaging.md](research/packaging.md)
- [research/pykwalify.md](research/pykwalify.md)
- [research/pyyaml.md](research/pyyaml.md)
- [research/extension-commands.md](research/extension-commands.md)

## Units & Waves

| Wave | Unit / Crate | Covers | State | Notes |
| ---: | --- | --- | --- | --- |
| 0 | `rust/app-cases/` + `rust/app` | Whole-app CLI recording & Rust front door | `done` | 46/46 recorded CLI cases |
| 1 | `rust/validate-rs` | `src/west/manifest.py:validate` | `done` | Gate passed (72/72, 41.5x faster); lifted to plain Rust lib |
| 1 | `rust/util-rs` | `src/west/util.py` | `done` | Gate passed (553/553); lifted to plain Rust lib |
| 1 | `rust/app` (`log`, `config`, `git`, `yaml_io`) | `src/west/log.py`, `src/west/configuration.py` | `done` | Layered INI config, ANSI logger, git runner, PyYAML-compatible emitter |
| 2 | `rust/app` (`manifest`, `extensions`) | `src/west/manifest.py`, `west-commands.yml` | `done` | Full `Manifest`, `Project`, `Remote`, recursive FS & git imports, group/project filters, `--resolve`/`--freeze` |
| 3 | `rust/app` (commands wave 3) | `topdir`, `config`, `list`, `manifest`, `help`, `selfupdate`, aliases | `done` | 100% pure Rust |
| 4 | `rust/app` (commands wave 4) | `init`, `update`, `status`, `diff`, `forall`, `grep`, `compare` | `done` | 46/46 replay + live git E2E tests pass |
| 5 | `rust-anything app lift` | Standalone pure-Rust `west` binary | `done` | 0% fallback; `cargo test` runs `tests/app_cases.rs` + `tests/e2e_git_commands.rs` |

## Out of Scope
- `doc/conf.py` (Sphinx documentation build configuration)
- Executing arbitrary external Python extension plugins inside the standalone pure-Rust binary (ADR-007)
