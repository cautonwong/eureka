use std::process::ExitCode;

use crate::cli::west::commands::WestContext;
use crate::cli::west::config::ConfigFile;
use crate::cli::west::help;

pub fn run(ctx: &mut WestContext, args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        if let Some(h) = help::builtin_command_help("config") {
            print!("{h}");
        }
        return ExitCode::SUCCESS;
    }

    let mut list = false;
    let mut list_paths = false;
    let mut list_search_paths = false;
    let mut delete = false;
    let mut delete_all = false;
    let mut append = false;
    let mut configfile: Option<ConfigFile> = None;
    let mut positional: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-l" | "--list" => list = true,
            "--list-paths" => list_paths = true,
            "--list-search-paths" => list_search_paths = true,
            "-d" | "--delete" => delete = true,
            "-D" | "--delete-all" => delete_all = true,
            "-a" | "--append" => append = true,
            "--system" => configfile = Some(ConfigFile::System),
            "--global" => configfile = Some(ConfigFile::Global),
            "--local" => configfile = Some(ConfigFile::Local),
            "--" => {
                positional.extend(args[i + 1..].iter().cloned());
                break;
            }
            other if other.starts_with('-') && positional.is_empty() => {
                eprintln!("west config: error: unrecognized arguments: {other}");
                return ExitCode::from(2);
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }

    let name = positional.first().cloned();
    let value = positional.get(1).cloned();

    if list || list_paths || list_search_paths {
        if name.is_some() {
            let flag = if list {
                "-l"
            } else if list_paths {
                "--list-paths"
            } else {
                "--list-search-paths"
            };
            eprintln!("west config: error: {flag} cannot be combined with name argument");
            return ExitCode::from(2);
        }
        let what = configfile.unwrap_or(ConfigFile::All);
        if list_paths {
            for p in ctx.config.get_existing_paths(what) {
                ctx.log.inf(&p.to_string_lossy(), false);
            }
        } else if list_search_paths {
            for p in ctx.config.get_search_paths(what) {
                ctx.log.inf(&p.to_string_lossy(), false);
            }
        } else {
            for (k, v) in ctx.config.items(what) {
                ctx.log.inf(&format!("{k}={v}"), false);
            }
        }
        return ExitCode::SUCCESS;
    }

    let Some(opt_name) = name else {
        eprintln!(
            "west config: error: missing argument name (to list all options and values, use -l)"
        );
        return ExitCode::from(2);
    };

    if append && value.is_none() {
        eprintln!("west config: error: -a requires both name and value");
        return ExitCode::from(2);
    }

    if !opt_name.contains('.') {
        ctx.log.err(
            &format!(
                "invalid configuration option \"{opt_name}\"; expected \"section.key\" format"
            ),
            true,
        );
        return ExitCode::from(1);
    }

    if delete || delete_all {
        let targets: Vec<ConfigFile> = if delete_all {
            vec![ConfigFile::All]
        } else if let Some(cf) = configfile {
            vec![cf]
        } else {
            vec![ConfigFile::Local, ConfigFile::Global]
        };
        for (idx, cf) in targets.iter().enumerate() {
            match ctx.config.delete(&opt_name, *cf) {
                Ok(true) => return ExitCode::SUCCESS,
                Ok(false) => {
                    if idx + 1 == targets.len() {
                        ctx.log
                            .dbg(&format!("{opt_name} was not set in requested location(s)"));
                        return ExitCode::from(1);
                    }
                }
                Err(e) => {
                    ctx.log.err(&e, true);
                    return ExitCode::from(1);
                }
            }
        }
        return ExitCode::from(1);
    }

    let Some(val) = value else {
        let what = configfile.unwrap_or(ConfigFile::All);
        match ctx.config.get(&opt_name, what) {
            Some(v) => {
                ctx.log.inf(&v, false);
                return ExitCode::SUCCESS;
            }
            None => {
                ctx.log.err(&format!("{opt_name} is unset"), false);
                return ExitCode::from(1);
            }
        }
    };

    let target = configfile.unwrap_or(ConfigFile::Local);
    let final_val = if append {
        let Some(existing) = ctx.config.get(&opt_name, target) else {
            ctx.log.err(
                &format!(
                    "option {opt_name} not found in the {} configuration file",
                    target.name()
                ),
                true,
            );
            return ExitCode::from(1);
        };
        format!("{existing}{val}")
    } else {
        val
    };

    if let Err(e) = ctx.config.set(&opt_name, &final_val, target) {
        ctx.log.err(&e, true);
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}
