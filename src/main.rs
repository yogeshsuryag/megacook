//! megacook CLI & native desktop application entrypoint.

use clap::{Parser, Subcommand};
use megacook::adapters;
use megacook::analyzer::ai::{AiSuggestionEngine, detect_agent_clis};
use megacook::analyzer::{analyze_offline, apply_suggestion_in_place};
use megacook::context::{LiveContextStore, resolve_active_context};
use megacook::platform;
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

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Launch only the non-focus-stealing floating suggestion overlay.
    Overlay,
    /// Open the native Composer prefilled from clipboard (ideal for terminal CLIs).
    Composer,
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
        #[arg(long, default_value = "all")]
        agent: String,
        #[arg(long)]
        project: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Show auto-detected coding agents, CLI quotas, hook/skill status, and active chat context.
    Status {
        #[arg(long)]
        project: bool,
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
        None => ui::launch_app(false, None),
        Some(Commands::Overlay) => ui::launch_app(true, None),
        Some(Commands::Composer) => {
            let prefill = platform::read_clipboard_text();
            ui::launch_app(false, prefill);
        }
        Some(Commands::Hook { agent }) => {
            adapters::hook::run_hook(&agent);
        }
        Some(Commands::Status { project }) => {
            let statuses = adapters::detect_all_status(project);
            println!("megacook status ({} scope):", if project { "project" } else { "user" });
            for st in statuses {
                println!(
                    "  {:18} detected={:<5} hook={:<5} skill={:<5}",
                    st.label, st.installed_on_system, st.hook_configured, st.skill_configured
                );
            }
            let clis = detect_agent_clis();
            println!("\nAvailable AI quota CLIs: {}", if clis.is_empty() { "none detected on PATH".to_string() } else { clis.iter().map(|c| c.label.clone()).collect::<Vec<_>>().join(", ") });
            let vocab = VocabStore::load_default();
            println!("Vocabulary: {} terms ({})", vocab.terms().len(), vocab.path().display());
        }
        Some(Commands::Install {
            agent,
            project,
            dry_run,
        }) => {
            let targets: Vec<String> = if agent.eq_ignore_ascii_case("all") {
                adapters::SUPPORTED_AGENTS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect()
            } else {
                vec![agent]
            };
            for target in targets {
                match adapters::install_agent(&target, project, dry_run) {
                    Ok(actions) => {
                        for act in actions {
                            println!(
                                "{} [{}] {} -> {}",
                                if dry_run { "[dry-run]" } else { "[ok]" },
                                act.kind,
                                act.detail,
                                act.path.display()
                            );
                        }
                    }
                    Err(e) => eprintln!("[error] {target}: {e}"),
                }
            }
        }
        Some(Commands::Uninstall {
            agent,
            project,
            dry_run,
        }) => {
            let targets: Vec<String> = if agent.eq_ignore_ascii_case("all") {
                adapters::SUPPORTED_AGENTS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect()
            } else {
                vec![agent]
            };
            for target in targets {
                match adapters::uninstall_agent(&target, project, dry_run) {
                    Ok(actions) => {
                        for act in actions {
                            println!(
                                "{} [{}] {} -> {}",
                                if dry_run { "[dry-run]" } else { "[ok]" },
                                act.kind,
                                act.detail,
                                act.path.display()
                            );
                        }
                    }
                    Err(e) => eprintln!("[error] {target}: {e}"),
                }
            }
        }
        Some(Commands::Vocab { action }) => {
            let mut store = VocabStore::load_default();
            match action {
                VocabAction::List => {
                    for (i, t) in store.terms().iter().enumerate() {
                        println!("{:2}. {} [{}] — {}", i + 1, t.term, t.category.label(), t.meaning);
                    }
                }
                VocabAction::Add {
                    term,
                    meaning,
                    replaces,
                } => match store.add_from_ai(&term, &meaning, replaces.as_deref()) {
                    Ok(t) => println!("Added '{}' ({}) to {}", t.term, t.id, store.path().display()),
                    Err(e) => eprintln!("Failed to save vocab: {e}"),
                },
                VocabAction::Remove { term } => match store.remove(&term) {
                    Ok(true) => println!("Removed '{term}'."),
                    Ok(false) => println!("Term '{term}' not found."),
                    Err(e) => eprintln!("Failed to save vocab: {e}"),
                },
                VocabAction::Reset => match store.reset_to_poteto_43() {
                    Ok(()) => println!("Reset vocabulary to poteto's 43 default terms."),
                    Err(e) => eprintln!("Failed to reset vocab: {e}"),
                },
            }
        }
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
                    Ok(ai_sugs) => analysis.suggestions.extend(ai_sugs),
                    Err(e) => eprintln!("[ai fallback] {e}"),
                }
            }

            if apply {
                let mut rewritten = prompt.clone();
                for s in &analysis.suggestions {
                    rewritten = apply_suggestion_in_place(&rewritten, s);
                }
                println!("{rewritten}");
                return;
            }

            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&analysis).unwrap_or_else(|_| "{}".to_string())
                );
                return;
            }

            println!("Score: {} ({})", analysis.score, analysis.grade);
            if analysis.suggestions.is_empty() {
                println!("No vague phrases found.");
            } else {
                for s in &analysis.suggestions {
                    let tag = if s.is_new_term { " [NEW AI TERM]" } else { "" };
                    println!("  \"{}\" -> \"{}\"{}\n    {}", s.vague_phrase, s.suggested_term, tag, s.reason);
                }
            }
        }
    }
}
