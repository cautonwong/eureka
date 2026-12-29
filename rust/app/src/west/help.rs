use crate::cli::west::extensions::ExtCommandGroup;

pub const WEST_VERSION: &str = "v1.5.99";

pub const TOP_LEVEL_USAGE: &str = "usage: west [-h] [-z ZEPHYR_BASE] [-v] [-q] [-V] <command> ...";

const TOP_LEVEL_HEADER: &str = r#"usage: west [-h] [-z ZEPHYR_BASE] [-v] [-q] [-V] <command> ...

The Zephyr RTOS meta-tool.

optional arguments:
  -h, --help            get help for west or a command
  -z ZEPHYR_BASE, --zephyr-base ZEPHYR_BASE
                        Override the Zephyr base directory. The default is
                        the manifest project with path "zephyr".
  -v, --verbose         Display verbose output. May be given multiple times
                        to increase verbosity.
  -q, --quiet           Display less verbose output. May be given multiple
                        times to decrease verbosity.
  -V, --version         print the program version and exit

built-in commands for managing git repositories:
  init:                 create a west workspace
  update:               update projects described in west manifest
  list:                 print information about projects
  manifest:             manage the west manifest
  compare:              compare project status against the manifest
  diff:                 "git diff" for one or more projects
  status:               "git status" for one or more projects
  forall:               run a command in one or more local projects
  grep:                 run grep or a grep-like tool in one or more local
                        projects

other built-in commands:
  help:                 get help for west or a command
  config:               get or set config file values
  topdir:               print the top level directory of the workspace
"#;

pub fn format_top_level_help(
    ext_groups: Option<&[ExtCommandGroup]>,
    aliases: &[(String, String)],
) -> String {
    let mut out = String::from(TOP_LEVEL_HEADER);
    match ext_groups {
        None => {
            out.push_str(
                "\nCannot load extension commands; help for them is not available.\n(To debug, try: \"west -vv manifest --validate\".)\n",
            );
        }
        Some(groups) => {
            for grp in groups {
                out.push_str(&format!(
                    "\nextension commands from project {} (path: {}):\n",
                    grp.project_name, grp.project_path
                ));
                for spec in &grp.specs {
                    let label = format!("{}:", spec.name);
                    if label.len() <= 21 {
                        out.push_str(&format!("  {label:<22}{}\n", spec.help));
                    } else {
                        out.push_str(&format!(
                            "  {label}\n                        {}\n",
                            spec.help
                        ));
                    }
                }
            }
        }
    }
    if !aliases.is_empty() {
        out.push_str("\naliases:\n");
        for (name, val) in aliases {
            let label = format!("{name}:");
            if label.len() <= 21 {
                out.push_str(&format!("  {label:<22}{val}\n"));
            } else {
                out.push_str(&format!("  {label}\n                        {val}\n"));
            }
        }
    }
    out.push_str("\nRun \"west help <command>\" for help on each <command>.\n");
    out
}

pub fn builtin_command_help(cmd: &str) -> Option<&'static str> {
    match cmd {
        "init" => Some(include_str!("help_docs/init.txt")),
        "update" => Some(include_str!("help_docs/update.txt")),
        "list" => Some(include_str!("help_docs/list.txt")),
        "manifest" => Some(include_str!("help_docs/manifest.txt")),
        "compare" => Some(include_str!("help_docs/compare.txt")),
        "diff" => Some(include_str!("help_docs/diff.txt")),
        "status" => Some(include_str!("help_docs/status.txt")),
        "forall" => Some(include_str!("help_docs/forall.txt")),
        "grep" => Some(include_str!("help_docs/grep.txt")),
        "config" => Some(include_str!("help_docs/config.txt")),
        "topdir" => Some(include_str!("help_docs/topdir.txt")),
        "schema" => Some(include_str!("help_docs/schema.txt")),
        "sync" => Some(include_str!("help_docs/sync.txt")),
        "build" => Some(include_str!("help_docs/build.txt")),
        "cbb" => Some(include_str!("help_docs/cbb.txt")),
        "modules" => Some(include_str!("help_docs/modules.txt")),
        "help" => Some(
            "usage: west help [-h] [command]\n\nPrint information about west or a command.\n\npositional arguments:\n  command     command to get help for\n\noptional arguments:\n  -h, --help  show this help message and exit\n",
        ),
        _ => None,
    }
}
