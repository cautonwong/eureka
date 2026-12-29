pub mod build_cmd;
pub mod cbb_cmd;
pub mod config_cmd;
pub mod forall_grep;
pub mod init_cmd;
pub mod list_cmd;
pub mod manifest_cmd;
pub mod module_cmd;
pub mod schema_cmd;
pub mod status_diff_compare;
pub mod topdir;
pub mod update_cmd;

use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::cli::west::config::{ConfigFile, Configuration};
use crate::cli::west::extensions::{self, ExtCommandGroup};
use crate::cli::west::help;
use crate::cli::west::log::{Logger, Verbosity};
use crate::cli::west::manifest::{ImportFlag, Manifest};

pub struct WestContext {
    pub topdir: Option<PathBuf>,
    pub config: Configuration,
    pub log: Logger,
}

impl WestContext {
    pub fn no_workspace_error(&self, cmd_name: &str) -> ExitCode {
        let cwd = env::current_dir()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| ".".to_string());
        self.log.err(
            &format!(
                "no west workspace found from \"{cwd}\"; \"west {cmd_name}\" requires one.\nThings to try:\n  - Change directory to somewhere inside a west workspace and retry.\n  - Set ZEPHYR_BASE to a zephyr repository path in a west workspace.\n  - Run \"west init\" to set up a workspace here.\n  - Run \"west init -h\" for additional information.\n"
            ),
            true,
        );
        ExitCode::from(1)
    }

    fn load_extensions(&self) -> Option<Vec<ExtCommandGroup>> {
        let topdir = self.topdir.as_ref()?;
        let mf = Manifest::from_topdir(topdir, &self.config, ImportFlag::Default).ok()?;
        Some(extensions::discover_extensions(&mf, &self.config))
    }
}

struct EarlyArgs {
    zephyr_base: Option<String>,
    verbose: i32,
    quiet: i32,
    version: bool,
    help: bool,
    command: Option<String>,
    cmd_args: Vec<String>,
}

fn parse_early_args(argv: &[String]) -> EarlyArgs {
    let mut early = EarlyArgs {
        zephyr_base: None,
        verbose: 0,
        quiet: 0,
        version: false,
        help: false,
        command: None,
        cmd_args: Vec::new(),
    };
    let mut i = 0;
    while i < argv.len() {
        let a = argv[i].as_str();
        match a {
            "-h" | "--help" => early.help = true,
            "-V" | "--version" => early.version = true,
            "-v" | "--verbose" => early.verbose += 1,
            "-q" | "--quiet" => early.quiet += 1,
            "-z" | "--zephyr-base" => {
                if i + 1 < argv.len() {
                    i += 1;
                    early.zephyr_base = Some(argv[i].clone());
                }
            }
            s if s.starts_with("--zephyr-base=") => {
                early.zephyr_base = Some(s["--zephyr-base=".len()..].to_string());
            }
            s if s.starts_with("-v") && s[1..].bytes().all(|b| b == b'v') => {
                early.verbose += (s.len() - 1) as i32;
            }
            s if s.starts_with("-q") && s[1..].bytes().all(|b| b == b'q') => {
                early.quiet += (s.len() - 1) as i32;
            }
            other if !other.starts_with('-') => {
                early.command = Some(other.to_string());
                early.cmd_args = argv[i + 1..].to_vec();
                break;
            }
            _ => {}
        }
        i += 1;
    }
    early
}

fn discover_topdir(zephyr_base_override: Option<&str>) -> Option<PathBuf> {
    if let Some(zb) = zephyr_base_override
        && let Ok(wd) = util_rs::port::west_dir(Some(serde_json::Value::String(zb.to_string())))
    {
        return Path::new(&wd).parent().map(Path::to_path_buf);
    }
    if let Ok(wd) = util_rs::port::west_dir(None) {
        return Path::new(&wd).parent().map(Path::to_path_buf);
    }
    None
}

pub fn run_cli(argv: &[String]) -> ExitCode {
    let early = parse_early_args(argv);
    let topdir = discover_topdir(early.zephyr_base.as_deref());
    let config = match Configuration::load(topdir.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("FATAL ERROR: {e}");
            return ExitCode::from(1);
        }
    };
    let color_ui = config.get_bool("color.ui", true, ConfigFile::All);
    let verbosity = Verbosity::from_delta(early.verbose, early.quiet);
    let mut ctx = WestContext {
        topdir,
        config,
        log: Logger::new(verbosity, color_ui),
    };

    if early.version {
        ctx.log
            .inf(&format!("West version: {}", help::WEST_VERSION), false);
        return ExitCode::SUCCESS;
    }

    if early.help || early.command.is_none() {
        let exts = ctx.load_extensions();
        let aliases = ctx.config.aliases();
        print!("{}", help::format_top_level_help(exts.as_deref(), &aliases));
        return ExitCode::SUCCESS;
    }

    let Some(cmd_name) = early.command else {
        return ExitCode::SUCCESS;
    };

    dispatch_command(&mut ctx, &cmd_name, &early.cmd_args, argv, 0)
}

fn dispatch_command(
    ctx: &mut WestContext,
    cmd_name: &str,
    cmd_args: &[String],
    raw_argv: &[String],
    alias_depth: usize,
) -> ExitCode {
    match cmd_name {
        "topdir" => topdir::run(ctx, cmd_args),
        "config" => config_cmd::run(ctx, cmd_args),
        "list" => list_cmd::run(ctx, cmd_args),
        "manifest" => manifest_cmd::run(ctx, cmd_args),
        "init" => init_cmd::run(ctx, cmd_args),
        "update" => update_cmd::run(ctx, cmd_args),
        "sync" => update_cmd::run_sync(ctx, cmd_args),
        "build" => build_cmd::run(ctx, cmd_args),
        "cbb" => cbb_cmd::run(ctx, cmd_args),
        "status" => status_diff_compare::run_status(ctx, cmd_args),
        "diff" => status_diff_compare::run_diff(ctx, cmd_args),
        "compare" => status_diff_compare::run_compare(ctx, cmd_args),
        "forall" => forall_grep::run_forall(ctx, cmd_args),
        "grep" => forall_grep::run_grep(ctx, cmd_args),
        "selfupdate" => forall_grep::run_selfupdate(ctx, cmd_args),
        "schema" => schema_cmd::run(ctx, cmd_args),
        "modules" => module_cmd::run(ctx, cmd_args),
        "help" => run_help(ctx, cmd_args),
        other => {
            // Check aliases from config `[alias]`
            if alias_depth < 16
                && let Some(alias_val) = ctx.config.get(&format!("alias.{other}"), ConfigFile::All)
                && let Some(mut parts) = shlex::split(&alias_val)
                && !parts.is_empty()
            {
                let target_cmd = parts.remove(0);
                parts.extend(cmd_args.iter().cloned());
                return dispatch_command(ctx, &target_cmd, &parts, raw_argv, alias_depth + 1);
            }

            // Check external extension commands (`west-commands.yml`, ADR-002)
            if let Some(groups) = ctx.load_extensions() {
                for grp in groups {
                    if let Some(spec) = grp.specs.into_iter().find(|s| s.name == other) {
                        return extensions::run_extension_command(&spec, raw_argv);
                    }
                }
            }

            eprintln!("{}", help::TOP_LEVEL_USAGE);
            if ctx.topdir.is_none() {
                eprintln!(
                    "west: unknown command \"{other}\"; do you need to run this inside a workspace?"
                );
            } else {
                eprintln!("west: unknown command \"{other}\"; workspace has no such command");
            }
            ExitCode::from(1)
        }
    }
}

fn run_help(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        let exts = ctx.load_extensions();
        let aliases = ctx.config.aliases();
        print!("{}", help::format_top_level_help(exts.as_deref(), &aliases));
        return ExitCode::SUCCESS;
    }
    let target = args[0].as_str();
    if let Some(h) = help::builtin_command_help(target) {
        print!("{h}");
        return ExitCode::SUCCESS;
    }
    if let Some(alias_val) = ctx.config.get(&format!("alias.{target}"), ConfigFile::All) {
        println!("west {target}: alias for \"west {alias_val}\"");
        return ExitCode::SUCCESS;
    }
    eprintln!("{}", help::TOP_LEVEL_USAGE);
    eprintln!("west: unknown command \"{target}\"");
    ExitCode::from(1)
}
