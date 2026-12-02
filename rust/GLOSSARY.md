# Domain Glossary — `west` Python to Rust

| Original Term (`west`) | Meaning | Rust Name (`rust/app` & unit crates) |
| --- | --- | --- |
| `topdir` / `west_topdir` | Root directory containing `.west/` and project checkouts | `util_rs::port::west_topdir` / `PathBuf` |
| `westdir` / `west_dir` | `<topdir>/.west` metadata directory | `util_rs::port::west_dir` / `PathBuf` |
| `ConfigFile` (`ALL`, `SYSTEM`, `GLOBAL`, `LOCAL`) | Configuration file precedence layers | `config::ConfigFile` |
| `Configuration` | Layered INI config manager (`.west/config`, `~/.westconfig`, `/etc/westconfig`) | `config::Configuration` |
| `Manifest` | Parsed & resolved `west.yml` workspace manifest | `manifest::Manifest` |
| `Project` | External git repository declared under `manifest.projects` | `manifest::Project` |
| `ManifestProject` | Special project entry representing the manifest repository (`manifest.self`) | `manifest::Project` (`is_manifest_project: bool`) |
| `Remote` | Named URL base (`name`, `url-base`) | `manifest::Remote` |
| `Defaults` | Default remote name and revision (`master` if omitted) | `manifest::Defaults` |
| `Submodule` | Git submodule declaration (`path`, optional `name`) | `manifest::Submodule` |
| `ImportFlag` | Bitflags controlling recursive manifest import behavior | `manifest::ImportFlag` |
| `group-filter` / `is_group` | Project group enable/disable filter list (`+grp` / `-grp`) | `manifest::is_group`, `manifest::GroupFilter` |
| `project-filter` / `PFR` | Regex-based active/inactive project filter from `manifest.project-filter` | `manifest::ProjectFilter` |
| `manifest-rev` / `refs/heads/manifest-rev` | Local git branch tracking last-updated manifest revision | `manifest::QUAL_MANIFEST_REV_BRANCH` |
| `WestCommand` | Built-in or extension CLI subcommand | `commands::WestContext` + command handlers |
| `WestExtCommandSpec` | Discovered external command from `west-commands.yml` | `extensions::ExtCommandSpec` |
| `Verbosity` | Log verbosity level (`QUIET`, `ERR`, `WRN`, `INF`, `DBG`, `DBG_MORE`, `DBG_EXTREME`) | `log::Verbosity` |
| `EarlyArgs` | Pre-parsed top-level flags (`-z`, `-v`, `-q`, `-V`, `-h`, `command`) | `cli::EarlyArgs` |
