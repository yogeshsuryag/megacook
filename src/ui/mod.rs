//! Rune native desktop UI host for megacook:
//! - Main Vocab & Settings window
//! - Non-focus-stealing floating Overlay window (`WindowOptions::launcher_panel()` / overlay)
//! - Headless `--snap` scenes (`overlay`, `vocab`, `composer`) for automated PNG verification.

pub mod overlay;
pub mod theme;
pub mod vocab_window;

use crate::adapters::{AgentStatus, detect_all_status};
use crate::analyzer::{Analysis, Suggestion, SuggestionSource, analyze_offline, apply_suggestion_in_place};
use crate::context::{ChatContext, ChatTurn, LiveContextStore, ipc, resolve_active_context};
use crate::platform::{self, PrivacyPolicy};
use crate::vocab::VocabStore;
use rune::{AppSpec, Cx, El, Tx, WindowOptions, WindowSpec};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveTab {
    Vocabulary,
    Agents,
    Composer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VocabFilter {
    All,
    Engineering,
    GameDesign,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceMode {
    MainWindow,
    FloatingOverlay,
}

pub struct AppState {
    pub mode: SurfaceMode,
    pub active_tab: ActiveTab,
    pub vocab_filter: VocabFilter,
    pub search_query: String,
    pub vocab: VocabStore,
    pub privacy: PrivacyPolicy,
    pub active_agent: Option<String>,
    pub active_context: Option<ChatContext>,
    pub draft: String,
    pub analysis: Analysis,
    pub ai_suggestions: Vec<Suggestion>,
    pub dismissed_ids: HashSet<String>,
    pub selected_suggestion: usize,
    pub agent_statuses: Vec<AgentStatus>,
    pub status_toast: Option<String>,
    pub live_ipc: LiveContextStore,
    pub shared_draft: Arc<Mutex<Option<(String, String)>>>,
}

impl AppState {
    pub fn new(mode: SurfaceMode) -> Self {
        let vocab = VocabStore::load_default();
        let agent_statuses = detect_all_status(false);
        let live_ipc = LiveContextStore::new();
        let mut s = Self {
            mode,
            active_tab: ActiveTab::Vocabulary,
            vocab_filter: VocabFilter::All,
            search_query: String::new(),
            vocab,
            privacy: PrivacyPolicy::default(),
            active_agent: None,
            active_context: None,
            draft: String::new(),
            analysis: Analysis::default(),
            ai_suggestions: Vec::new(),
            dismissed_ids: HashSet::new(),
            selected_suggestion: 0,
            agent_statuses,
            status_toast: None,
            live_ipc,
            shared_draft: Arc::new(Mutex::new(None)),
        };
        s.reanalyze();
        s
    }

    pub fn load_demo_overlay_scene(&mut self) {
        self.mode = SurfaceMode::FloatingOverlay;
        self.active_agent = Some("Cursor".to_string());
        self.active_context = Some(ChatContext {
            agent: "cursor".to_string(),
            session_id: Some("ses_demo".to_string()),
            project_cwd: Some("~/Projects/hacx".to_string()),
            source: "hook-ipc".to_string(),
            turns: vec![ChatTurn {
                role: "user".to_string(),
                text: "Refactoring checkout loading flags and shader lighting in the preview".to_string(),
            }],
        });
        self.draft = "Don't guess why the frame drops, clean up these confusing flags, and add realistic bounced lighting.".to_string();
        self.reanalyze();
        self.ai_suggestions = vec![Suggestion {
            id: "ai:0:global-illumination".to_string(),
            vague_phrase: "realistic bounced lighting".to_string(),
            suggested_term: "global illumination".to_string(),
            reason: "Matches the preview shader lighting discussion in this chat.".to_string(),
            meaning: "Indirect light bouncing between surfaces for realistic scene lighting.".to_string(),
            start: 68,
            end: 94,
            is_new_term: true,
            source: SuggestionSource::Ai,
        }];
    }

    pub fn load_demo_vocab_scene(&mut self) {
        self.mode = SurfaceMode::MainWindow;
        self.active_tab = ActiveTab::Vocabulary;
        self.vocab_filter = VocabFilter::All;
        self.active_agent = Some("OpenCode".to_string());
    }

    pub fn load_demo_composer_scene(&mut self) {
        self.load_demo_overlay_scene();
        self.mode = SurfaceMode::MainWindow;
        self.active_tab = ActiveTab::Composer;
    }

    pub fn reanalyze(&mut self) {
        self.analysis = analyze_offline(
            &self.draft,
            self.vocab.terms(),
            self.active_context.as_ref(),
        );
        self.selected_suggestion = 0;
    }

    pub fn visible_suggestions(&self) -> Vec<Suggestion> {
        let mut merged = Vec::new();
        for s in &self.analysis.suggestions {
            if !self.dismissed_ids.contains(&s.id) {
                merged.push(s.clone());
            }
        }
        for s in &self.ai_suggestions {
            if !self.dismissed_ids.contains(&s.id)
                && !merged
                    .iter()
                    .any(|m| m.suggested_term.eq_ignore_ascii_case(&s.suggested_term))
            {
                merged.push(s.clone());
            }
        }
        merged
    }

    pub fn accept_suggestion(&mut self, id: &str) {
        let Some(sug) = self.visible_suggestions().into_iter().find(|s| s.id == id) else {
            return;
        };
        let updated = apply_suggestion_in_place(&self.draft, &sug);
        self.draft = updated.clone();
        self.dismissed_ids.insert(sug.id.clone());
        self.vocab.record_accepted();
        let _ = platform::apply_text_in_place(&updated);
        self.status_toast = Some(format!("Applied \"{}\" in place.", sug.suggested_term));
        self.reanalyze();
    }

    pub fn dismiss_suggestion(&mut self, id: &str) {
        self.dismissed_ids.insert(id.to_string());
    }

    pub fn add_suggested_term_to_vocab(&mut self, sug: &Suggestion) {
        if self
            .vocab
            .add_from_ai(&sug.suggested_term, &sug.meaning, Some(&sug.vague_phrase))
            .is_ok()
        {
            for item in &mut self.ai_suggestions {
                if item.suggested_term.eq_ignore_ascii_case(&sug.suggested_term) {
                    item.is_new_term = false;
                }
            }
            self.status_toast = Some(format!("Added \"{}\" to your vocabulary.", sug.suggested_term));
        }
    }
}

pub fn view_root(s: &AppState, cx: &mut Cx<AppState>) -> El {
    match s.mode {
        SurfaceMode::FloatingOverlay => overlay::view_overlay(s, cx),
        SurfaceMode::MainWindow => vocab_window::view_main_window(s, cx),
    }
}

fn is_headless_invocation() -> bool {
    std::env::args().any(|a| {
        matches!(
            a.as_str(),
            "--snap"
                | "--tree"
                | "--trace"
                | "--frames"
                | "--strip"
                | "--list-scenes"
                | "--list-windows"
                | "--script"
        )
    })
}

fn setup_background_observers(s: &mut AppState, _waker: rune::Waker) {
    if is_headless_invocation() {
        return;
    }
    ipc::start_listener(s.live_ipc.clone());
    let shared = Arc::clone(&s.shared_draft);
    let policy = s.privacy.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(350));
            if let Some(focused) = platform::read_focused_draft(&policy) {
                let mut g = shared.lock().unwrap_or_else(|e| e.into_inner());
                *g = Some((focused.agent_id, focused.text));
            }
        }
    });
}

fn poll_updates(s: &mut AppState, _t: f64, _tx: &mut Tx) -> bool {
    if is_headless_invocation() || !s.privacy.observing {
        return false;
    }
    let next = s
        .shared_draft
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some((agent_id, text)) = next
        && text != s.draft
    {
        s.active_agent = Some(agent_id.clone());
        s.active_context = resolve_active_context(Some(&agent_id), &s.live_ipc);
        s.draft = text;
        s.dismissed_ids.clear();
        s.reanalyze();
        return true;
    }
    false
}

/// Launch the native Rune desktop app (or headless `--snap` renderer when headless flags are passed).
pub fn launch_app(overlay_only: bool, composer_prefill: Option<String>) {
    if is_headless_invocation() {
        rune::run(AppSpec::<AppState> {
            scenes: &[
                ("overlay", AppState::load_demo_overlay_scene),
                ("vocab", AppState::load_demo_vocab_scene),
                ("composer", AppState::load_demo_composer_scene),
            ],
            ..AppSpec::new(
                "megacook",
                (980.0, 680.0),
                || AppState::new(SurfaceMode::MainWindow),
                view_root,
            )
        });
        return;
    }

    if overlay_only {
        let mut initial = AppState::new(SurfaceMode::FloatingOverlay);
        if let Some(ref pre) = composer_prefill {
            initial.draft = pre.clone();
            initial.reanalyze();
        }
        let spec = AppSpec {
            setup: Some(setup_background_observers),
            poll: Some(poll_updates),
            ..AppSpec::new(
                "megacook",
                (480.0, 340.0),
                || AppState::new(SurfaceMode::FloatingOverlay),
                view_root,
            )
        };
        rune::run_windows(move |_displays| {
            let opts = WindowOptions::launcher_panel()
                .transparent(true)
                .macos(|m| m.nonactivating_panel(true))
                .windows(|w| w.no_activate(true).tool_window(true));
            vec![WindowSpec::new("megacook-overlay", spec).state(initial).options(opts)]
        });
        return;
    }

    rune::run_windows(move |_displays| {
        let mut main_state = AppState::new(SurfaceMode::MainWindow);
        if let Some(ref pre) = composer_prefill {
            main_state.active_tab = ActiveTab::Composer;
            main_state.draft = pre.clone();
            main_state.reanalyze();
        }
        let main_spec = AppSpec {
            setup: Some(setup_background_observers),
            poll: Some(poll_updates),
            ..AppSpec::new(
                "megacook",
                (980.0, 680.0),
                || AppState::new(SurfaceMode::MainWindow),
                view_root,
            )
        };
        let overlay_spec = AppSpec::new(
            "megacook overlay",
            (480.0, 320.0),
            || AppState::new(SurfaceMode::FloatingOverlay),
            view_root,
        );
        let overlay_opts = WindowOptions::launcher_panel()
            .transparent(true)
            .macos(|m| m.nonactivating_panel(true))
            .windows(|w| w.no_activate(true).tool_window(true));

        vec![
            WindowSpec::new("megacook", main_spec).state(main_state),
            WindowSpec::new("megacook-overlay", overlay_spec).options(overlay_opts),
        ]
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn overlay_and_vocab_views_render_headlessly_and_accept_updates_draft() {
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut st = AppState::new(SurfaceMode::FloatingOverlay);
        st.load_demo_overlay_scene();
        let mut rt = Runtime::new(st, view_root, (480.0, 340.0), env);
        rt.frame(0.0);

        let before = rt.state.draft.clone();
        let (x, y) = rt.find("accept-0").expect("accept-0 button should exist");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_ne!(rt.state.draft, before);
        assert!(rt.state.draft.to_lowercase().contains("empirical"));
    }
}
