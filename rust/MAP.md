# Whole-App Migration Map — `west`

## Goal

Rewrite Zephyr's `west` CLI (`src/west/` + `src/west/app/`) as a Rust binary (`rust/app`) that matches west 1.5.99. Built-in commands run in Rust. Discovered external Python extension commands run through the original west package. The recorded cases and the live git E2E test are the acceptance gate.

## Status

**Lifted and verified on Windows.** `rust/app` builds with Rust 1.98.1 MSVC. `cargo test` passes the 46 recorded CLI cases and the live git E2E test. A same-workspace differential against the Python west 1.5.99 tree matches on `version`, `topdir`, `config`, `list`, `manifest`, `init`, `update`, `status`, `diff`, `compare`, `forall`, `grep`, `selfupdate`, aliases, and extension commands.

`rust/PORT_MAP.md` is the machine-generated unit-crate accounting. It counts only the two `rust-anything` unit crates (`util-rs`, `validate-rs`). The lifted command layer lives in `rust/app/src/west/` and is not a unit crate, so the map's "2 of 5 units" line is not a completeness measure.

## ADRs

See [DECISIONS.md](DECISIONS.md):

- `ADR-001`: Pure CLI shape and scope (all 14 built-in commands, exclude `doc/conf.py`)
- `ADR-002`: External Python extension commands (superseded by ADR-008)
- `ADR-003`: System `git` invoked via `std::process::Command`
- `ADR-004`: Dependency mapping (`serde_json` preserve_order, YAML emitter, native schema and PEP-440 validators, ANSI colors, `clap`, `regex`, `shlex`)
- `ADR-005`: Exact CLI equivalence bar via `app record` and `app replay`
- `ADR-006`: Target platforms and the 4-wave migration plan
- `ADR-007`: Zero Python and shell spawning (superseded by ADR-008)
- `ADR-008`: Python bridge for extension commands, platform shell for `forall`, platform-correct config paths

## Research

- [research/packaging.md](research/packaging.md)
- [research/pykwalify.md](research/pykwalify.md)
- [research/pyyaml.md](research/pyyaml.md)
- [research/extension-commands.md](research/extension-commands.md)

## Units and waves

| Wave | Unit or crate | Covers | State | Notes |
| ---: | --- | --- | --- | --- |
| 0 | `rust/app-cases/` + `rust/app` | Whole-app CLI recording and Rust front door | `done` | 46 recorded CLI cases |
| 1 | `rust/validate-rs` | `src/west/manifest.py:validate` | `done` | Gate passed (72/72); lifted to a plain Rust library |
| 1 | `rust/util-rs` | `src/west/util.py` | `done` | Gate passed (553/553); lifted to a plain Rust library |
| 1 | `rust/app` (`log`, `config`, `git`, `yaml_io`) | `src/west/log.py`, `src/west/configuration.py` | `done` | Layered INI config, ANSI logger, git runner, PyYAML-compatible emitter |
| 2 | `rust/app` (`manifest`, `extensions`) | `src/west/manifest.py`, `west-commands.yml` | `done` | Full `Manifest`, `Project`, `Remote`, recursive imports, group and project filters, `--resolve`, `--freeze`, `--untracked`, `--active-only` |
| 3 | `rust/app` (commands wave 3) | `topdir`, `config`, `list`, `manifest`, `help`, `selfupdate`, aliases | `done` | Rust implementation |
| 4 | `rust/app` (commands wave 4) | `init`, `update`, `status`, `diff`, `forall`, `grep`, `compare` | `done` | 46/46 replay plus live git E2E tests |
| 5 | `rust-anything app lift` + bridge | Rust binary, extension bridge | `done` | Built-ins are Rust; extension commands run the original Python west |
| 6 | `rust/protocol-schema` + `hx schema` | HFP 3.0 single-source schema compiler (`protocol`/`persistence`/`ipc_pod`/`mod_abi`), single binary `hx`/`hx.exe` | `done` | Cortex-M0 10B SoA Flash tables, `validate`/`gen`/`verify`/`inspect`/`self-check`; preserves 46/46 `west` 1.5.99 CLI replay |

## Known gaps

None. Path, name, and auto caches are implemented, including the auto-cache `.info` file and mirror updates.
- Extension commands require a Python interpreter and the west source tree. The binary discovers `<repo>/src/west/app/main.py` and `<repo>/.venv`, or accepts `WEST_PYTHONPATH` and `WEST_PYTHON`.

## Out of scope

- `doc/conf.py` (Sphinx documentation build configuration)
