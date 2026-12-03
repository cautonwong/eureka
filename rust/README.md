# Rust west

`rust/app` is a Rust implementation of the Zephyr west CLI. It targets west 1.5.99. Built-in commands run in Rust. Discovered Python extension commands run through the original west package.

## Build and test

Run these commands from the repository root.

```sh
cargo build --release --manifest-path rust/app/Cargo.toml
cargo test --manifest-path rust/app/Cargo.toml
cargo fmt --manifest-path rust/app/Cargo.toml --check
cargo clippy --manifest-path rust/app/Cargo.toml --all-targets -- -D warnings
```

The release binary is `rust/app/target/release/west`.

## Extension commands

west loads extension commands from `west-commands.yml` files declared by manifest projects. The Rust binary discovers the same commands and runs them through the original Python package:

```sh
python -m west.app.main <command> ...
```

The binary looks for `src/west/app/main.py` in the executable's ancestors and the current directory. It looks for the interpreter in `<repo>/.venv`, then on `PATH`. Override either lookup with `WEST_PYTHONPATH` and `WEST_PYTHON`.

This path needs the Python dependencies that west declares in `pyproject.toml`.

## Tests

`rust/app-cases/` holds the recorded CLI cases. `tests/app_cases.rs` runs them with trycmd against an isolated, empty config. `tests/e2e_git_commands.rs` builds real local git repositories and exercises `init`, `update`, transitive imports, `list`, `diff`, `status`, `compare`, `forall`, `grep`, and `config`.

## Known gaps

- `west update --stats` accepts the flag but does not print timings.
- `west update --name-cache`, `--path-cache`, `--submodule-init-config`, and `update.auto-cache` accept the flags but do not use a cache.

See [MAP.md](MAP.md) and [DECISIONS.md](DECISIONS.md) for the port state and the architecture decisions.
