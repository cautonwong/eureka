use std::path::PathBuf;
use std::process::ExitCode;

use protocol_schema::adapters::loader::{FsArtifactStore, FsSchemaReader};
use protocol_schema::application::codegen::generate_all;
use protocol_schema::application::hfp_bundle::{
    HfpBundlePaths, render_bundle_with_paths, verify_bundle_with_options, write_bundle_with_paths,
};
use protocol_schema::application::inspect::{format_inspection_text, inspect_schemas};
use protocol_schema::application::self_check::run_self_check;
use protocol_schema::application::verify::{VerifyIssueKind, verify_artifacts};
use protocol_schema::ports::{ArtifactStore, SchemaReader};
use protocol_schema::validate_all;

use crate::cli::west::commands::WestContext;
use crate::cli::west::help;

pub fn run(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        if let Some(h) = help::builtin_command_help("schema") {
            print!("{h}");
        }
        return ExitCode::SUCCESS;
    }

    match args[0].as_str() {
        "self-check" => run_self_check_cmd(ctx),
        "validate" => run_validate_cmd(ctx, &args[1..]),
        "gen" | "generate" => run_gen_cmd(ctx, &args[1..]),
        "verify" => run_verify_cmd(ctx, &args[1..]),
        "inspect" => run_inspect_cmd(ctx, &args[1..]),
        "hfp-bundle" => run_hfp_bundle_cmd(ctx, &args[1..]),
        other => {
            ctx.log.err(
                &format!(
                    "hx schema: unknown subcommand \"{other}\" (expected validate, gen, verify, inspect, self-check, hfp-bundle)"
                ),
                true,
            );
            ExitCode::from(2)
        }
    }
}

fn run_self_check_cmd(ctx: &WestContext) -> ExitCode {
    let res = run_self_check();
    if res.is_ok() {
        println!(
            "protocol-schema self-check ok ({} positive/negative fixtures passed)",
            res.passed
        );
        ExitCode::SUCCESS
    } else {
        for f in &res.failures {
            ctx.log.err(&format!("self-check failure: {f}"), true);
        }
        ExitCode::from(1)
    }
}

fn run_validate_cmd(ctx: &WestContext, args: &[String]) -> ExitCode {
    let inputs = parse_input_paths(args);
    if inputs.is_empty() {
        ctx.log.err(
            "hx schema validate: specify at least one schema file or directory",
            true,
        );
        return ExitCode::from(2);
    }
    let reader = FsSchemaReader::new(inputs);
    let schemas = match reader.load_schemas() {
        Ok(s) => s,
        Err(e) => {
            ctx.log.err(&e.to_string(), true);
            return ExitCode::from(1);
        }
    };
    let diag = validate_all(&schemas);
    if !diag.is_empty() {
        for err in &diag.errors {
            ctx.log.err(&err.to_string(), true);
        }
        return ExitCode::from(1);
    }
    println!(
        "schema validate ok ({} schema file(s) validated, 0 errors)",
        schemas.len()
    );
    ExitCode::SUCCESS
}

fn run_gen_cmd(ctx: &WestContext, args: &[String]) -> ExitCode {
    let (inputs, out_dir, _) = match parse_io_args(args) {
        Ok(v) => v,
        Err(msg) => {
            ctx.log.err(&format!("hx schema gen: {msg}"), true);
            return ExitCode::from(2);
        }
    };
    let Some(out_dir) = out_dir else {
        ctx.log
            .err("hx schema gen: missing required `-o/--out <dir>`", true);
        return ExitCode::from(2);
    };
    if inputs.is_empty() {
        ctx.log.err(
            "hx schema gen: specify at least one schema file or directory",
            true,
        );
        return ExitCode::from(2);
    }

    let reader = FsSchemaReader::new(inputs);
    let schemas = match reader.load_schemas() {
        Ok(s) => s,
        Err(e) => {
            ctx.log.err(&e.to_string(), true);
            return ExitCode::from(1);
        }
    };
    let diag = validate_all(&schemas);
    if !diag.is_empty() {
        for err in &diag.errors {
            ctx.log.err(&err.to_string(), true);
        }
        return ExitCode::from(1);
    }

    let artifacts = match generate_all(&schemas) {
        Ok(a) => a,
        Err(e) => {
            ctx.log.err(&e.to_string(), true);
            return ExitCode::from(1);
        }
    };

    let store = FsArtifactStore::new(out_dir.clone());
    for art in &artifacts {
        if let Err(e) = store.write_artifact(art) {
            ctx.log.err(&e.to_string(), true);
            return ExitCode::from(1);
        }
    }
    println!(
        "schema gen ok ({} schema(s) -> {} artifact(s) written to {})",
        schemas.len(),
        artifacts.len(),
        out_dir.display()
    );
    ExitCode::SUCCESS
}

fn run_verify_cmd(ctx: &WestContext, args: &[String]) -> ExitCode {
    let (inputs, out_dir, strict_stale) = match parse_io_args(args) {
        Ok(v) => v,
        Err(msg) => {
            ctx.log.err(&format!("hx schema verify: {msg}"), true);
            return ExitCode::from(2);
        }
    };
    let Some(out_dir) = out_dir else {
        ctx.log
            .err("hx schema verify: missing required `-o/--out <dir>`", true);
        return ExitCode::from(2);
    };
    if inputs.is_empty() {
        ctx.log.err(
            "hx schema verify: specify at least one schema file or directory",
            true,
        );
        return ExitCode::from(2);
    }

    let reader = FsSchemaReader::new(inputs);
    let schemas = match reader.load_schemas() {
        Ok(s) => s,
        Err(e) => {
            ctx.log.err(&e.to_string(), true);
            return ExitCode::from(1);
        }
    };
    let diag = validate_all(&schemas);
    if !diag.is_empty() {
        for err in &diag.errors {
            ctx.log.err(&err.to_string(), true);
        }
        return ExitCode::from(1);
    }

    let artifacts = match generate_all(&schemas) {
        Ok(a) => a,
        Err(e) => {
            ctx.log.err(&e.to_string(), true);
            return ExitCode::from(1);
        }
    };

    let store = FsArtifactStore::new(out_dir);
    let report = match verify_artifacts(&artifacts, &store, strict_stale) {
        Ok(r) => r,
        Err(e) => {
            ctx.log.err(&e.to_string(), true);
            return ExitCode::from(1);
        }
    };
    if report.is_clean() {
        println!(
            "schema verify ok ({} artifact(s) match byte-for-byte)",
            report.checked_count
        );
        ExitCode::SUCCESS
    } else {
        for issue in &report.issues {
            let tag = match issue.kind {
                VerifyIssueKind::Missing => "MISSING",
                VerifyIssueKind::ContentDrift => "DRIFT",
                VerifyIssueKind::StaleExtraFile => "STALE",
            };
            ctx.log.err(
                &format!("schema verify [{tag}]: {}", issue.path.display()),
                true,
            );
        }
        ExitCode::from(1)
    }
}

fn run_inspect_cmd(ctx: &WestContext, args: &[String]) -> ExitCode {
    let mut json_mode = false;
    let mut inputs = Vec::new();
    for a in args {
        match a.as_str() {
            "--json" => json_mode = true,
            "-h" | "--help" => {
                if let Some(h) = help::builtin_command_help("schema") {
                    print!("{h}");
                }
                return ExitCode::SUCCESS;
            }
            other => inputs.push(PathBuf::from(other)),
        }
    }
    if inputs.is_empty() {
        ctx.log.err(
            "hx schema inspect: specify at least one schema file or directory",
            true,
        );
        return ExitCode::from(2);
    }

    let reader = FsSchemaReader::new(inputs);
    let schemas = match reader.load_schemas() {
        Ok(s) => s,
        Err(e) => {
            ctx.log.err(&e.to_string(), true);
            return ExitCode::from(1);
        }
    };
    let diag = validate_all(&schemas);
    if !diag.is_empty() {
        for err in &diag.errors {
            ctx.log.err(&err.to_string(), true);
        }
        return ExitCode::from(1);
    }

    let items = inspect_schemas(&schemas);
    if json_mode {
        match serde_json::to_string_pretty(&items) {
            Ok(txt) => println!("{txt}"),
            Err(e) => {
                ctx.log.err(&format!("json serialize failed: {e}"), true);
                return ExitCode::from(1);
            }
        }
    } else {
        print!("{}", format_inspection_text(&items));
    }
    ExitCode::SUCCESS
}

fn parse_input_paths(args: &[String]) -> Vec<PathBuf> {
    args.iter()
        .filter(|a| !a.starts_with('-'))
        .map(PathBuf::from)
        .collect()
}

fn parse_io_args(args: &[String]) -> Result<(Vec<PathBuf>, Option<PathBuf>, bool), String> {
    let mut inputs = Vec::new();
    let mut out_dir = None;
    let mut strict_stale = false;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out" => {
                if i + 1 >= args.len() {
                    return Err("`-o/--out` requires a directory path".to_string());
                }
                i += 1;
                out_dir = Some(PathBuf::from(&args[i]));
            }
            s if s.starts_with("--out=") => {
                out_dir = Some(PathBuf::from(&s["--out=".len()..]));
            }
            "--strict-stale" => strict_stale = true,
            other if other.starts_with('-') => {
                return Err(format!("unknown option `{other}`"));
            }
            other => inputs.push(PathBuf::from(other)),
        }
        i += 1;
    }
    Ok((inputs, out_dir, strict_stale))
}

fn run_hfp_bundle_cmd(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        println!(
            "usage: hx schema hfp-bundle <validate|gen|verify> [--schemas <dir>] [--root <dir>] [--object-gen <dir>] [--idis-gen <dir>] [--strict-stale]"
        );
        return ExitCode::SUCCESS;
    }
    let action = args[0].as_str();
    let mut schemas_dir = PathBuf::from("components/protocol/schemas");
    let mut repo_root = PathBuf::from(".");
    let mut object_gen: Option<PathBuf> = None;
    let mut idis_gen: Option<PathBuf> = None;
    let mut strict_stale = false;
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--schemas" => {
                if i + 1 >= args.len() {
                    ctx.log
                        .err("hx schema hfp-bundle: --schemas requires a path", true);
                    return ExitCode::from(2);
                }
                i += 1;
                schemas_dir = PathBuf::from(&args[i]);
            }
            s if s.starts_with("--schemas=") => {
                schemas_dir = PathBuf::from(&s["--schemas=".len()..]);
            }
            "--root" => {
                if i + 1 >= args.len() {
                    ctx.log
                        .err("hx schema hfp-bundle: --root requires a path", true);
                    return ExitCode::from(2);
                }
                i += 1;
                repo_root = PathBuf::from(&args[i]);
            }
            s if s.starts_with("--root=") => {
                repo_root = PathBuf::from(&s["--root=".len()..]);
            }
            "--object-gen" => {
                if i + 1 >= args.len() {
                    ctx.log
                        .err("hx schema hfp-bundle: --object-gen requires a path", true);
                    return ExitCode::from(2);
                }
                i += 1;
                object_gen = Some(PathBuf::from(&args[i]));
            }
            s if s.starts_with("--object-gen=") => {
                object_gen = Some(PathBuf::from(&s["--object-gen=".len()..]));
            }
            "--idis-gen" => {
                if i + 1 >= args.len() {
                    ctx.log
                        .err("hx schema hfp-bundle: --idis-gen requires a path", true);
                    return ExitCode::from(2);
                }
                i += 1;
                idis_gen = Some(PathBuf::from(&args[i]));
            }
            s if s.starts_with("--idis-gen=") => {
                idis_gen = Some(PathBuf::from(&s["--idis-gen=".len()..]));
            }
            "--strict-stale" => {
                strict_stale = true;
            }
            "-h" | "--help" => {
                println!(
                    "usage: hx schema hfp-bundle <validate|gen|verify> [--schemas <dir>] [--root <dir>] [--object-gen <dir>] [--idis-gen <dir>] [--strict-stale]"
                );
                return ExitCode::SUCCESS;
            }
            other => {
                ctx.log.err(
                    &format!("hx schema hfp-bundle: unknown argument \"{other}\""),
                    true,
                );
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    let schemas_path = if schemas_dir.is_absolute() {
        schemas_dir
    } else {
        repo_root.join(schemas_dir)
    };
    let paths = HfpBundlePaths::resolve(&repo_root, object_gen, idis_gen);

    match action {
        "validate" => match render_bundle_with_paths(&schemas_path, &paths) {
            Ok(b) => {
                println!(
                    "hfp-bundle validate ok ({} artifacts ready)",
                    b.artifacts.len()
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                ctx.log.err(&e.to_string(), true);
                ExitCode::from(1)
            }
        },
        "gen" | "write" => match write_bundle_with_paths(&schemas_path, &repo_root, &paths) {
            Ok(n) => {
                println!("schema generate ok ({n} files)");
                ExitCode::SUCCESS
            }
            Err(e) => {
                ctx.log.err(&e.to_string(), true);
                ExitCode::from(1)
            }
        },
        "verify" => {
            match verify_bundle_with_options(&schemas_path, &repo_root, &paths, strict_stale) {
                Ok(errors) if errors.is_empty() => {
                    println!("schema verify ok (7 generated files + 3 aux .inc tables)");
                    ExitCode::SUCCESS
                }
                Ok(errors) => {
                    for err in errors {
                        ctx.log.err(&format!("error: {err}"), true);
                    }
                    ExitCode::from(1)
                }
                Err(e) => {
                    ctx.log.err(&e.to_string(), true);
                    ExitCode::from(1)
                }
            }
        }
        other => {
            ctx.log.err(
                &format!(
                    "hx schema hfp-bundle: unknown action \"{other}\" (expected validate, gen, verify)"
                ),
                true,
            );
            ExitCode::from(2)
        }
    }
}
