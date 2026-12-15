#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use serde::Serialize;

use kith::config::{LoadedConfig, RuntimeKind};
use kith::doctor::{DoctorErrorReport, run_doctor};
use kith::env::KithEnv;
use kith::error::{CommandErrorDetail, CommandErrorReport, KithError};
use kith::fs_safe::with_writer_lock;
use kith::init::run_init;
use kith::install::{UninstallReport, apply_install, diff_install, plan_install, uninstall};
use kith::receipts::{BridgeLinkReceipt, ReceiptStore};
use kith::render::render_bundle;
use kith::t3::{BridgeAction, BridgeActionOutcome, link_antigravity_bridges};
use kith::targets::resolve_targets;
use kith::why::run_why;

#[derive(Debug, Parser)]
#[command(
    name = "kith",
    version,
    about = "Portable context compiler for T3 Code runtimes"
)]
struct Cli {
    /// Override home directory (defaults to $HOME / $KITH_HOME).
    #[arg(long, global = true)]
    home: Option<PathBuf>,

    /// Override kith config directory (defaults to ~/.config/kith).
    #[arg(long, global = true)]
    config_dir: Option<PathBuf>,

    /// Override kith data directory (defaults to ~/.local/share/kith).
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,

    /// Override T3 Code state directory (defaults to ~/.t3/userdata).
    #[arg(long, global = true)]
    t3_state_dir: Option<PathBuf>,

    /// Emit machine-readable JSON to stdout (including structured error envelopes).
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Initialize ~/.config/kith/ (neutral core.md + optional --examples taste modules) and scan existing runtime files.
    Init(InitArgs),

    /// Compile the managed block or inspect the per-runtime context budget breakdown (--explain).
    Render(RenderArgs),

    /// Inspect what an agent knows for a task, which modules trigger, and what is excluded or shadowed.
    Why(WhyArgs),

    /// Preview, diff, or apply compiled instruction blocks and on-demand modules across runtimes.
    Install(InstallArgs),

    /// Cleanly remove kith-managed blocks and owned module assets while preserving user content.
    Uninstall(UninstallArgs),

    /// Verify installed blocks, receipts, module/reference hashes, Antigravity caps, and T3 links.
    Doctor(DoctorArgs),

    /// T3 Code integration helpers.
    T3(T3Args),
}

impl Commands {
    fn command_name(&self) -> &'static str {
        match self {
            Commands::Init(_) => "init",
            Commands::Render(_) => "render",
            Commands::Why(_) => "why",
            Commands::Install(_) => "install",
            Commands::Uninstall(_) => "uninstall",
            Commands::Doctor(_) => "doctor",
            Commands::T3(t3) => match t3.command {
                T3Commands::LinkAntigravity { .. } => "t3.link-antigravity",
            },
        }
    }
}

#[derive(Debug, Args)]
struct InitArgs {
    /// Include editable taste & judgment example modules (engineering, writing, visual + references, kith operator guide).
    #[arg(long)]
    examples: bool,

    /// Import an existing runtime instruction file into ~/.config/kith/core.md (non-destructive).
    #[arg(long)]
    import: Option<RuntimeKind>,

    /// Opt in to linking T3 Antigravity provider homes during `kith install --apply`.
    #[arg(long)]
    link_antigravity: bool,

    /// Overwrite existing kith.toml, core.md (backed up first), and selected example files.
    #[arg(long)]
    force: bool,
}

#[derive(Debug, Args)]
struct RenderArgs {
    /// Additional content-only overlay directory (may be passed multiple times).
    #[arg(long = "overlay")]
    overlays: Vec<PathBuf>,

    /// Render the exact block scoped for a single runtime (e.g. codex, claude, antigravity).
    #[arg(long)]
    runtime: Option<RuntimeKind>,

    /// Show per-runtime context budget (core, index, unmanaged bytes, Antigravity 24 KB headroom) and layer provenance.
    #[arg(long)]
    explain: bool,
}

#[derive(Debug, Args)]
struct WhyArgs {
    /// Additional content-only overlay directory (may be passed multiple times).
    #[arg(long = "overlay")]
    overlays: Vec<PathBuf>,

    /// Inspect a single runtime instead of all enabled runtimes.
    #[arg(long)]
    runtime: Option<RuntimeKind>,

    /// Task description to evaluate against module `when:` triggers.
    task: String,
}

#[derive(Debug, Args)]
struct InstallArgs {
    /// Apply planned changes atomically (without --apply, runs a read-only preview).
    #[arg(long)]
    apply: bool,

    /// Show a read-only line diff between each on-disk managed block and the compiled block (including tampered blocks).
    #[arg(long)]
    diff: bool,

    /// Adopt an existing unmanaged or externally edited kith block.
    #[arg(long)]
    adopt: bool,

    /// Non-interactive automation mode (requires --apply; refuses --adopt and any target/asset retirements).
    #[arg(long)]
    unattended: bool,

    /// Additional content-only overlay directory (may be passed multiple times).
    #[arg(long = "overlay")]
    overlays: Vec<PathBuf>,
}

#[derive(Debug, Args)]
struct UninstallArgs {
    /// Execute removal (without --apply, runs a read-only preview).
    #[arg(long)]
    apply: bool,

    /// Remove managed blocks even if they were modified externally.
    #[arg(long)]
    force: bool,
}

#[derive(Debug, Args)]
struct DoctorArgs {
    /// Additional content-only overlay directory (may be passed multiple times).
    #[arg(long = "overlay")]
    overlays: Vec<PathBuf>,

    /// Probe runtime CLI binaries on PATH (without launching any model prompts).
    #[arg(long)]
    probe: bool,
}

#[derive(Debug, Args)]
struct T3Args {
    #[command(subcommand)]
    command: T3Commands,
}

#[derive(Debug, Subcommand)]
enum T3Commands {
    /// Bridge T3 Antigravity provider homes (`<instance>/config/AGENTS.md` -> `~/.gemini/config/AGENTS.md`).
    LinkAntigravity {
        /// Create missing symlinks (without --apply, runs a read-only preview).
        #[arg(long)]
        apply: bool,
    },
}

#[derive(Debug, Clone, Serialize)]
struct LinkAntigravityReport {
    report_schema: u32,
    command: String,
    kith_version: String,
    os: String,
    ok: bool,
    applied: bool,
    state_dir: PathBuf,
    actions: Vec<BridgeAction>,
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => {
            if matches!(
                err.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) {
                write_stdout(&err.to_string());
                return ExitCode::SUCCESS;
            }
            if raw_args_request_json() {
                let envelope = CommandErrorReport {
                    report_schema: 1,
                    command: "cli".to_string(),
                    kith_version: env!("CARGO_PKG_VERSION").to_string(),
                    os: std::env::consts::OS.to_string(),
                    ok: false,
                    error: CommandErrorDetail {
                        kind: "usage".to_string(),
                        message: err.to_string().trim().to_string(),
                        path: None,
                        hint: Some(
                            "Run `kith --help` to inspect valid flags and subcommands.".into(),
                        ),
                    },
                };
                write_json(&envelope);
            } else {
                write_stderr_line(err.to_string().trim_end());
            }
            return ExitCode::from(2);
        }
    };
    let json = cli.json;
    let command_name = cli.command.command_name();
    let is_doctor = matches!(cli.command, Commands::Doctor(_));

    match run(cli) {
        Ok(code) => code,
        Err(err) => {
            if json {
                if is_doctor {
                    let envelope = DoctorErrorReport::from_error(&err);
                    write_json(&envelope);
                } else {
                    let envelope = CommandErrorReport::from_error(command_name, &err);
                    write_json(&envelope);
                }
            } else {
                write_stderr_line(&format!("kith: {err}"));
                if let Some(hint) = err.hint() {
                    write_stderr_line(&format!("hint: {hint}"));
                }
            }
            if is_doctor {
                ExitCode::from(2)
            } else {
                ExitCode::from(1)
            }
        }
    }
}

fn run(cli: Cli) -> kith::error::Result<ExitCode> {
    let json = cli.json;
    let env = KithEnv::resolve(
        cli.home.as_deref(),
        cli.config_dir.as_deref(),
        cli.data_dir.as_deref(),
        cli.t3_state_dir.as_deref(),
    )?;

    match cli.command {
        Commands::Init(args) => {
            let report = run_init(
                &env,
                args.examples,
                args.import,
                args.link_antigravity,
                args.force,
            )?;
            if json {
                write_json(&report);
            } else {
                write_stdout(&report.format_summary());
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Render(args) => {
            let loaded = LoadedConfig::load(&env, &args.overlays)?;
            let bundle = render_bundle(&env, &loaded)?;
            let target_plan = resolve_targets(&env, &loaded);
            if let Some(rt) = args.runtime
                && !bundle.blocks_by_runtime.contains_key(&rt)
            {
                return Err(KithError::Config(format!(
                    "runtime '{rt}' is not enabled in {}",
                    loaded.manifest_path.display()
                )));
            }
            if args.explain {
                if json {
                    let report = bundle.explain_report(&env, &target_plan, args.runtime);
                    write_json(&report);
                } else {
                    write_stdout(&bundle.format_explain(&env, &target_plan, args.runtime));
                }
            } else if json {
                let report = bundle.block_report(&env, args.runtime);
                write_json(&report);
            } else if let Some(rt) = args.runtime {
                writeln_stdout(&bundle.block_for(rt).content);
            } else {
                writeln_stdout(&bundle.managed_block);
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Why(args) => {
            let loaded = LoadedConfig::load(&env, &args.overlays)?;
            let bundle = render_bundle(&env, &loaded)?;
            if let Some(rt) = args.runtime
                && !bundle.blocks_by_runtime.contains_key(&rt)
            {
                return Err(KithError::Config(format!(
                    "runtime '{rt}' is not enabled in {}",
                    loaded.manifest_path.display()
                )));
            }
            let target_plan = resolve_targets(&env, &loaded);
            let report = run_why(
                &env,
                &loaded,
                &bundle,
                &target_plan,
                args.runtime,
                &args.task,
            )?;
            if json {
                write_json(&report);
            } else {
                write_stdout(&report.format_human());
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Install(args) => {
            if args.diff && (args.apply || args.unattended) {
                return Err(KithError::Config(
                    "--diff is read-only and cannot be combined with --apply or --unattended"
                        .into(),
                ));
            }
            if args.unattended && !args.apply {
                return Err(KithError::Config("--unattended requires --apply".into()));
            }
            let loaded = LoadedConfig::load(&env, &args.overlays)?;
            let bundle = render_bundle(&env, &loaded)?;
            let target_plan = resolve_targets(&env, &loaded);

            if args.diff {
                let report = diff_install(&env, &loaded, &bundle, &target_plan)?;
                let has_conflicts = report.has_conflicts;
                if json {
                    write_json(&report);
                } else {
                    write_stdout(&report.format_human());
                }
                return Ok(if has_conflicts {
                    ExitCode::from(1)
                } else {
                    ExitCode::SUCCESS
                });
            }

            let plan = plan_install(
                &env,
                &loaded,
                &bundle,
                &target_plan,
                args.adopt,
                args.unattended,
            )?;
            if args.apply {
                let applied = apply_install(&env, &loaded, plan)?;
                if json {
                    write_json(&applied.to_report(true));
                } else {
                    write_stdout(&applied.format_preview(true));
                }
                if applied.has_bridge_failures() {
                    return Ok(ExitCode::from(1));
                }
            } else {
                if json {
                    write_json(&plan.to_report(false));
                } else {
                    write_stdout(&plan.format_preview(false));
                }
                if plan.has_bridge_failures() {
                    return Ok(ExitCode::from(1));
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Uninstall(args) => {
            let outcome = uninstall(&env, args.apply, args.force)?;
            if json {
                let report = UninstallReport {
                    report_schema: 1,
                    command: "uninstall".to_string(),
                    kith_version: env!("CARGO_PKG_VERSION").to_string(),
                    os: std::env::consts::OS.to_string(),
                    ok: true,
                    applied: args.apply,
                    has_changes: !outcome.items.is_empty(),
                    items: outcome.items,
                    override_backups: outcome.override_backups,
                };
                write_json(&report);
                return Ok(ExitCode::SUCCESS);
            }
            if outcome.items.is_empty() {
                writeln_stdout("kith uninstall: nothing to remove");
                return Ok(ExitCode::SUCCESS);
            }
            writeln_stdout(&format!(
                "kith uninstall ({})",
                if args.apply {
                    "applied"
                } else {
                    "preview — pass --apply to remove"
                }
            ));
            for item in &outcome.items {
                writeln_stdout(&format!(
                    "  - {}: {}",
                    item.path.display(),
                    item.description
                ));
            }
            if !outcome.override_backups.is_empty() {
                writeln_stdout("\n  override backups saved:");
                for b in &outcome.override_backups {
                    writeln_stdout(&format!(
                        "    - {} -> {}",
                        b.path.display(),
                        b.backup_path.display()
                    ));
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Doctor(args) => {
            let loaded = LoadedConfig::load(&env, &args.overlays)?;
            let bundle = render_bundle(&env, &loaded)?;
            let target_plan = resolve_targets(&env, &loaded);
            let report = run_doctor(&env, &loaded, &bundle, &target_plan, args.probe)?;
            if json {
                write_json(&report);
            } else {
                write_stdout(&report.format_human());
            }
            Ok(if report.ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        Commands::T3(args) => match args.command {
            T3Commands::LinkAntigravity { apply } => {
                let manifest_path = env.config_dir.join("kith.toml");
                let state_dir = if manifest_path.exists() {
                    LoadedConfig::load(&env, &[])?.effective_t3_state_dir
                } else {
                    env.t3_state_dir.clone()
                };
                let actions = if apply {
                    with_writer_lock(&env.lock_path(), &env.data_dir, || {
                        let actions = link_antigravity_bridges(&env, &state_dir, true, true)?;
                        let mut receipts = ReceiptStore::load(&env.receipts_path())?;
                        let mut recorded = false;
                        for a in &actions {
                            if a.outcome == BridgeActionOutcome::Linked {
                                receipts.bridge_links.insert(
                                    ReceiptStore::target_key(&a.link_path),
                                    BridgeLinkReceipt {
                                        target: a.target_path.clone(),
                                        state_dir: state_dir.clone(),
                                    },
                                );
                                recorded = true;
                            }
                        }
                        if recorded {
                            receipts.save(&env.receipts_path())?;
                        }
                        Ok(actions)
                    })?
                } else {
                    link_antigravity_bridges(&env, &state_dir, false, true)?
                };
                let had_problem = actions.iter().any(|a| {
                    matches!(
                        a.outcome,
                        BridgeActionOutcome::SkippedConflict(_)
                            | BridgeActionOutcome::FailedPrivilege(_)
                    )
                });
                if json {
                    let report = LinkAntigravityReport {
                        report_schema: 1,
                        command: "t3.link-antigravity".to_string(),
                        kith_version: env!("CARGO_PKG_VERSION").to_string(),
                        os: std::env::consts::OS.to_string(),
                        ok: !had_problem,
                        applied: apply,
                        state_dir,
                        actions,
                    };
                    write_json(&report);
                    return Ok(if had_problem {
                        ExitCode::from(1)
                    } else {
                        ExitCode::SUCCESS
                    });
                }
                if actions.is_empty() {
                    writeln_stdout(&format!(
                        "kith t3 link-antigravity: no T3 Antigravity provider homes found under {}",
                        state_dir.display()
                    ));
                    return Ok(ExitCode::SUCCESS);
                }
                writeln_stdout(&format!(
                    "kith t3 link-antigravity ({})",
                    if apply {
                        "applied"
                    } else {
                        "preview — pass --apply to create links"
                    }
                ));
                for a in &actions {
                    writeln_stdout(&format!(
                        "  - [{}] {} -> {}",
                        a.outcome.label(),
                        a.link_path.display(),
                        a.target_path.display()
                    ));
                }
                Ok(if had_problem {
                    ExitCode::from(1)
                } else {
                    ExitCode::SUCCESS
                })
            }
        },
    }
}

fn raw_args_request_json() -> bool {
    for arg in std::env::args_os().skip(1) {
        if arg == "--" {
            break;
        }
        if arg == "--json" {
            return true;
        }
    }
    false
}

fn write_json<T: Serialize>(value: &T) {
    match serde_json::to_string_pretty(value) {
        Ok(rendered) => writeln_stdout(&rendered),
        Err(err) => {
            write_stderr_line(&format!("kith: failed to serialize JSON output: {err}"));
        }
    }
}

/// Write to stdout while gracefully ignoring `BrokenPipe` (e.g. `kith ... | head`),
/// avoiding panics/aborts under `panic = "abort"` release builds.
fn write_stdout(text: &str) {
    let mut out = io::stdout().lock();
    if let Err(err) = out.write_all(text.as_bytes())
        && err.kind() != io::ErrorKind::BrokenPipe
    {
        write_stderr_line(&format!("kith: stdout write failed: {err}"));
    }
}

fn writeln_stdout(text: &str) {
    let mut out = io::stdout().lock();
    if let Err(err) = writeln!(out, "{text}")
        && err.kind() != io::ErrorKind::BrokenPipe
    {
        write_stderr_line(&format!("kith: stdout write failed: {err}"));
    }
}

fn write_stderr_line(text: &str) {
    let mut err_out = io::stderr().lock();
    let _ = writeln!(err_out, "{text}");
}
