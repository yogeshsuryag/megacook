//! megacook CLI & native desktop application entrypoint.

use clap::{Parser, Subcommand};
use megacook::adapters;
use megacook::analyzer::ai::{AiSuggestionEngine, detect_agent_clis};
use megacook::analyzer::{analyze_offline, apply_suggestion_in_place};
use megacook::context::ipc::{ControlCommand, send_control_command};
use megacook::doctor;
use megacook::context::{LiveContextStore, resolve_active_context};
use megacook::platform;
use megacook::pty_wrapper;
use megacook::ui;
use megacook::vocab::VocabStore;

#[derive(Parser)]
#[command(
    name = "megacook",
    version,
    about = "Native context-aware prompt precision assistant and floating overlay for coding agents."
)]
struct Cli {
    /// Pass-through for Rune headless tooling flags (--snap, --scene, --settle, --size, --scale, --tree).
    #[arg(long, hide = true)]
    snap: Option<String>,
    #[arg(long, hide = true)]
    scene: Option<String>,
    #[arg(long, hide = true)]
    settle: bool,
    #[arg(long, hide = true)]
    size: Option<String>,
    #[arg(long, hide = true)]
    scale: Option<String>,
    #[arg(long, hide = true)]
    tree: Option<String>,

    /// Start hidden in the background (for login autostart and tray mode).
    #[arg(long, short = 'b')]
    background: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Launch only the non-focus-stealing floating suggestion overlay.
    Overlay,
    /// Run a coding agent CLI inside a transparent PTY wrapper (live prompt reading + Tab accept).
    Run {
        /// Agent name or CLI binary (codex, cursor-agent, grok, agy, opencode).
        agent: String,
        /// Optional explicit executable path override.
        #[arg(long)]
        bin: Option<String>,
        /// Arguments forwarded transparently to the wrapped agent CLI.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Manage optional opt-in shell shims that wrap CLI coding agents via `megacook run`.
    Shim {
        #[command(subcommand)]
        action: ShimAction,
    },
    /// Open the native Settings window directly.
    Settings,
    /// Open the native Composer prefilled from clipboard (ideal for terminal CLIs).
    Composer,
    /// Toggle the floating action menu in the running megacook overlay (ideal for compositor keybinds).
    Actions,
    /// Accept the top suggestion in the running megacook overlay (ideal for Hyprland/Sway keybinds).
    Accept,
    /// Dismiss the top suggestion in the running megacook overlay.
    Dismiss,
    /// Add the top novel AI-suggested term in the running overlay to your vocabulary.
    AddTop,
    /// Toggle observation pause/resume on the running megacook overlay.
    TogglePause,
    /// Cleanly quit the running megacook background app.
    Quit,
    /// Analyze a prompt from the CLI (offline instant pass, plus --ai to use installed agent quota).
    Analyze {
        /// Prompt text to analyze.
        prompt: String,
        /// Also query an installed coding agent CLI using its existing quota.
        #[arg(long)]
        ai: bool,
        /// Optional agent hint for reading active chat context (codex, cursor, opencode, grok-build, antigravity, t3code).
        #[arg(long)]
        agent: Option<String>,
        /// Print machine-readable JSON output.
        #[arg(long)]
        json: bool,
        /// Apply the top suggestion and print the rewritten prompt.
        #[arg(long)]
        apply: bool,
    },
    /// Install fail-open hooks and the portable megacook SKILL.md for one or all coding agents.
    Install {
        /// Agent name (codex, cursor, grok-build, antigravity, opencode, t3code, or all).
        #[arg(long, default_value = "all")]
        agent: String,
        /// Install into the current project directory instead of user-level config.
        #[arg(long)]
        project: bool,
        /// Preview every file change without modifying disk.
        #[arg(long)]
        dry_run: bool,
    },
    /// Uninstall megacook hooks and SKILL.md cleanly while preserving other hooks.
    Uninstall {
        /// Agent name (codex, cursor, grok-build, antigravity, opencode, t3code, or all).
        #[arg(long, default_value = "all")]
        agent: String,
        /// Uninstall from the current project directory instead of user-level config.
        #[arg(long)]
        project: bool,
        /// Preview every file change without modifying disk.
        #[arg(long)]
        dry_run: bool,
    },
    /// Show auto-detected coding agents, CLI quotas, hook/skill status, and active chat context.
    Status {
        #[arg(long)]
        project: bool,
    },
    /// Check hooks, permissions, accessibility, display/overlay support, and AI provider availability.
    Doctor {
        #[arg(long)]
        project: bool,
        #[arg(long)]
        json: bool,
    },
    /// Manage your personal vocabulary (defaults to poteto's 43 words).
    Vocab {
        #[command(subcommand)]
        action: VocabAction,
    },
    /// Internal fail-open hook receiver invoked by coding agents (reads JSON from stdin).
    Hook {
        agent: String,
    },
}

#[derive(Subcommand)]
enum ShimAction {
    /// Install opt-in wrapper shims for codex, cursor-agent, grok, agy, and opencode.
    Install,
    /// Remove megacook wrapper shims cleanly.
    Uninstall,
    /// Show shim directory and currently installed shims.
    Status,
}

#[derive(Subcommand)]
enum VocabAction {
    /// List all terms in your vocabulary.
    List,
    /// Add a new term to your personal vocabulary.
    Add {
        term: String,
        meaning: String,
        #[arg(long)]
        replaces: Option<String>,
    },
    /// Remove a term by id or name.
    Remove {
        term: String,
    },
    /// Reset vocabulary back to Lauren Tan (@poteto)'s 43 default terms.
    Reset,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| {
        matches!(
            a.as_str(),
            "--snap" | "--tree" | "--trace" | "--list-scenes" | "--list-windows" | "--script"
        )
    }) {
        ui::launch_app(false, None);
        return;
    }

    let cli = Cli::parse();
    match cli.command {
        None => megacook::run_gui_entry(cli.background, false),
        Some(Commands::Overlay) => ui::run_app_with_options(ui::SurfaceMode::FloatingOverlay, None, false),
        Some(Commands::Run { agent, bin, args }) => {
            match pty_wrapper::run_wrapped_agent(&agent, bin.as_deref(), &args) {
                Ok(code) => std::process::exit(code),
                Err(e) => {
                    eprintln!("megacook run failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some(Commands::Shim { action }) => run_shim_action(action),
        Some(Commands::Settings) => megacook::run_gui_entry(false, true),
        Some(Commands::Actions) => run_control_cmd(ControlCommand::ToggleActionMenu),
        Some(Commands::Doctor { project, json }) => run_doctor(project, json),
        Some(Commands::Composer) => {
            let clip = platform::read_clipboard_text().unwrap_or_default();
            ui::launch_app(false, Some(clip));
        }
        Some(Commands::Accept) => run_control_cmd(ControlCommand::AcceptTop),
        Some(Commands::Dismiss) => run_control_cmd(ControlCommand::DismissTop),
        Some(Commands::AddTop) => run_control_cmd(ControlCommand::AddTopToVocab),
        Some(Commands::TogglePause) => run_control_cmd(ControlCommand::TogglePause),
        Some(Commands::Quit) => run_control_cmd(ControlCommand::Quit),
        Some(Commands::Hook { agent }) => adapters::hook::run_hook(&agent),
        Some(Commands::Analyze {
            prompt,
            ai,
            agent,
            json,
            apply,
        }) => {
            let vocab = VocabStore::load_default();
            let live = LiveContextStore::new();
            let ctx = resolve_active_context(agent.as_deref(), &live);
            let mut analysis = analyze_offline(&prompt, vocab.terms(), ctx.as_ref());

            if ai {
                let engine = AiSuggestionEngine::default();
                match engine.request_sync(&prompt, ctx.as_ref(), vocab.terms(), agent.as_deref()) {
                    Ok(ai_sugs) => {
                        for s in ai_sugs {
                            if !analysis
                                .suggestions
                                .iter()
                                .any(|m| m.suggested_term.eq_ignore_ascii_case(&s.suggested_term))
                            {
                                analysis.suggestions.push(s);
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("AI suggestion pass skipped: {e}");
                    }
                }
            }

            if apply {
                let mut current = prompt.clone();
                for s in &analysis.suggestions {
                    current = apply_suggestion_in_place(&current, s);
                }
                println!("{current}");
                return;
            }

            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&analysis).unwrap_or_else(|_| "{}".to_string())
                );
                return;
            }

            println!("Score: {}/100 ({})", analysis.score, analysis.grade);
            if let Some(ref c) = ctx
                && let Some(topic) = c.short_topic()
            {
                println!("Context [{}]: {topic}", c.agent);
            }
            if analysis.suggestions.is_empty() {
                println!("No vague phrases found — prompt looks sharp.");
            } else {
                for s in &analysis.suggestions {
                    let tag = if s.is_new_term { " [new term]" } else { "" };
                    println!(
                        "  {} -> {}{}  ({})",
                        s.vague_phrase, s.suggested_term, tag, s.reason
                    );
                }
            }
        }
        Some(Commands::Install {
            agent,
            project,
            dry_run,
        }) => {
            let targets: Vec<&str> = if agent.eq_ignore_ascii_case("all") {
                adapters::SUPPORTED_AGENTS.to_vec()
            } else {
                vec![agent.as_str()]
            };
            for target in targets {
                match adapters::install_agent(target, project, dry_run) {
                    Ok(actions) => {
                        for a in actions {
                            let prefix = if dry_run { "[dry-run] " } else { "" };
                            println!("{prefix}{} -> {} ({})", a.kind, a.path.display(), a.detail);
                        }
                    }
                    Err(e) => eprintln!("Error installing {target}: {e}"),
                }
            }
        }
        Some(Commands::Uninstall {
            agent,
            project,
            dry_run,
        }) => {
            let targets: Vec<&str> = if agent.eq_ignore_ascii_case("all") {
                adapters::SUPPORTED_AGENTS.to_vec()
            } else {
                vec![agent.as_str()]
            };
            for target in targets {
                match adapters::uninstall_agent(target, project, dry_run) {
                    Ok(actions) => {
                        for a in actions {
                            let prefix = if dry_run { "[dry-run] " } else { "" };
                            println!("{prefix}{} -> {} ({})", a.kind, a.path.display(), a.detail);
                        }
                    }
                    Err(e) => eprintln!("Error uninstalling {target}: {e}"),
                }
            }
        }
        Some(Commands::Status { project }) => {
            println!("=== Coding Agent Integrations ===");
            for st in adapters::detect_all_status(project) {
                println!(
                    "  {:20} installed={:<5} hook={:<5} skill={:<5}",
                    st.label, st.installed_on_system, st.hook_configured, st.skill_configured
                );
            }
            println!("\n=== Detected Agent CLIs (for AI quota) ===");
            let clis = detect_agent_clis();
            if clis.is_empty() {
                println!("  (none found on PATH — offline poteto-43 analyzer remains active)");
            } else {
                for c in clis {
                    println!("  {} ({})", c.label, c.binary_path.display());
                }
            }
            let live = LiveContextStore::new();
            if let Some(ctx) = resolve_active_context(None, &live) {
                println!(
                    "\n=== Active Chat Context ===\n  agent={} source={} turns={}",
                    ctx.agent,
                    ctx.source,
                    ctx.turns.len()
                );
                if let Some(topic) = ctx.short_topic() {
                    println!("  topic={topic}");
                }
            }
        }
        Some(Commands::Vocab { action }) => {
            let mut store = VocabStore::load_default();
            match action {
                VocabAction::List => {
                    for t in store.terms() {
                        println!("[{}] {} — {}", t.category.label(), t.term, t.meaning);
                    }
                }
                VocabAction::Add {
                    term,
                    meaning,
                    replaces,
                } => {
                    match store.add_from_ai(&term, &meaning, replaces.as_deref()) {
                        Ok(t) => println!("Added \"{}\" to {}", t.term, store.path().display()),
                        Err(e) => eprintln!("Failed to add term: {e}"),
                    }
                }
                VocabAction::Remove { term } => match store.remove(&term) {
                    Ok(true) => println!("Removed \"{term}\"."),
                    Ok(false) => println!("Term \"{term}\" not found."),
                    Err(e) => eprintln!("Failed to remove term: {e}"),
                },
                VocabAction::Reset => match store.reset_to_poteto_43() {
                    Ok(()) => println!("Reset vocabulary to poteto's 43 default terms."),
                    Err(e) => eprintln!("Failed to reset vocabulary: {e}"),
                },
            }
        }
    }
}

fn run_control_cmd(cmd: ControlCommand) {
    if let Err(e) = send_control_command(cmd) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run_doctor(project: bool, json: bool) {
    let report = doctor::run_doctor(project);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_string())
        );
    } else {
        print!("{}", report.format_human());
    }
    if report.has_failures() {
        std::process::exit(1);
    }
}

fn run_shim_action(action: ShimAction) {
    let dir = pty_wrapper::default_shims_dir();
    match action {
        ShimAction::Install => match pty_wrapper::install_shims(&dir) {
            Ok(written) => {
                println!(
                    "Installed {} CLI wrapper shims in {}:",
                    written.len(),
                    dir.display()
                );
                for p in &written {
                    println!("  {}", p.display());
                }
                #[cfg(windows)]
                println!("\nPrepend to PATH in PowerShell to enable:\n  $env:Path = \"{};$env:Path\"", dir.display());
                #[cfg(not(windows))]
                println!("\nPrepend to PATH in your shell rc to enable:\n  export PATH=\"{}:$PATH\"", dir.display());
            }
            Err(e) => {
                eprintln!("Failed to install shims: {e}");
                std::process::exit(1);
            }
        },
        ShimAction::Uninstall => match pty_wrapper::uninstall_shims(&dir) {
            Ok(removed) => {
                println!("Removed {} shims from {}.", removed.len(), dir.display());
            }
            Err(e) => {
                eprintln!("Failed to uninstall shims: {e}");
                std::process::exit(1);
            }
        },
        ShimAction::Status => {
            let installed = pty_wrapper::installed_shims(&dir);
            println!("Shims directory: {}", dir.display());
            if installed.is_empty() {
                println!("No shims installed (run `megacook shim install` to opt in).");
            } else {
                println!("Installed shims: {}", installed.join(", "));
            }
        }
    }
}
