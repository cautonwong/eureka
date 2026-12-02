use std::io::IsTerminal;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verbosity {
    Quiet = 0,
    Err = 1,
    Wrn = 2,
    Inf = 3,
    Dbg = 4,
    DbgMore = 5,
    DbgExtreme = 6,
}

impl Verbosity {
    pub fn from_delta(verbose: i32, quiet: i32) -> Self {
        let level = (3 + verbose - quiet).clamp(0, 6);
        match level {
            0 => Self::Quiet,
            1 => Self::Err,
            2 => Self::Wrn,
            3 => Self::Inf,
            4 => Self::Dbg,
            5 => Self::DbgMore,
            _ => Self::DbgExtreme,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Logger {
    pub verbosity: Verbosity,
    pub color_ui: bool,
}

impl Logger {
    pub fn new(verbosity: Verbosity, color_ui: bool) -> Self {
        Self {
            verbosity,
            color_ui,
        }
    }

    fn use_stdout_color(&self) -> bool {
        self.color_ui && std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none()
    }

    fn use_stderr_color(&self) -> bool {
        self.color_ui && std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none()
    }

    pub fn dbg(&self, msg: &str) {
        if self.verbosity >= Verbosity::Dbg {
            println!("{msg}");
        }
    }

    pub fn inf(&self, msg: &str, colorize: bool) {
        if self.verbosity >= Verbosity::Inf {
            if colorize && self.use_stdout_color() {
                println!("\x1b[92m{msg}\x1b[0m");
            } else {
                println!("{msg}");
            }
        }
    }

    pub fn banner(&self, msg: &str) {
        self.inf(&format!("=== {msg}"), true);
    }

    pub fn small_banner(&self, msg: &str) {
        self.inf(&format!("--- {msg}"), true);
    }

    pub fn wrn(&self, msg: &str) {
        if self.verbosity >= Verbosity::Wrn {
            if self.use_stderr_color() {
                eprintln!("\x1b[93mWARNING: {msg}\x1b[0m");
            } else {
                eprintln!("WARNING: {msg}");
            }
        }
    }

    pub fn err(&self, msg: &str, fatal: bool) {
        if self.verbosity >= Verbosity::Err {
            let prefix = if fatal { "FATAL ERROR: " } else { "ERROR: " };
            if self.use_stderr_color() {
                eprintln!("\x1b[91m{prefix}{msg}\x1b[0m");
            } else {
                eprintln!("{prefix}{msg}");
            }
        }
    }
}
