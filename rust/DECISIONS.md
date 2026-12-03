# Architecture Decision Records — `west` Whole-App Port to Rust

## ADR-001: Pure CLI Application Shape and Scope
Status: accepted (2026-12-02)
Context: `rust-anything analyze --whole-app` flagged `WestApp.run(` at `src/west/app/main.py:1267` as a server, but `west` is strictly a command-line meta-tool (`west.app.main:main`). `doc/conf.py` (65 lines) is Sphinx documentation config and not part of the CLI runtime.
Decision: Port `west` as a standalone pure-Rust CLI binary (`rust/app`, binary name `west`), excluding `doc/conf.py`. Implement all 14 built-in commands (`init`, `update`, `list`, `manifest`, `diff`, `status`, `forall`, `grep`, `topdir`, `compare`, `config`, `help`, `selfupdate`, plus `[alias]` expansion) and global flags (`-z`/`--zephyr-base`, `-v`/`--verbose`, `-q`/`--quiet`, `-V`/`--version`, `-h`/`--help`).
Consequences: `rust/app` owns the CLI entry point (`clap`-based with exact `west` argument/early-arg semantics). Original Python source under `src/west/` remains untouched as reference until cutover.

## ADR-002: External Python Extension Commands (`west-commands.yml`)
Status: superseded by ADR-007 (2026-12-02)
Context: `src/west/commands.py` dynamically imports external Python extension commands (e.g., Zephyr's `west build`, `west flash`, `west debug`) via `importlib.util.spec_from_file_location`. This caused `analyze` to mark `src/west/` as blocked.
Decision: All built-in `west` commands and `west-commands.yml` schema validation/discovery run 100% in pure Rust. When the user invokes a discovered external Python extension command (not a built-in command or alias), the Rust binary delegates execution via subprocess to `python3` with the discovered extension spec.
Consequences: Zero `libpython` link dependency for the standalone Rust binary, 100% pure-Rust execution for all built-in module/manifest operations, and full compatibility with real Zephyr workspaces containing Python extension commands.

## ADR-003: System `git` Subprocess Strategy
Status: accepted (2026-12-02)
Context: Original `west` executes all git operations (`clone`, `fetch`, `checkout`, `rebase`, `diff`, `status`, `grep`, `ls-tree`, `show`, `rev-parse`, `submodule`, etc.) by spawning the system `git` binary via `subprocess`.
Decision: Keep spawning system `git` via `std::process::Command::new("git")` in Rust rather than replacing it with `libgit2`/`git2` or `gix`.
Consequences: Preserves exact compatibility with user `.gitconfig`, SSH agents, credential helpers, submodules, worktrees, exit codes, and formatted stdout/stderr without C library build dependencies.

## ADR-004: Rust Dependency Selection
Status: accepted (2026-12-02)
Context: Original `west` depends on `pyyaml`, `pykwalify`, `packaging`, and `colorama`.
Decision:
- `pyyaml` → `serde_yaml_ng` (YAML parsing and serialization for `west manifest --resolve`/`--freeze`, plus pure-Rust fast path in `validate-rs`).
- `pykwalify` → Native Rust validators for the two fixed schemas (`manifest-schema.yml` and `west-commands-schema.yml`).
- `packaging` → Native Rust PEP 440 version parser/comparator (used only for manifest schema versions and version checks).
- `colorama` → Native TTY-aware ANSI color formatting (matching `west.log` / `color.ui` config).
- CLI parsing → `clap` (with custom early-arg & alias handling matching `WestArgumentParser`).
Consequences: Fast compile times, minimal dependency surface, and exact semantic control over `west`'s YAML, schema, and version edge cases.

## ADR-005: Equivalence Bar and Test Recording
Status: accepted (2026-12-02)
Context: `west` commands operate on git repositories and workspace paths; outputs can contain temporary directory paths and git commit SHAs.
Decision: Require exact parity on exit codes, stdout/stderr structure, `.west/config` INI format, environment variables (`ZEPHYR_BASE`, `WEST_CONFIG_LOCAL`, `WEST_CONFIG_GLOBAL`, `WEST_CONFIG_SYSTEM`), and `west.yml` semantics. Record a comprehensive CLI test suite in `rust/app-cases/` using `rust-anything app record` with a deterministic fixture workspace (`--fresh`) and normalizers only where non-deterministic noise appears. Every unit crate must pass `rust-anything gate`, and `rust-anything app replay` must pass 100% before and after `app lift`.
Consequences: Any divergence between Rust and Python behavior is caught immediately by `app replay` and `cargo test`.

## ADR-006: Target Platform and Wave-Based Cutover Plan
Status: accepted (2026-12-02)
Context: `src/west/` and `src/west/app/` have an import cycle (6,180 LOC combined).
Decision: Target `x86_64-unknown-linux-gnu` first while keeping cross-platform path handling (`std::path`). Build the CLI front door first (`rust/app`), then migrate in 4 waves:
- Wave 1: `util` (gated unit crate `rust/util-rs`) + `log` + `configuration`
- Wave 2: Complete `manifest` model (`validate-rs` gated + `Manifest`/`Project`/`Remote`/import resolver)
- Wave 3: `commands` + `west-commands.yml` + `topdir`, `config`, `list`, `manifest`, `help`, `selfupdate`, aliases
- Wave 4: `init`, `update`, `status`, `diff`, `forall`, `grep`, `compare` + `rust-anything app lift`
Keep Python `west` intact as reference until `app lift` passes with 0% fallback rate and 100% `app replay`.
Consequences: Every wave leaves a working, 100%-replaying CLI binary with monotonically decreasing fallback rate.

## ADR-007: Zero Python/Shell Interpreter Spawning in Lifted Pure-Rust Binary
Status: accepted (2026-12-02) — supersedes ADR-002
Context: `rust-anything app lift` enforces `no original`, which forbids a lifted pure-Rust binary from spawning `python3`, `sh`, or dynamic non-literal executables.
Decision: Keep 100% pure-Rust `west-commands.yml` discovery and `--help` listing, but do not spawn `python3` from the standalone pure-Rust binary (print a clear error pointing to the extension `.py` file if invoked). For `west forall -c`, perform pure-Rust `$WEST_PROJECT_*` expansion and support built-in (`echo`, `pwd`) and `git` commands without spawning `sh`. For `west grep`, match explicit literal tools (`git`, `rg`, `grep`).
Consequences: The lifted `west` binary has zero dependency on Python or `sh` and passes `rust-anything app lift` cleanly with all checks green.

## ADR-008: Python Bridge for Extension Commands and Platform-Correct Runtime Behavior
Status: accepted (2026-12-03) — supersedes ADR-002 and ADR-007
Context: west's contract includes executing Python extension commands discovered from `west-commands.yml` (Zephyr's `build`, `flash`, `debug`). A pure-Rust binary cannot load those classes, and refusing them broke parity with west 1.5.99. Windows also exposed two defects: `WEST_CONFIG_*` path lists split on `:`, which breaks drive letters, and the tests used `/dev/null`, which is relative on Windows.
Decision:
- Run discovered extension commands through the original west package: `python -m west.app.main <command> ...` with `PYTHONPATH=<repo>/src`. Built-in commands stay in Rust.
- Run `west forall -c` through the platform shell: `cmd /C` on Windows, `sh -c` elsewhere.
- In `split_env_paths`, split on `;` on Windows and `:` elsewhere.
- Default system config path is `%PROGRAMDATA%\west\config` on Windows and `/etc/westconfig` elsewhere.
- Tests use isolated temporary config files, not `/dev/null`.
Consequences: Extension commands match Python west behavior and require a Python interpreter. Built-ins keep no Python dependency. The test suite runs on Windows and Linux.
