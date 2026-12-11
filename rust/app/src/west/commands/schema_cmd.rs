use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

use protocol_schema::adapters::loader::{FsArtifactStore, FsSchemaReader};
use protocol_schema::application::codegen::generate_all_grouped;
use protocol_schema::application::hfp_bundle::{
    HfpBundlePaths, render_bundle_with_modules, render_bundle_with_paths,
    verify_bundle_with_modules, verify_bundle_with_options, write_bundle_with_modules,
    write_bundle_with_paths,
};
use protocol_schema::application::inspect::{format_inspection_text, inspect_schemas};
use protocol_schema::application::multi_root::{
    ModuleRoot, load as load_modules, parse_module_roots,
};
use protocol_schema::application::schema_lock::{build_lock, verify_lock, write_lock};
use protocol_schema::application::self_check::run_self_check;
use protocol_schema::application::verify::{VerifyIssueKind, verify_artifacts};
use protocol_schema::ports::{ArtifactStore, LoadedSchema, SchemaReader};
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
    let io = match parse_io_args(args) {
        Ok(v) => v,
        Err(msg) => {
            ctx.log.err(&format!("hx schema validate: {msg}"), true);
            return ExitCode::from(2);
        }
    };
    if io.inputs.is_empty() && io.modules.is_empty() {
        ctx.log.err(
            "hx schema validate: specify at least one schema file/directory or --module <name>=<path>",
            true,
        );
        return ExitCode::from(2);
    }
    let schemas = match load_schemas(&io) {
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
    if let Err(e) = generate_all_grouped(&schemas) {
        ctx.log.err(&e.to_string(), true);
        return ExitCode::from(1);
    }
    println!(
        "schema validate ok ({} schema file(s) validated, 0 errors)",
        schemas.len()
    );
    ExitCode::SUCCESS
}

fn run_gen_cmd(ctx: &WestContext, args: &[String]) -> ExitCode {
    let io = match parse_io_args(args) {
        Ok(v) => v,
        Err(msg) => {
            ctx.log.err(&format!("hx schema gen: {msg}"), true);
            return ExitCode::from(2);
        }
    };
    let Some(out_dir) = io.out_dir.clone() else {
        ctx.log
            .err("hx schema gen: missing required `-o/--out <dir>`", true);
        return ExitCode::from(2);
    };
    if io.inputs.is_empty() && io.modules.is_empty() {
        ctx.log.err(
            "hx schema gen: specify at least one schema file/directory or --module <name>=<path>",
            true,
        );
        return ExitCode::from(2);
    }

    let schemas = match load_schemas(&io) {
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

    let groups = match generate_all_grouped(&schemas) {
        Ok(a) => a,
        Err(e) => {
            ctx.log.err(&e.to_string(), true);
            return ExitCode::from(1);
        }
    };

    let store = FsArtifactStore::new(out_dir);
    let mut artifact_count = 0usize;
    for group in &groups {
        for art in &group.artifacts {
            if let Err(e) = store.write_artifact(art) {
                ctx.log.err(&e.to_string(), true);
                return ExitCode::from(1);
            }
            artifact_count += 1;
        }
    }

    if io.write_lock {
        let roots = module_roots(&io);
        for group in &groups {
            let Some(module) = group.module.as_deref() else {
                ctx.log.err(
                    "hx schema gen: --write-lock requires --module <name>=<path>",
                    true,
                );
                return ExitCode::from(2);
            };
            let Some(root) = roots.get(module) else {
                ctx.log.err(
                    &format!("hx schema gen: no root registered for module `{module}`"),
                    true,
                );
                return ExitCode::from(1);
            };
            let lock = match build_lock(module, root, &group.artifacts) {
                Ok(l) => l,
                Err(e) => {
                    ctx.log.err(&e.to_string(), true);
                    return ExitCode::from(1);
                }
            };
            if let Err(e) = write_lock(root, &lock) {
                ctx.log.err(&e.to_string(), true);
                return ExitCode::from(1);
            }
        }
    }

    println!(
        "schema gen ok ({} schema(s) -> {} artifact(s) written to {})",
        schemas.len(),
        artifact_count,
        io.out_dir
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    );
    ExitCode::SUCCESS
}

fn run_verify_cmd(ctx: &WestContext, args: &[String]) -> ExitCode {
    let io = match parse_io_args(args) {
        Ok(v) => v,
        Err(msg) => {
            ctx.log.err(&format!("hx schema verify: {msg}"), true);
            return ExitCode::from(2);
        }
    };
    let Some(out_dir) = io.out_dir.clone() else {
        ctx.log
            .err("hx schema verify: missing required `-o/--out <dir>`", true);
        return ExitCode::from(2);
    };
    if io.inputs.is_empty() && io.modules.is_empty() {
        ctx.log.err(
            "hx schema verify: specify at least one schema file/directory or --module <name>=<path>",
            true,
        );
        return ExitCode::from(2);
    }

    let schemas = match load_schemas(&io) {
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

    let groups = match generate_all_grouped(&schemas) {
        Ok(a) => a,
        Err(e) => {
            ctx.log.err(&e.to_string(), true);
            return ExitCode::from(1);
        }
    };
    let artifacts: Vec<_> = groups
        .iter()
        .flat_map(|group| group.artifacts.iter().cloned())
        .collect();

    let store = FsArtifactStore::new(out_dir.clone());
    let report = match verify_artifacts(&artifacts, &store, io.strict_stale) {
        Ok(r) => r,
        Err(e) => {
            ctx.log.err(&e.to_string(), true);
            return ExitCode::from(1);
        }
    };

    let mut lock_issues: Vec<String> = Vec::new();
    if io.strict_stale && !io.modules.is_empty() {
        let roots = module_roots(&io);
        for group in &groups {
            let Some(module) = group.module.as_deref() else {
                continue;
            };
            let Some(root) = roots.get(module) else {
                continue;
            };
            match verify_lock(module, root, &group.artifacts, &out_dir) {
                Ok(mut issues) => lock_issues.append(&mut issues),
                Err(e) => {
                    ctx.log.err(&e.to_string(), true);
                    return ExitCode::from(1);
                }
            }
        }
    }

    if report.is_clean() && lock_issues.is_empty() {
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
        for issue in &lock_issues {
            ctx.log.err(&format!("schema verify [LOCK]: {issue}"), true);
        }
        ExitCode::from(1)
    }
}

fn run_inspect_cmd(ctx: &WestContext, args: &[String]) -> ExitCode {
    let mut json_mode = false;
    let mut io = IoArgs::default();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_mode = true,
            "-h" | "--help" => {
                if let Some(h) = help::builtin_command_help("schema") {
                    print!("{h}");
                }
                return ExitCode::SUCCESS;
            }
            "--module" => {
                if i + 1 >= args.len() {
                    ctx.log.err(
                        "hx schema inspect: --module requires <module-name>=<schema-root-dir>",
                        true,
                    );
                    return ExitCode::from(2);
                }
                i += 1;
                match ModuleRoot::parse(&args[i]) {
                    Ok(root) => io.modules.push(root),
                    Err(e) => {
                        ctx.log.err(&e.to_string(), true);
                        return ExitCode::from(2);
                    }
                }
            }
            s if s.starts_with("--module=") => match ModuleRoot::parse(&s["--module=".len()..]) {
                Ok(root) => io.modules.push(root),
                Err(e) => {
                    ctx.log.err(&e.to_string(), true);
                    return ExitCode::from(2);
                }
            },
            other if other.starts_with('-') => {
                ctx.log.err(
                    &format!("hx schema inspect: unknown option `{other}`"),
                    true,
                );
                return ExitCode::from(2);
            }
            other => io.inputs.push(PathBuf::from(other)),
        }
        i += 1;
    }
    if io.inputs.is_empty() && io.modules.is_empty() {
        ctx.log.err(
            "hx schema inspect: specify at least one schema file/directory or --module <name>=<path>",
            true,
        );
        return ExitCode::from(2);
    }
    if !io.inputs.is_empty() && !io.modules.is_empty() {
        ctx.log.err(
            "hx schema inspect: cannot combine positional schema paths with --module",
            true,
        );
        return ExitCode::from(2);
    }

    let schemas = match load_schemas(&io) {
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
    if let Err(e) = generate_all_grouped(&schemas) {
        ctx.log.err(&e.to_string(), true);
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

#[derive(Debug, Default)]
struct IoArgs {
    inputs: Vec<PathBuf>,
    modules: Vec<ModuleRoot>,
    out_dir: Option<PathBuf>,
    strict_stale: bool,
    write_lock: bool,
}

fn parse_io_args(args: &[String]) -> Result<IoArgs, String> {
    let mut io = IoArgs::default();
    let mut module_specs: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "-o" || arg == "--out" {
            if i + 1 >= args.len() {
                return Err("`-o/--out` requires a directory path".to_string());
            }
            i += 1;
            io.out_dir = Some(PathBuf::from(&args[i]));
        } else if let Some(value) = arg.strip_prefix("--out=") {
            io.out_dir = Some(PathBuf::from(value));
        } else if arg == "--module" {
            if i + 1 >= args.len() {
                return Err("`--module` requires <module-name>=<schema-root-dir>".to_string());
            }
            i += 1;
            module_specs.push(args[i].clone());
        } else if let Some(value) = arg.strip_prefix("--module=") {
            module_specs.push(value.to_string());
        } else if arg == "--strict-stale" {
            io.strict_stale = true;
        } else if arg == "--write-lock" {
            io.write_lock = true;
        } else if arg.starts_with('-') {
            return Err(format!("unknown option `{arg}`"));
        } else {
            io.inputs.push(PathBuf::from(arg));
        }
        i += 1;
    }

    io.modules = parse_module_roots(&module_specs).map_err(|e| e.to_string())?;
    if !io.inputs.is_empty() && !io.modules.is_empty() {
        return Err("cannot combine positional schema paths with --module".to_string());
    }
    if io.write_lock && io.modules.is_empty() {
        return Err("`--write-lock` requires at least one `--module <name>=<path>`".to_string());
    }
    Ok(io)
}

fn load_schemas(
    io: &IoArgs,
) -> Result<Vec<LoadedSchema>, protocol_schema::domain::error::SchemaError> {
    if io.modules.is_empty() {
        FsSchemaReader::new(io.inputs.clone()).load_schemas()
    } else {
        load_modules(&io.modules)
    }
}

fn module_roots(io: &IoArgs) -> BTreeMap<String, PathBuf> {
    io.modules
        .iter()
        .map(|root| (root.name.clone(), root.path.clone()))
        .collect()
}

fn run_hfp_bundle_cmd(ctx: &WestContext, args: &[String]) -> ExitCode {
    const USAGE: &str = "usage: hx schema hfp-bundle <validate|gen|verify> [--schemas <dir> | --module <name>=<dir> ...] [--root <dir>] [--object-gen <dir>] [--idis-gen <dir>] [--strict-stale] [--write-lock]";
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let action = args[0].as_str();
    let mut schemas_dir = PathBuf::from("components/protocol/schemas");
    let mut schemas_explicit = false;
    let mut module_specs: Vec<String> = Vec::new();
    let mut repo_root = PathBuf::from(".");
    let mut object_gen: Option<PathBuf> = None;
    let mut idis_gen: Option<PathBuf> = None;
    let mut strict_stale = false;
    let mut write_locks = false;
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
                schemas_explicit = true;
            }
            s if s.starts_with("--schemas=") => {
                schemas_dir = PathBuf::from(&s["--schemas=".len()..]);
                schemas_explicit = true;
            }
            "--module" => {
                if i + 1 >= args.len() {
                    ctx.log.err(
                        "hx schema hfp-bundle: --module requires <module-name>=<schema-root-dir>",
                        true,
                    );
                    return ExitCode::from(2);
                }
                i += 1;
                module_specs.push(args[i].clone());
            }
            s if s.starts_with("--module=") => {
                module_specs.push(s["--module=".len()..].to_string());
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
            "--write-lock" => {
                write_locks = true;
            }
            "-h" | "--help" => {
                println!("{USAGE}");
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

    let modules = match parse_module_roots(&module_specs) {
        Ok(m) => m,
        Err(e) => {
            ctx.log.err(&e.to_string(), true);
            return ExitCode::from(2);
        }
    };
    if !modules.is_empty() && schemas_explicit {
        ctx.log.err(
            "hx schema hfp-bundle: cannot combine --schemas with --module",
            true,
        );
        return ExitCode::from(2);
    }
    let module_pairs: Vec<(String, PathBuf)> = modules
        .iter()
        .map(|root| (root.name.clone(), root.path.clone()))
        .collect();

    let schemas_path = if schemas_dir.is_absolute() {
        schemas_dir
    } else {
        repo_root.join(schemas_dir)
    };
    let paths = HfpBundlePaths::resolve(&repo_root, object_gen, idis_gen);

    match action {
        "validate" => match if modules.is_empty() {
            render_bundle_with_paths(&schemas_path, &paths)
        } else {
            render_bundle_with_modules(&module_pairs, &paths)
        } {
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
        "gen" | "write" => match if modules.is_empty() {
            write_bundle_with_paths(&schemas_path, &repo_root, &paths)
        } else {
            write_bundle_with_modules(&module_pairs, &repo_root, &paths)
        } {
            Ok(n) => {
                if write_locks && !module_pairs.is_empty() {
                    for (module, root) in &module_pairs {
                        let lock = match build_lock(module, root, &[]) {
                            Ok(lock) => lock,
                            Err(e) => {
                                ctx.log.err(&e.to_string(), true);
                                return ExitCode::from(1);
                            }
                        };
                        if let Err(e) = write_lock(root, &lock) {
                            ctx.log.err(&e.to_string(), true);
                            return ExitCode::from(1);
                        }
                    }
                }
                println!("schema generate ok ({n} files)");
                ExitCode::SUCCESS
            }
            Err(e) => {
                ctx.log.err(&e.to_string(), true);
                ExitCode::from(1)
            }
        },
        "verify" => {
            let result = if modules.is_empty() {
                verify_bundle_with_options(&schemas_path, &repo_root, &paths, strict_stale)
            } else {
                verify_bundle_with_modules(&module_pairs, &repo_root, &paths, strict_stale)
            };
            match result {
                Ok(errors) if errors.is_empty() => {
                    if strict_stale && !module_pairs.is_empty() {
                        let mut lock_issues: Vec<String> = Vec::new();
                        for (module, root) in &module_pairs {
                            match verify_lock(module, root, &[], &repo_root) {
                                Ok(mut issues) => lock_issues.append(&mut issues),
                                Err(e) => {
                                    ctx.log.err(&e.to_string(), true);
                                    return ExitCode::from(1);
                                }
                            }
                        }
                        if !lock_issues.is_empty() {
                            for issue in lock_issues {
                                ctx.log.err(&format!("schema verify [LOCK]: {issue}"), true);
                            }
                            return ExitCode::from(1);
                        }
                    }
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
