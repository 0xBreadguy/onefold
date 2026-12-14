#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};

use kith::config::{LoadedConfig, RuntimeKind};
use kith::doctor::{DoctorErrorReport, run_doctor};
use kith::env::KithEnv;
use kith::init::run_init;
use kith::install::{apply_install, plan_install, uninstall};
use kith::render::render_bundle;
use kith::t3::link_antigravity_bridges;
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

    /// Preview or apply compiled instruction blocks and on-demand modules across runtimes.
    Install(InstallArgs),

    /// Cleanly remove kith-managed blocks and owned module assets while preserving user content.
    Uninstall(UninstallArgs),

    /// Verify installed blocks, receipts, module/reference hashes, Antigravity caps, and T3 links.
    Doctor(DoctorArgs),

    /// T3 Code integration helpers.
    T3(T3Args),
}

#[derive(Debug, Args)]
struct InitArgs {
    /// Include editable taste & judgment example modules (engineering, writing, visual + references).
    #[arg(long)]
    examples: bool,

    /// Import an existing runtime instruction file into ~/.config/kith/core.md (non-destructive).
    #[arg(long)]
    import: Option<RuntimeKind>,

    /// Opt in to linking T3 Antigravity provider homes during `kith install --apply`.
    #[arg(long)]
    link_antigravity: bool,

    /// Overwrite an existing ~/.config/kith/kith.toml.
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

    /// Emit machine-readable JSON.
    #[arg(long)]
    json: bool,

    /// Task description to evaluate against module `when:` triggers.
    task: String,
}

#[derive(Debug, Args)]
struct InstallArgs {
    /// Apply planned changes atomically (without --apply, runs a read-only preview).
    #[arg(long)]
    apply: bool,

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

    /// Emit machine-readable JSON.
    #[arg(long)]
    json: bool,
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

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("kith: {err}");
            ExitCode::from(1)
        }
    }
}

fn run(cli: Cli) -> kith::error::Result<ExitCode> {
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
            print!("{}", report.format_summary());
            Ok(ExitCode::SUCCESS)
        }
        Commands::Render(args) => {
            let loaded = LoadedConfig::load(&env, &args.overlays)?;
            let bundle = render_bundle(&env, &loaded)?;
            let target_plan = resolve_targets(&env, &loaded);
            if let Some(rt) = args.runtime
                && !bundle.blocks_by_runtime.contains_key(&rt)
            {
                return Err(kith::error::KithError::Config(format!(
                    "runtime '{rt}' is not enabled in {}",
                    loaded.manifest_path.display()
                )));
            }
            if args.explain {
                print!(
                    "{}",
                    bundle.format_explain(&env, &target_plan, args.runtime)
                );
            } else if let Some(rt) = args.runtime {
                println!("{}", bundle.block_for(rt).content);
            } else {
                println!("{}", bundle.managed_block);
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Why(args) => {
            let loaded = LoadedConfig::load(&env, &args.overlays)?;
            let bundle = render_bundle(&env, &loaded)?;
            if let Some(rt) = args.runtime
                && !bundle.blocks_by_runtime.contains_key(&rt)
            {
                return Err(kith::error::KithError::Config(format!(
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
            if args.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).expect("why report serializes")
                );
            } else {
                print!("{}", report.format_human());
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Install(args) => {
            if args.unattended && !args.apply {
                return Err(kith::error::KithError::Config(
                    "--unattended requires --apply".into(),
                ));
            }
            let loaded = LoadedConfig::load(&env, &args.overlays)?;
            let bundle = render_bundle(&env, &loaded)?;
            let target_plan = resolve_targets(&env, &loaded);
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
                print!("{}", applied.format_preview(true));
                if applied.has_bridge_failures() {
                    return Ok(ExitCode::from(1));
                }
            } else {
                print!("{}", plan.format_preview(false));
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Uninstall(args) => {
            let items = uninstall(&env, args.apply, args.force)?;
            if items.is_empty() {
                println!("kith uninstall: nothing to remove");
                return Ok(ExitCode::SUCCESS);
            }
            println!(
                "kith uninstall ({})",
                if args.apply {
                    "applied"
                } else {
                    "preview — pass --apply to remove"
                }
            );
            for item in &items {
                println!("  - {}: {}", item.path.display(), item.description);
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Doctor(args) => {
            let eval = (|| -> kith::error::Result<kith::doctor::DoctorReport> {
                let loaded = LoadedConfig::load(&env, &args.overlays)?;
                let bundle = render_bundle(&env, &loaded)?;
                let target_plan = resolve_targets(&env, &loaded);
                run_doctor(&env, &loaded, &bundle, &target_plan, args.probe)
            })();

            match eval {
                Ok(report) => {
                    if args.json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&report)
                                .expect("doctor report serializes")
                        );
                    } else {
                        print!("{}", report.format_human());
                    }
                    Ok(if report.ok {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::from(1)
                    })
                }
                Err(err) => {
                    if args.json {
                        let envelope = DoctorErrorReport::from_error(&err);
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&envelope)
                                .expect("doctor error envelope serializes")
                        );
                    } else {
                        eprintln!("kith: {err}");
                    }
                    Ok(ExitCode::from(2))
                }
            }
        }
        Commands::T3(args) => match args.command {
            T3Commands::LinkAntigravity { apply } => {
                let state_dir = LoadedConfig::load(&env, &[])
                    .map(|c| c.effective_t3_state_dir)
                    .unwrap_or_else(|_| env.t3_state_dir.clone());
                let actions = link_antigravity_bridges(&env, &state_dir, apply)?;
                if actions.is_empty() {
                    println!(
                        "kith t3 link-antigravity: no T3 Antigravity provider homes found under {}",
                        state_dir.display()
                    );
                    return Ok(ExitCode::SUCCESS);
                }
                println!(
                    "kith t3 link-antigravity ({})",
                    if apply {
                        "applied"
                    } else {
                        "preview — pass --apply to create links"
                    }
                );
                let mut had_problem = false;
                for a in &actions {
                    println!(
                        "  - [{:?}] {} -> {}",
                        a.outcome,
                        a.link_path.display(),
                        a.target_path.display()
                    );
                    if matches!(
                        a.outcome,
                        kith::t3::BridgeActionOutcome::SkippedConflict(_)
                            | kith::t3::BridgeActionOutcome::FailedPrivilege(_)
                    ) {
                        had_problem = true;
                    }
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
