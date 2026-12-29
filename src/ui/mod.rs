//! Rune native desktop UI host for megacook:
//! - Main Vocab, Agents & Composer window
//! - Non-focus-stealing floating Overlay window sharing the SAME `AppState` via `open_shared_window`
//! - Live debounced AI suggestion engine with stale cancellation, LRU cache, and rate limiting
//! - Atomic pause flag shared with the background observer, off-UI-thread context resolution,
//!   auto-show/hide overlay, dynamic modifier global shortcuts, and verified in-place Accept
//! - Headless `--snap` scenes (`overlay`, `vocab`, `composer`) for automated PNG verification.

pub mod overlay;
pub mod theme;
pub mod vocab_window;

use crate::adapters::{AgentStatus, detect_all_status};
use crate::analyzer::ai::AiSuggestionEngine;
use crate::analyzer::{
    Analysis, Suggestion, SuggestionSource, analyze_offline, apply_suggestion_in_place,
};
use crate::context::ipc::ControlCommand;
use crate::context::{ChatContext, ChatTurn, LiveContextStore, ipc, resolve_active_context};
use crate::platform::{
    FocusedDraft, ObservedTarget, OsPlatformBackend, PlatformBackend, PrivacyPolicy, ScreenRect,
};
use crate::vocab::{Category, Term, VocabStore, slugify};
use rune::{
    Align, App, AppHandle, AppSpec, Cx, DisplayTarget, El, OverlayPlacement, ScreenEdge,
    SharedWindowSpec, Shortcut, ShortcutId, TextEdit, Tx, WindowHandle, WindowOptions, WindowSpec,
};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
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

#[derive(Clone, Debug)]
pub struct ObservedSnapshot {
    pub focused: Option<FocusedDraft>,
    pub context: Option<ChatContext>,
}

type PendingAiSlot = Arc<Mutex<Option<(u64, String, Result<Vec<Suggestion>, String>)>>>;

pub struct AppState {
    pub mode: SurfaceMode,
    pub active_tab: ActiveTab,
    pub vocab_filter: VocabFilter,
    pub search_edit: TextEdit,
    pub composer_edit: TextEdit,
    pub show_vocab_form: bool,
    pub editing_term_id: Option<String>,
    pub vocab_term_edit: TextEdit,
    pub vocab_meaning_edit: TextEdit,
    pub vocab_replaces_edit: TextEdit,
    pub vocab: VocabStore,
    pub privacy: PrivacyPolicy,
    pub observing_flag: Arc<AtomicBool>,
    pub active_agent: Option<String>,
    pub active_context: Option<ChatContext>,
    pub observed_target: Option<ObservedTarget>,
    pub last_anchor: Option<ScreenRect>,
    pub draft: String,
    pub analysis: Analysis,
    pub ai_enabled: bool,
    pub ai_loading: bool,
    pub ai_suggestions: Vec<Suggestion>,
    pub ai_engine: AiSuggestionEngine,
    pub pending_ai: PendingAiSlot,
    pub dismissed_pairs: HashSet<(String, String)>,
    pub selected_suggestion: usize,
    pub agent_statuses: Vec<AgentStatus>,
    pub status_toast: Option<String>,
    pub live_ipc: LiveContextStore,
    pub shared_observation: Arc<Mutex<Option<ObservedSnapshot>>>,
    pub pending_commands: Arc<Mutex<Vec<ControlCommand>>>,
    pub platform: Arc<dyn PlatformBackend>,
    pub waker: Option<rune::Waker>,
    pub app_handle: Option<AppHandle<AppState>>,
    pub overlay_handle: Option<WindowHandle>,
    pub overlay_visible: bool,
    pub registered_shortcuts: Vec<ShortcutId>,
}

pub fn shortcut_label(action: &str) -> &'static str {
    if cfg!(target_os = "macos") {
        match action {
            "accept" => "Cmd+Alt+Enter",
            "dismiss" => "Cmd+Alt+Del",
            "add" => "Cmd+Alt+A",
            _ => "",
        }
    } else {
        match action {
            "accept" => "Ctrl+Alt+Enter",
            "dismiss" => "Ctrl+Alt+Bksp",
            "add" => "Ctrl+Alt+A",
            _ => "",
        }
    }
}

fn shortcut_accel(action: &str) -> &'static str {
    if cfg!(target_os = "macos") {
        match action {
            "accept" => "cmd+alt+enter",
            "dismiss" => "cmd+alt+backspace",
            "add" => "cmd+alt+a",
            _ => "",
        }
    } else {
        match action {
            "accept" => "ctrl+alt+enter",
            "dismiss" => "ctrl+alt+backspace",
            "add" => "ctrl+alt+a",
            _ => "",
        }
    }
}

fn dismissal_key(sug: &Suggestion) -> (String, String) {
    (
        sug.vague_phrase.trim().to_lowercase(),
        sug.suggested_term.trim().to_lowercase(),
    )
}

impl AppState {
    pub fn new(mode: SurfaceMode) -> Self {
        Self::new_with_deps(
            mode,
            VocabStore::load_default(),
            Arc::new(OsPlatformBackend),
            AiSuggestionEngine::default(),
        )
    }

    /// Construct an isolated AppState for tests (in-memory vocab, fake platform, fake AI CLI).
    pub fn new_with_deps(
        mode: SurfaceMode,
        vocab: VocabStore,
        platform: Arc<dyn PlatformBackend>,
        ai_engine: AiSuggestionEngine,
    ) -> Self {
        let agent_statuses = detect_all_status(false);
        let live_ipc = LiveContextStore::new();
        let privacy = PrivacyPolicy::default();
        let observing_flag = Arc::new(AtomicBool::new(privacy.observing));
        let mut s = Self {
            mode,
            active_tab: ActiveTab::Vocabulary,
            vocab_filter: VocabFilter::All,
            search_edit: TextEdit::new(""),
            composer_edit: TextEdit::new(""),
            show_vocab_form: false,
            editing_term_id: None,
            vocab_term_edit: TextEdit::new(""),
            vocab_meaning_edit: TextEdit::new(""),
            vocab_replaces_edit: TextEdit::new(""),
            vocab,
            privacy,
            observing_flag,
            active_agent: None,
            active_context: None,
            observed_target: None,
            last_anchor: None,
            draft: String::new(),
            analysis: Analysis::default(),
            ai_enabled: true,
            ai_loading: false,
            ai_suggestions: Vec::new(),
            ai_engine,
            pending_ai: Arc::new(Mutex::new(None)),
            dismissed_pairs: HashSet::new(),
            selected_suggestion: 0,
            agent_statuses,
            status_toast: None,
            live_ipc,
            shared_observation: Arc::new(Mutex::new(None)),
            pending_commands: Arc::new(Mutex::new(Vec::new())),
            platform,
            waker: None,
            app_handle: None,
            overlay_handle: None,
            overlay_visible: false,
            registered_shortcuts: Vec::new(),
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
                text: "Refactoring checkout loading flags and shader lighting in the preview"
                    .to_string(),
            }],
        });
        self.draft = "Don't guess why the frame drops, clean up these confusing flags, and add realistic bounced lighting.".to_string();
        self.composer_edit = TextEdit::new(&self.draft);
        self.observed_target = Some(ObservedTarget {
            agent_id: "cursor".to_string(),
            app_name: "Cursor".to_string(),
            window_title: "hacx - Cursor".to_string(),
            expected_draft: self.draft.clone(),
        });
        self.reanalyze();
        self.ai_suggestions = vec![Suggestion {
            id: "ai:0:global-illumination".to_string(),
            vague_phrase: "realistic bounced lighting".to_string(),
            suggested_term: "global illumination".to_string(),
            reason: "Matches the preview shader lighting discussion in this chat.".to_string(),
            meaning: "Indirect light bouncing between surfaces for realistic scene lighting."
                .to_string(),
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

    pub fn set_observing(&mut self, observing: bool) {
        self.privacy.observing = observing;
        self.observing_flag.store(observing, Ordering::Release);
        if !observing {
            self.ai_engine.cancel_pending();
            self.ai_loading = false;
            self.observed_target = None;
            self.status_toast = Some("Observation paused.".to_string());
        } else {
            self.status_toast = Some("Observation resumed.".to_string());
        }
        self.sync_overlay_visibility_and_shortcuts();
    }

    pub fn toggle_observing(&mut self) {
        self.set_observing(!self.privacy.observing);
    }

    pub fn toggle_ai(&mut self) {
        self.ai_enabled = !self.ai_enabled;
        if !self.ai_enabled {
            self.ai_engine.cancel_pending();
            self.ai_loading = false;
            self.ai_suggestions.clear();
            self.status_toast = Some("AI suggestions turned off (offline only).".to_string());
        } else {
            self.status_toast = Some("AI suggestions enabled.".to_string());
            self.trigger_ai_if_eligible();
        }
        self.sync_overlay_visibility_and_shortcuts();
    }

    pub fn reanalyze(&mut self) {
        self.analysis = analyze_offline(
            &self.draft,
            self.vocab.terms(),
            self.active_context.as_ref(),
        );
        self.selected_suggestion = 0;
    }

    /// Clear stale AI suggestions and schedule a fresh debounced AI request if enabled.
    pub fn trigger_ai_if_eligible(&mut self) {
        self.ai_suggestions.clear();
        self.ai_engine.cancel_pending();
        if !self.ai_enabled || self.draft.trim().len() < 12 {
            self.ai_loading = false;
            return;
        }
        self.ai_loading = true;
        let draft_snap = self.draft.clone();
        let ctx_snap = self.active_context.clone();
        let vocab_snap = self.vocab.terms().to_vec();
        let preferred_agent = self
            .observed_target
            .as_ref()
            .map(|t| t.agent_id.clone())
            .or_else(|| self.active_context.as_ref().map(|c| c.agent.clone()));
        let pending = Arc::clone(&self.pending_ai);
        let waker = self.waker.clone();

        self.ai_engine.request_debounced(
            draft_snap.clone(),
            ctx_snap,
            vocab_snap,
            preferred_agent,
            move |req_gen, result| {
                let mut g = pending.lock().unwrap_or_else(|e| e.into_inner());
                *g = Some((req_gen, draft_snap, result));
                drop(g);
                if let Some(w) = waker {
                    w();
                }
            },
        );
    }

    /// Called whenever the user edits text inside the native Composer text_input.
    pub fn on_composer_changed(&mut self) {
        let new_text = self.composer_edit.text.clone();
        if new_text == self.draft {
            return;
        }
        if new_text.trim().is_empty() {
            self.dismissed_pairs.clear();
        }
        self.draft = new_text;
        self.reanalyze();
        self.trigger_ai_if_eligible();
    }

    /// Apply a new snapshot produced by the background observer thread.
    pub fn apply_observed_snapshot(&mut self, snap: ObservedSnapshot) -> bool {
        if !self.privacy.observing {
            self.observed_target = None;
            self.sync_overlay_visibility_and_shortcuts();
            return false;
        }

        match snap.focused {
            Some(focused) => {
                let app_changed = self
                    .observed_target
                    .as_ref()
                    .is_some_and(|prev| prev.app_name != focused.app_name || prev.agent_id != focused.agent_id);
                let draft_changed = focused.text != self.draft
                    || self.observed_target.is_none()
                    || app_changed;

                if app_changed || focused.text.trim().is_empty() {
                    self.dismissed_pairs.clear();
                }

                self.active_agent = Some(focused.app_name.clone());
                self.last_anchor = focused.anchor.clone();
                self.observed_target = Some(ObservedTarget::from_focused(&focused));
                if snap.context.is_some() {
                    self.active_context = snap.context;
                }

                if draft_changed {
                    self.draft = focused.text;
                    self.reanalyze();
                    self.trigger_ai_if_eligible();
                }
                self.sync_overlay_visibility_and_shortcuts();
                draft_changed
            }
            None => {
                let had_target = self.observed_target.is_some();
                self.observed_target = None;
                self.last_anchor = None;
                self.sync_overlay_visibility_and_shortcuts();
                had_target
            }
        }
    }

    /// Drain any completed AI suggestion result from the background worker.
    pub fn drain_pending_ai(&mut self) -> bool {
        let item = self
            .pending_ai
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let Some((req_gen, draft_snap, result)) = item else {
            return false;
        };
        if req_gen != self.ai_engine.current_generation() || draft_snap != self.draft {
            return false; // Stale result discarded.
        }
        self.ai_loading = false;
        match result {
            Ok(suggestions) => {
                self.ai_suggestions = suggestions;
                self.sync_overlay_visibility_and_shortcuts();
                true
            }
            Err(_) => {
                // Keep offline suggestions silently; no noisy error banner on every pause.
                false
            }
        }
    }

    pub fn visible_suggestions(&self) -> Vec<Suggestion> {
        let mut merged = Vec::new();
        for s in &self.analysis.suggestions {
            if !self.dismissed_pairs.contains(&dismissal_key(s)) {
                merged.push(s.clone());
            }
        }
        for s in &self.ai_suggestions {
            if !self.dismissed_pairs.contains(&dismissal_key(s))
                && !merged
                    .iter()
                    .any(|m| m.suggested_term.eq_ignore_ascii_case(&s.suggested_term))
            {
                merged.push(s.clone());
            }
        }
        merged
    }

    pub fn accept_suggestion_from(&mut self, id: &str, from_composer: bool) {
        let Some(sug) = self.visible_suggestions().into_iter().find(|s| s.id == id) else {
            return;
        };
        let updated = apply_suggestion_in_place(&self.draft, &sug);

        if from_composer {
            self.draft = updated.clone();
            self.composer_edit = TextEdit::new(&updated);
            self.dismissed_pairs.insert(dismissal_key(&sug));
            self.vocab.record_accepted();
            self.status_toast = Some(format!("Applied \"{}\" in Composer.", sug.suggested_term));
            self.reanalyze();
            self.trigger_ai_if_eligible();
            return;
        }

        let Some(ref target) = self.observed_target else {
            self.status_toast = Some("No allowlisted target field is active.".to_string());
            return;
        };

        match self
            .platform
            .apply_text_in_place_verified(&self.privacy, target, &updated)
        {
            Ok(()) => {
                self.draft = updated.clone();
                if let Some(ref mut t) = self.observed_target {
                    t.expected_draft = updated;
                }
                self.dismissed_pairs.insert(dismissal_key(&sug));
                self.vocab.record_accepted();
                self.status_toast = Some(format!("Applied \"{}\" in place.", sug.suggested_term));
                self.reanalyze();
                self.sync_overlay_visibility_and_shortcuts();
            }
            Err(reason) => {
                self.status_toast = Some(reason);
            }
        }
    }

    pub fn accept_suggestion(&mut self, id: &str) {
        let from_composer =
            self.mode == SurfaceMode::MainWindow && self.active_tab == ActiveTab::Composer;
        self.accept_suggestion_from(id, from_composer);
    }

    pub fn accept_top_suggestion(&mut self) {
        if let Some(top) = self.visible_suggestions().first() {
            let id = top.id.clone();
            self.accept_suggestion_from(&id, false);
        }
    }

    pub fn dismiss_suggestion(&mut self, id: &str) {
        if let Some(sug) = self.visible_suggestions().into_iter().find(|s| s.id == id) {
            self.dismissed_pairs.insert(dismissal_key(&sug));
            self.sync_overlay_visibility_and_shortcuts();
        }
    }

    pub fn dismiss_top_suggestion(&mut self) {
        if let Some(top) = self.visible_suggestions().first() {
            let id = top.id.clone();
            self.dismiss_suggestion(&id);
        }
    }

    pub fn add_top_novel_to_vocab(&mut self) {
        if let Some(novel) = self.visible_suggestions().into_iter().find(|s| s.is_new_term) {
            self.add_suggested_term_to_vocab(&novel);
        }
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

    pub fn open_new_vocab_form(&mut self) {
        self.show_vocab_form = true;
        self.editing_term_id = None;
        self.vocab_term_edit = TextEdit::new("");
        self.vocab_meaning_edit = TextEdit::new("");
        self.vocab_replaces_edit = TextEdit::new("");
    }

    pub fn open_edit_vocab_form(&mut self, term: &Term) {
        self.show_vocab_form = true;
        self.editing_term_id = Some(term.id.clone());
        self.vocab_term_edit = TextEdit::new(&term.term);
        self.vocab_meaning_edit = TextEdit::new(&term.meaning);
        self.vocab_replaces_edit = TextEdit::new(term.replaces.join(", "));
    }

    pub fn save_vocab_form(&mut self) {
        let term_name = self.vocab_term_edit.text.trim().to_string();
        let meaning = self.vocab_meaning_edit.text.trim().to_string();
        if term_name.is_empty() || meaning.is_empty() {
            self.status_toast = Some("Term and meaning are required.".to_string());
            return;
        }
        let replaces: Vec<String> = self
            .vocab_replaces_edit
            .text
            .split(',')
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let id = self
            .editing_term_id
            .clone()
            .unwrap_or_else(|| slugify(&term_name));
        let existing = self.vocab.terms().iter().find(|t| t.id == id).cloned();
        let entry = Term {
            id,
            term: term_name.clone(),
            category: existing
                .as_ref()
                .map(|t| t.category.clone())
                .unwrap_or(Category::Custom),
            source: existing
                .as_ref()
                .map(|t| t.source.clone())
                .unwrap_or_else(|| "custom".to_string()),
            meaning,
            replaces,
            example_before: existing
                .as_ref()
                .map(|t| t.example_before.clone())
                .unwrap_or_default(),
            example_after: existing
                .as_ref()
                .map(|t| t.example_after.clone())
                .unwrap_or_default(),
            builtin: existing.as_ref().is_some_and(|t| t.builtin),
        };
        match self.vocab.add_or_update(entry) {
            Ok(()) => {
                self.show_vocab_form = false;
                self.editing_term_id = None;
                self.status_toast = Some(format!("Saved \"{term_name}\" to vocabulary."));
                self.reanalyze();
            }
            Err(e) => {
                self.status_toast = Some(format!("Failed to save term: {e}"));
            }
        }
    }

    pub fn delete_vocab_term(&mut self, id: &str) {
        if let Ok(true) = self.vocab.remove(id) {
            self.status_toast = Some("Removed term from vocabulary.".to_string());
            self.reanalyze();
        }
    }

    pub fn handle_control_command(&mut self, cmd: ControlCommand) {
        match cmd {
            ControlCommand::AcceptTop => self.accept_top_suggestion(),
            ControlCommand::DismissTop => self.dismiss_top_suggestion(),
            ControlCommand::AddTopToVocab => self.add_top_novel_to_vocab(),
            ControlCommand::TogglePause => self.toggle_observing(),
        }
    }

    /// Show the floating overlay ONLY when observing an allowlisted app with non-empty suggestions;
    /// hide it otherwise and unregister global shortcuts whenever hidden.
    pub fn sync_overlay_visibility_and_shortcuts(&mut self) {
        let should_show = self.privacy.observing
            && self.observed_target.is_some()
            && !self.visible_suggestions().is_empty();

        if should_show {
            self.position_overlay();
            if !self.overlay_visible {
                if let Some(ref oh) = self.overlay_handle {
                    oh.set_visible(true);
                } else if self.mode == SurfaceMode::FloatingOverlay
                    && let Some(ref ah) = self.app_handle
                {
                    ah.show();
                }
                self.overlay_visible = true;
                self.register_overlay_shortcuts();
            }
        } else if self.overlay_visible {
            if let Some(ref oh) = self.overlay_handle {
                oh.hide();
            } else if self.mode == SurfaceMode::FloatingOverlay
                && let Some(ref ah) = self.app_handle
            {
                ah.hide();
            }
            self.overlay_visible = false;
            self.unregister_overlay_shortcuts();
        }
    }

    fn position_overlay(&self) {
        let pos = self.last_anchor.as_ref().and_then(|r| {
            if r.width > 0.0 && r.height > 0.0 {
                let x = r.x.max(16.0) as i32;
                let y = if r.y > 290.0 {
                    (r.y - 270.0) as i32
                } else {
                    (r.y + r.height + 12.0) as i32
                };
                Some((x, y))
            } else {
                None
            }
        });
        let corner = OverlayPlacement::Edge {
            edge: ScreenEdge::Bottom,
            margin: 24.0,
            align: Align::End,
            inset: 24.0,
        };
        if let Some(ref oh) = self.overlay_handle {
            if let Some(p) = pos {
                oh.set_position(p);
            } else {
                oh.place(DisplayTarget::Primary, corner);
            }
        } else if self.mode == SurfaceMode::FloatingOverlay
            && let Some(ref ah) = self.app_handle
        {
            if let Some(p) = pos {
                ah.set_position(p);
            } else {
                ah.place(DisplayTarget::Primary, corner);
            }
        }
    }

    fn register_overlay_shortcuts(&mut self) {
        if !self.registered_shortcuts.is_empty() {
            return;
        }
        let Some(ref ah) = self.app_handle else {
            return;
        };
        if let Ok(sc) = shortcut_accel("accept").parse::<Shortcut>()
            && let Ok(id) = ah.register_shortcut_named(
                sc,
                "megacook.accept",
                "Accept top megacook prompt suggestion",
                |s: &mut AppState, _| s.accept_top_suggestion(),
            )
        {
            self.registered_shortcuts.push(id);
        }
        if let Ok(sc) = shortcut_accel("dismiss").parse::<Shortcut>()
            && let Ok(id) = ah.register_shortcut_named(
                sc,
                "megacook.dismiss",
                "Dismiss top megacook prompt suggestion",
                |s: &mut AppState, _| s.dismiss_top_suggestion(),
            )
        {
            self.registered_shortcuts.push(id);
        }
        if let Ok(sc) = shortcut_accel("add").parse::<Shortcut>()
            && let Ok(id) = ah.register_shortcut_named(
                sc,
                "megacook.add_vocab",
                "Add novel megacook term to vocabulary",
                |s: &mut AppState, _| s.add_top_novel_to_vocab(),
            )
        {
            self.registered_shortcuts.push(id);
        }
    }

    fn unregister_overlay_shortcuts(&mut self) {
        let Some(ref ah) = self.app_handle else {
            self.registered_shortcuts.clear();
            return;
        };
        for id in self.registered_shortcuts.drain(..) {
            let _ = ah.unregister_shortcut(id);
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

fn setup_background_observers(s: &mut AppState, waker: rune::Waker) {
    if is_headless_invocation() {
        return;
    }
    s.waker = Some(waker.clone());

    let ipc_waker = waker.clone();
    let cmd_queue = Arc::clone(&s.pending_commands);
    let cmd_waker = waker.clone();
    ipc::start_listener_with_callbacks(
        s.live_ipc.clone(),
        Arc::new(move || ipc_waker()),
        Arc::new(move |cmd| {
            cmd_queue.lock().unwrap_or_else(|e| e.into_inner()).push(cmd);
            cmd_waker();
        }),
    );

    let shared_obs = Arc::clone(&s.shared_observation);
    let observing_flag = Arc::clone(&s.observing_flag);
    let base_policy = s.privacy.clone();
    let live_ipc = s.live_ipc.clone();
    let platform = Arc::clone(&s.platform);

    std::thread::spawn(move || {
        let mut last_state: Option<(String, String, String)> = None;
        loop {
            std::thread::sleep(Duration::from_millis(320));
            if !observing_flag.load(Ordering::Acquire) {
                if last_state.take().is_some() {
                    let mut g = shared_obs.lock().unwrap_or_else(|e| e.into_inner());
                    *g = Some(ObservedSnapshot {
                        focused: None,
                        context: None,
                    });
                    drop(g);
                    waker();
                }
                continue;
            }

            let mut policy = base_policy.clone();
            policy.observing = true;
            let focused = platform.read_focused_draft(&policy);
            let sig = focused
                .as_ref()
                .map(|f| (f.agent_id.clone(), f.app_name.clone(), f.text.clone()));

            if sig != last_state {
                last_state = sig;
                // Resolve chat context off the UI thread!
                let context = focused
                    .as_ref()
                    .and_then(|f| resolve_active_context(Some(&f.agent_id), &live_ipc));
                let mut g = shared_obs.lock().unwrap_or_else(|e| e.into_inner());
                *g = Some(ObservedSnapshot { focused, context });
                drop(g);
                waker();
            }
        }
    });
}

fn poll_updates(s: &mut AppState, _t: f64, _tx: &mut Tx) -> bool {
    if is_headless_invocation() {
        return false;
    }
    let mut dirty = false;

    // 1. Drain IPC control commands (e.g. from Hyprland `megacook accept`).
    let cmds: Vec<ControlCommand> = {
        let mut g = s.pending_commands.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *g)
    };
    for cmd in cmds {
        s.handle_control_command(cmd);
        dirty = true;
    }

    // 2. Drain background platform + context observations.
    let next_obs = s
        .shared_observation
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some(obs) = next_obs
        && s.apply_observed_snapshot(obs)
    {
        dirty = true;
    }

    // 3. Drain debounced AI suggestion results.
    if s.drain_pending_ai() {
        dirty = true;
    }

    dirty
}

fn overlay_window_options() -> WindowOptions {
    WindowOptions::launcher_panel()
        .visible(false)
        .transparent(true)
        .macos(|m| m.nonactivating_panel(true))
        .windows(|w| w.no_activate(true).tool_window(true))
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
                || AppState::new_with_deps(
                    SurfaceMode::MainWindow,
                    VocabStore::in_memory(),
                    Arc::new(OsPlatformBackend),
                    AiSuggestionEngine::default(),
                ),
                view_root,
            )
        });
        return;
    }

    if overlay_only {
        let spec = AppSpec {
            setup: Some(setup_background_observers),
            poll: Some(poll_updates),
            ..AppSpec::new(
                "megacook",
                (460.0, 385.0),
                || unreachable!(),
                overlay::view_overlay,
            )
        };
        let app = App::new(spec).keep_running();
        let handle = app.handle();
        let app = app.init(move || {
            let mut st = AppState::new(SurfaceMode::FloatingOverlay);
            st.app_handle = Some(handle.clone());
            if let Some(ref pre) = composer_prefill {
                st.draft = pre.clone();
                st.reanalyze();
            }
            st
        });
        rune::run_windows(move |_displays| {
            vec![WindowSpec::from_app("megacook-overlay", app).options(overlay_window_options())]
        });
        return;
    }

    // Default launch: Main window + shared Floating Overlay window backed by ONE AppState.
    let main_spec = AppSpec {
        setup: Some(setup_background_observers),
        poll: Some(poll_updates),
        ..AppSpec::new(
            "megacook",
            (980.0, 680.0),
            || unreachable!(),
            vocab_window::view_main_window,
        )
    };
    let app = App::new(main_spec).keep_running();
    let app_handle = app.handle();
    let overlay_spec = SharedWindowSpec::new(
        "megacook-overlay",
        "megacook overlay",
        (460.0, 385.0),
        overlay::view_overlay,
    )
    .options(overlay_window_options())
    .keep_running();
    let overlay_handle = app_handle.open_shared_window(overlay_spec);

    let app = app.init(move || {
        let mut st = AppState::new(SurfaceMode::MainWindow);
        st.app_handle = Some(app_handle.clone());
        st.overlay_handle = Some(overlay_handle.clone());
        if let Some(ref pre) = composer_prefill {
            st.active_tab = ActiveTab::Composer;
            st.draft = pre.clone();
            st.composer_edit = TextEdit::new(pre);
            st.reanalyze();
        }
        st
    });

    rune::run_windows(move |_displays| vec![WindowSpec::from_app("megacook", app)]);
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
        let mut st = AppState::new_with_deps(
            SurfaceMode::MainWindow,
            VocabStore::in_memory(),
            Arc::new(OsPlatformBackend),
            AiSuggestionEngine::default(),
        );
        st.load_demo_composer_scene();
        let mut rt = Runtime::new(st, view_root, (980.0, 680.0), env);
        rt.frame(0.0);
        let initial_draft = rt.state.draft.clone();
        let first_id = rt.state.visible_suggestions()[0].id.clone();
        rt.state.accept_suggestion_from(&first_id, true);
        rt.frame(0.016);
        assert_ne!(rt.state.draft, initial_draft);
        assert_eq!(rt.state.composer_edit.text, rt.state.draft);
    }
}
