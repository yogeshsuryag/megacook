//! Rune native desktop UI host for megacook v2:
//! - Raycast-style Vocabulary Launcher (03-vocab-launcher.png) & Settings (04-settings.png)
//! - Non-focus-stealing click-through floating Overlay (01-ghost-inline.png & 02-fallback-strip-and-menu.png)
//!   using Rune's native `OverlaySpec` (Wayland `zwlr_layer_shell_v1`, X11 override-redirect,
//!   macOS non-activating `NSPanel`, Windows `WS_EX_NOACTIVATE | WS_EX_TRANSPARENT`)
//! - Dynamic shortcut gating: Tab accepts ONLY while a suggestion is visible and passes through
//!   otherwise, with automatic fallback to Ctrl+Alt+Enter (Cmd+Alt+Enter on macOS) if global Tab
//!   registration is unsupported on the active platform/compositor.
//! - Headless `--snap` scenes: `ghost-inline`, `fallback-strip`, `vocab`, `settings` (plus
//!   legacy `overlay` / `composer` aliases).

pub mod components;
pub mod overlay;
pub mod settings_window;
pub mod tokens;
pub mod vocab_window;

use crate::adapters::{AgentStatus, detect_all_status};
use crate::analyzer::ai::AiSuggestionEngine;
use crate::analyzer::{
    Analysis, Suggestion, SuggestionSource, analyze_offline, apply_suggestion_in_place,
};
use crate::config::{AcceptShortcut, AppSettings, SettingsStore};
use crate::context::ipc::ControlCommand;
use crate::context::{ChatContext, ChatTurn, LiveContextStore, ipc, resolve_active_context};
use crate::platform::{
    FocusedDraft, ObservedTarget, OsPlatformBackend, OverlayDisplayMode, PlatformBackend,
    PrivacyPolicy, ScreenRect, select_overlay_mode,
};
use crate::vocab::{Category, Term, VocabStore, slugify};
use rune::{
    Align, App, AppHandle, AppSpec, Cx, DisplayTarget, El, KeyPolicy, OverlayInput,
    OverlayLevel, OverlayOptions, OverlayPlacement, ScreenEdge, SharedWindowSpec, Shortcut,
    ShortcutId, TextEdit, Tx, WindowHandle, WindowOptions, WindowSpec,
};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainView {
    Vocabulary,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    GhostSuggestions,
    Agents,
    Vocabulary,
    AiProvider,
    Privacy,
    About,
}

impl SettingsSection {
    pub fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::GhostSuggestions => "Ghost Suggestions",
            Self::Agents => "Agents",
            Self::Vocabulary => "Vocabulary",
            Self::AiProvider => "AI Provider",
            Self::Privacy => "Privacy",
            Self::About => "About",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveTab {
    Vocabulary,
    Agents,
    Composer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceMode {
    MainWindow,
    FloatingOverlay,
    SettingsWindow,
}

#[derive(Clone, Debug)]
pub struct ObservedSnapshot {
    pub focused: Option<FocusedDraft>,
    pub context: Option<ChatContext>,
}

/// Pure, unit-testable plan of which global shortcuts should be registered right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveShortcutPlan {
    pub accept: Option<String>,
    pub action_menu: Option<String>,
    pub add_to_vocab: Option<String>,
    pub dismiss: Option<String>,
    pub escape_dismiss: Option<String>,
}

impl ActiveShortcutPlan {
    pub fn empty() -> Self {
        Self {
            accept: None,
            action_menu: None,
            add_to_vocab: None,
            dismiss: None,
            escape_dismiss: None,
        }
    }

    pub fn for_state(overlay_visible: bool, settings: &AppSettings, tab_supported: bool) -> Self {
        if !overlay_visible {
            return Self::empty();
        }
        let accept = match settings.shortcuts.accept {
            AcceptShortcut::Tab if tab_supported => "tab".to_string(),
            _ => AcceptShortcut::fallback_accelerator().to_string(),
        };
        let escape_dismiss = settings
            .shortcuts
            .escape_dismisses
            .then(|| "escape".to_string());
        Self {
            accept: Some(accept),
            action_menu: Some(settings.shortcuts.action_menu.clone()),
            add_to_vocab: Some(settings.shortcuts.add_to_vocab.clone()),
            dismiss: Some(settings.shortcuts.dismiss.clone()),
            escape_dismiss,
        }
    }
}

type PendingAiSlot = Arc<Mutex<Option<(u64, String, Result<Vec<Suggestion>, String>)>>>;

pub struct AppState {
    pub mode: SurfaceMode,
    pub main_view: MainView,
    pub active_tab: ActiveTab,
    pub settings_section: SettingsSection,
    pub settings_history: Vec<SettingsSection>,
    pub settings_history_index: usize,
    pub settings_store: SettingsStore,
    pub search_edit: TextEdit,
    pub composer_edit: TextEdit,
    pub selected_vocab_index: usize,
    pub vocab_actions_open: bool,
    pub show_vocab_form: bool,
    pub editing_term_id: Option<String>,
    pub vocab_term_edit: TextEdit,
    pub vocab_meaning_edit: TextEdit,
    pub vocab_replaces_edit: TextEdit,
    pub vocab: VocabStore,
    pub privacy: PrivacyPolicy,
    pub observing_flag: Arc<AtomicBool>,
    pub shared_policy: Arc<Mutex<PrivacyPolicy>>,
    pub active_agent: Option<String>,
    pub active_context: Option<ChatContext>,
    pub observed_target: Option<ObservedTarget>,
    pub last_focused: Option<FocusedDraft>,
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
    pub action_menu_open: bool,
    pub action_menu_selected: usize,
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
    pub tab_global_supported: bool,
    pub active_shortcut_plan: ActiveShortcutPlan,
    pub registered_shortcuts: Vec<ShortcutId>,
    pub headless_scene: Option<String>,
}

fn dismissal_key(sug: &Suggestion) -> (String, String) {
    (
        sug.vague_phrase.trim().to_lowercase(),
        sug.suggested_term.trim().to_lowercase(),
    )
}

impl AppState {
    pub fn new(mode: SurfaceMode) -> Self {
        Self::new_with_settings(
            mode,
            VocabStore::load_default(),
            SettingsStore::load_default(),
            Arc::new(OsPlatformBackend),
            AiSuggestionEngine::default(),
        )
    }

    /// Construct an isolated AppState for tests (in-memory vocab & settings, fake platform, fake AI CLI).
    pub fn new_with_deps(
        mode: SurfaceMode,
        vocab: VocabStore,
        platform: Arc<dyn PlatformBackend>,
        ai_engine: AiSuggestionEngine,
    ) -> Self {
        Self::new_with_settings(
            mode,
            vocab,
            SettingsStore::in_memory(),
            platform,
            ai_engine,
        )
    }

    pub fn new_with_settings(
        mode: SurfaceMode,
        vocab: VocabStore,
        settings_store: SettingsStore,
        platform: Arc<dyn PlatformBackend>,
        ai_engine: AiSuggestionEngine,
    ) -> Self {
        let agent_statuses = detect_all_status(false);
        let live_ipc = LiveContextStore::new();
        let privacy = PrivacyPolicy::from_settings(&settings_store.settings);
        let observing_flag = Arc::new(AtomicBool::new(privacy.observing));
        let shared_policy = Arc::new(Mutex::new(privacy.clone()));
        let ai_enabled = settings_store.settings.ai_enabled;
        let main_view = match mode {
            SurfaceMode::SettingsWindow => MainView::Settings,
            _ => MainView::Vocabulary,
        };
        let mut s = Self {
            mode,
            main_view,
            active_tab: ActiveTab::Vocabulary,
            settings_section: SettingsSection::Agents,
            settings_history: vec![SettingsSection::Agents],
            settings_history_index: 0,
            settings_store,
            search_edit: TextEdit::new(""),
            composer_edit: TextEdit::new(""),
            selected_vocab_index: 2, // "implicit invariants" by default in demo
            vocab_actions_open: false,
            show_vocab_form: false,
            editing_term_id: None,
            vocab_term_edit: TextEdit::new(""),
            vocab_meaning_edit: TextEdit::new(""),
            vocab_replaces_edit: TextEdit::new(""),
            vocab,
            privacy,
            observing_flag,
            shared_policy,
            active_agent: None,
            active_context: None,
            observed_target: None,
            last_focused: None,
            last_anchor: None,
            draft: String::new(),
            analysis: Analysis::default(),
            ai_enabled,
            ai_loading: false,
            ai_suggestions: Vec::new(),
            ai_engine,
            pending_ai: Arc::new(Mutex::new(None)),
            dismissed_pairs: HashSet::new(),
            selected_suggestion: 0,
            action_menu_open: false,
            action_menu_selected: 0,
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
            tab_global_supported: true,
            active_shortcut_plan: ActiveShortcutPlan::empty(),
            registered_shortcuts: Vec::new(),
            headless_scene: None,
        };
        s.reanalyze();
        s
    }

    // -----------------------------------------------------------------------
    // Demo / Headless Verification Scenes (matching the 4 approved mockups)
    // -----------------------------------------------------------------------

    pub fn load_demo_ghost_inline_scene(&mut self) {
        self.mode = SurfaceMode::FloatingOverlay;
        self.headless_scene = Some("ghost-inline".to_string());
        self.active_agent = Some("Cursor".to_string());
        self.draft = "Before refactoring checkout.ts,
audit it for hidden assumptions".to_string();
        let focused = FocusedDraft {
            app_name: "Cursor".to_string(),
            agent_id: "cursor".to_string(),
            window_title: "hacx-billing — Cursor".to_string(),
            text: self.draft.clone(),
            anchor: Some(ScreenRect {
                x: 420.0,
                y: 520.0,
                width: 440.0,
                height: 96.0,
            }),
            caret_bounds: Some(ScreenRect {
                x: 680.0,
                y: 564.0,
                width: 2.0,
                height: 20.0,
            }),
            can_replace_in_place: true,
        };
        self.observed_target = Some(ObservedTarget::from_focused(&focused));
        self.last_anchor = focused.anchor.clone();
        self.last_focused = Some(focused);
        self.action_menu_open = false;
        self.reanalyze();
    }

    pub fn load_demo_fallback_strip_scene(&mut self) {
        self.mode = SurfaceMode::FloatingOverlay;
        self.headless_scene = Some("fallback-strip".to_string());
        self.active_agent = Some("ghostty".to_string());
        self.active_context = Some(ChatContext {
            agent: "codex".to_string(),
            session_id: Some("ses_demo".to_string()),
            project_cwd: Some("~/Projects/renderer".to_string()),
            source: "hook-ipc".to_string(),
            turns: vec![ChatTurn {
                role: "user".to_string(),
                text: "Profile the lighting pass in src/render/pipeline.rs".to_string(),
            }],
        });
        self.draft =
            "Switch the indoor atrium pass to probe-based realistic bounced lighting and keep it under 2 ms."
                .to_string();
        let focused = FocusedDraft {
            app_name: "ghostty".to_string(),
            agent_id: "codex".to_string(),
            window_title: "codex — ~/Projects/renderer".to_string(),
            text: self.draft.clone(),
            anchor: None,
            caret_bounds: None,
            can_replace_in_place: false,
        };
        self.observed_target = Some(ObservedTarget::from_focused(&focused));
        self.last_focused = Some(focused);
        self.action_menu_open = true;
        self.action_menu_selected = 0;
        self.reanalyze();
        let phrase = "realistic bounced lighting";
        let start = self.draft.find(phrase).unwrap_or(0);
        self.ai_suggestions = vec![Suggestion {
            id: "ai:0:global-illumination".to_string(),
            vague_phrase: phrase.to_string(),
            suggested_term: "global illumination".to_string(),
            reason: "Indirect light bouncing between surfaces; proposed from this session's shader context.".to_string(),
            meaning: "Indirect light bouncing between surfaces for realistic scene lighting."
                .to_string(),
            start,
            end: start + phrase.len(),
            is_new_term: true,
            source: SuggestionSource::Ai,
        }];
    }

    pub fn load_demo_overlay_scene(&mut self) {
        self.load_demo_fallback_strip_scene();
    }

    pub fn load_demo_vocab_scene(&mut self) {
        self.mode = SurfaceMode::MainWindow;
        self.main_view = MainView::Vocabulary;
        self.headless_scene = Some("vocab".to_string());
        self.search_edit = TextEdit::new("");
        self.show_vocab_form = false;
        self.vocab_actions_open = false;
        // Select "implicit invariants" to match 03-vocab-launcher.png
        let terms = self.filtered_vocab_terms();
        self.selected_vocab_index = terms
            .iter()
            .position(|t| t.term == "implicit invariants")
            .unwrap_or(0);
    }

    pub fn load_demo_settings_scene(&mut self) {
        self.mode = SurfaceMode::SettingsWindow;
        self.main_view = MainView::Settings;
        self.settings_section = SettingsSection::Agents;
        self.headless_scene = Some("settings".to_string());
    }

    // -----------------------------------------------------------------------
    // Settings & Navigation Mutations (all persisted to settings.json)
    // -----------------------------------------------------------------------

    fn persist_settings(&mut self) {
        self.privacy = PrivacyPolicy::from_settings(&self.settings_store.settings);
        self.observing_flag
            .store(self.privacy.observing, Ordering::Release);
        if let Ok(mut g) = self.shared_policy.lock() {
            *g = self.privacy.clone();
        }
        if let Err(err) = self.settings_store.save() {
            self.status_toast = Some(format!("Could not save settings: {err}"));
        }
    }

    pub fn open_main_view(&mut self, view: MainView) {
        self.main_view = view;
    }

    pub fn select_settings_section(&mut self, section: SettingsSection) {
        if self.settings_section == section {
            return;
        }
        self.settings_section = section;
        self.settings_history
            .truncate(self.settings_history_index + 1);
        self.settings_history.push(section);
        self.settings_history_index = self.settings_history.len() - 1;
    }

    pub fn settings_nav_back(&mut self) {
        if self.settings_history_index > 0 {
            self.settings_history_index -= 1;
            self.settings_section = self.settings_history[self.settings_history_index];
        }
    }

    pub fn settings_nav_forward(&mut self) {
        if self.settings_history_index + 1 < self.settings_history.len() {
            self.settings_history_index += 1;
            self.settings_section = self.settings_history[self.settings_history_index];
        }
    }

    pub fn set_observing(&mut self, observing: bool) {
        self.settings_store.settings.observing = observing;
        self.persist_settings();
        if !observing {
            self.ai_engine.cancel_pending();
            self.ai_loading = false;
            self.observed_target = None;
            self.action_menu_open = false;
            self.status_toast = Some("Observation paused.".to_string());
        } else {
            self.status_toast = Some("Observation resumed.".to_string());
        }
        self.sync_overlay_visibility_and_shortcuts();
    }

    pub fn toggle_observing(&mut self) {
        self.set_observing(!self.settings_store.settings.observing);
    }

    pub fn toggle_agent_enabled(&mut self, agent_id: &str) {
        let next = !self.settings_store.settings.is_agent_enabled(agent_id);
        self.settings_store.settings.set_agent_enabled(agent_id, next);
        self.persist_settings();
    }

    pub fn cycle_accept_shortcut(&mut self) {
        self.settings_store.settings.shortcuts.accept =
            self.settings_store.settings.shortcuts.accept.next();
        self.persist_settings();
        if self.overlay_visible {
            self.unregister_overlay_shortcuts();
            self.register_overlay_shortcuts();
        }
    }

    pub fn toggle_chat_context(&mut self) {
        self.settings_store.settings.chat_context_enabled =
            !self.settings_store.settings.chat_context_enabled;
        if !self.settings_store.settings.chat_context_enabled {
            self.active_context = None;
        }
        self.persist_settings();
    }

    pub fn cycle_ghost_mode(&mut self) {
        self.settings_store.settings.ghost_mode = self.settings_store.settings.ghost_mode.next();
        self.persist_settings();
    }

    pub fn cycle_debounce(&mut self) {
        self.settings_store.settings.cycle_debounce();
        self.persist_settings();
    }

    pub fn toggle_show_tab_keycap(&mut self) {
        self.settings_store.settings.show_tab_keycap =
            !self.settings_store.settings.show_tab_keycap;
        self.persist_settings();
    }

    pub fn toggle_escape_dismisses(&mut self) {
        self.settings_store.settings.shortcuts.escape_dismisses =
            !self.settings_store.settings.shortcuts.escape_dismisses;
        self.persist_settings();
        if self.overlay_visible {
            self.unregister_overlay_shortcuts();
            self.register_overlay_shortcuts();
        }
    }

    pub fn toggle_include_terminals(&mut self) {
        self.settings_store.settings.include_terminals =
            !self.settings_store.settings.include_terminals;
        self.persist_settings();
    }

    pub fn toggle_ai(&mut self) {
        self.ai_enabled = !self.ai_enabled;
        self.settings_store.settings.ai_enabled = self.ai_enabled;
        self.persist_settings();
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

    pub fn cycle_ai_provider(&mut self) {
        let mut options = vec!["auto".to_string()];
        for cli in crate::analyzer::ai::detect_agent_clis() {
            if !options.contains(&cli.id) {
                options.push(cli.id);
            }
        }
        let idx = options
            .iter()
            .position(|o| o == &self.settings_store.settings.ai_provider)
            .unwrap_or(0);
        let next = options[(idx + 1) % options.len()].clone();
        self.settings_store.settings.ai_provider = next;
        self.persist_settings();
    }

    pub fn toggle_action_menu(&mut self) {
        self.action_menu_open = !self.action_menu_open;
        self.action_menu_selected = 0;
    }

    pub fn effective_overlay_mode(&self) -> OverlayDisplayMode {
        select_overlay_mode(
            self.last_focused.as_ref(),
            self.settings_store.settings.ghost_mode,
        )
    }

    pub fn effective_accept_accelerator(&self) -> &'static str {
        match self.settings_store.settings.shortcuts.accept {
            AcceptShortcut::Tab if self.tab_global_supported => "tab",
            _ => AcceptShortcut::fallback_accelerator(),
        }
    }

    pub fn effective_accept_keycap(&self) -> &'static str {
        match self.settings_store.settings.shortcuts.accept {
            AcceptShortcut::Tab if self.tab_global_supported => "Tab",
            _ => AcceptShortcut::CtrlAltEnter.label(),
        }
    }

    // -----------------------------------------------------------------------
    // Analysis, AI, and Live Observation Pipeline
    // -----------------------------------------------------------------------

    pub fn reanalyze(&mut self) {
        let ctx = self
            .settings_store
            .settings
            .chat_context_enabled
            .then_some(self.active_context.as_ref())
            .flatten();
        self.analysis = analyze_offline(&self.draft, self.vocab.terms(), ctx);
        self.selected_suggestion = 0;
    }

    pub fn trigger_ai_if_eligible(&mut self) {
        self.ai_suggestions.clear();
        self.ai_engine.cancel_pending();
        if !self.ai_enabled || self.draft.trim().len() < 12 {
            self.ai_loading = false;
            return;
        }
        self.ai_loading = true;
        let draft_snap = self.draft.clone();
        let ctx_snap = if self.settings_store.settings.chat_context_enabled {
            self.active_context.clone()
        } else {
            None
        };
        let vocab_snap = self.vocab.terms().to_vec();
        let preferred_agent = if self.settings_store.settings.ai_provider != "auto" {
            Some(self.settings_store.settings.ai_provider.clone())
        } else {
            self.observed_target
                .as_ref()
                .map(|t| t.agent_id.clone())
                .or_else(|| self.active_context.as_ref().map(|c| c.agent.clone()))
        };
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

    pub fn apply_observed_snapshot(&mut self, snap: ObservedSnapshot) -> bool {
        if !self.privacy.observing {
            self.observed_target = None;
            self.last_focused = None;
            self.sync_overlay_visibility_and_shortcuts();
            return false;
        }

        match snap.focused {
            Some(focused) => {
                let app_changed = self.observed_target.as_ref().is_some_and(|prev| {
                    prev.app_name != focused.app_name || prev.agent_id != focused.agent_id
                });
                let draft_changed = focused.text != self.draft
                    || self.observed_target.is_none()
                    || app_changed;

                if app_changed || focused.text.trim().is_empty() {
                    self.dismissed_pairs.clear();
                    self.action_menu_open = false;
                }

                self.active_agent = Some(focused.app_name.clone());
                self.last_anchor = focused.anchor.clone();
                self.observed_target = Some(ObservedTarget::from_focused(&focused));
                self.last_focused = Some(focused.clone());
                if self.settings_store.settings.chat_context_enabled && snap.context.is_some() {
                    self.active_context = snap.context;
                }

                if draft_changed {
                    self.draft = focused.text;
                    self.composer_edit = TextEdit::new(&self.draft);
                    self.reanalyze();
                    self.trigger_ai_if_eligible();
                }
                self.sync_overlay_visibility_and_shortcuts();
                draft_changed
            }
            None => {
                let had_target = self.observed_target.is_some();
                self.observed_target = None;
                self.last_focused = None;
                self.action_menu_open = false;
                self.sync_overlay_visibility_and_shortcuts();
                had_target
            }
        }
    }

    pub fn drain_pending_ai(&mut self) -> bool {
        let item = self
            .pending_ai
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let Some((req_gen, for_draft, result)) = item else {
            return false;
        };
        if req_gen != self.ai_engine.current_generation() || for_draft != self.draft {
            return false;
        }
        self.ai_loading = false;
        match result {
            Ok(sugs) => {
                self.ai_suggestions = sugs;
            }
            Err(_) => {
                self.ai_suggestions.clear();
            }
        }
        self.sync_overlay_visibility_and_shortcuts();
        true
    }

    pub fn visible_suggestions(&self) -> Vec<Suggestion> {
        let mut all: Vec<Suggestion> = self
            .analysis
            .suggestions
            .iter()
            .chain(self.ai_suggestions.iter())
            .filter(|sug| !self.dismissed_pairs.contains(&dismissal_key(sug)))
            .cloned()
            .collect();
        let mut seen = HashSet::new();
        all.retain(|s| seen.insert(s.suggested_term.to_lowercase()));
        all
    }

    pub fn active_suggestion(&self) -> Option<Suggestion> {
        let visible = self.visible_suggestions();
        visible
            .get(self.selected_suggestion)
            .or_else(|| visible.first())
            .cloned()
    }

    pub fn accept_top(&mut self) {
        if let Some(top) = self.active_suggestion() {
            self.accept_suggestion(&top.id);
        }
    }

    pub fn accept_suggestion(&mut self, id: &str) {
        self.accept_suggestion_with_mode(id, false);
    }

    pub fn accept_suggestion_in_composer(&mut self, id: &str) {
        self.accept_suggestion_with_mode(id, true);
    }

    pub fn accept_suggestion_from(&mut self, id: &str, composer_only: bool) {
        self.accept_suggestion_with_mode(id, composer_only);
    }

    fn accept_suggestion_with_mode(&mut self, id: &str, composer_only: bool) {
        let Some(sug) = self
            .visible_suggestions()
            .into_iter()
            .find(|s| s.id == id)
        else {
            return;
        };
        let rewritten = apply_suggestion_in_place(&self.draft, &sug);

        if !composer_only {
            let Some(ref target) = self.observed_target else {
                self.status_toast = Some(
                    "No focused coding-agent input to write to; copied rewritten prompt."
                        .to_string(),
                );
                let _ = crate::platform::write_clipboard_text(&rewritten);
                return;
            };
            match self
                .platform
                .apply_text_in_place_verified(&self.privacy, target, &rewritten)
            {
                Ok(()) => {
                    self.observed_target = Some(ObservedTarget {
                        expected_draft: rewritten.clone(),
                        ..target.clone()
                    });
                }
                Err(err) => {
                    self.status_toast = Some(err);
                    return;
                }
            }
        }

        self.draft = rewritten.clone();
        self.composer_edit = TextEdit::new(&rewritten);
        self.action_menu_open = false;
        self.vocab.record_accepted();
        self.status_toast = Some(format!(
            "Replaced '{}' -> '{}'",
            sug.vague_phrase, sug.suggested_term
        ));
        self.reanalyze();
        self.ai_suggestions.retain(|s| s.id != sug.id);
        self.sync_overlay_visibility_and_shortcuts();
    }

    pub fn dismiss_top(&mut self) {
        if let Some(top) = self.active_suggestion() {
            self.dismiss_suggestion(&top.id);
        }
    }

    pub fn dismiss_suggestion(&mut self, id: &str) {
        if let Some(sug) = self
            .visible_suggestions()
            .into_iter()
            .find(|s| s.id == id)
        {
            self.dismissed_pairs.insert(dismissal_key(&sug));
            self.action_menu_open = false;
            self.sync_overlay_visibility_and_shortcuts();
        }
    }

    pub fn add_top_to_vocab(&mut self) {
        if let Some(sug) = self
            .visible_suggestions()
            .into_iter()
            .find(|s| s.is_new_term)
        {
            self.add_suggestion_to_vocab(&sug);
        }
    }

    pub fn add_suggested_term_to_vocab(&mut self, sug: &Suggestion) {
        self.add_suggestion_to_vocab(sug);
    }

    pub fn add_suggestion_to_vocab(&mut self, sug: &Suggestion) {
        let term = Term {
            id: slugify(&sug.suggested_term),
            term: sug.suggested_term.clone(),
            category: Category::Custom,
            source: "ai-discovered".to_string(),
            meaning: if sug.meaning.is_empty() {
                sug.reason.clone()
            } else {
                sug.meaning.clone()
            },
            replaces: vec![sug.vague_phrase.clone()],
            example_before: self.draft.clone(),
            example_after: apply_suggestion_in_place(&self.draft, sug),
            builtin: false,
        };
        match self.vocab.add_or_update(term) {
            Ok(()) => {
                for s in &mut self.ai_suggestions {
                    if s.suggested_term.eq_ignore_ascii_case(&sug.suggested_term) {
                        s.is_new_term = false;
                    }
                }
                self.status_toast = Some(format!("Added '{}' to vocabulary.", sug.suggested_term));
            }
            Err(e) => self.status_toast = Some(format!("Could not save term: {e}")),
        }
    }

    // -----------------------------------------------------------------------
    // Vocabulary Launcher Actions
    // -----------------------------------------------------------------------

    pub fn filtered_vocab_terms(&self) -> Vec<Term> {
        let q = self.search_edit.text.trim().to_lowercase();
        self.vocab
            .terms()
            .iter()
            .filter(|t| {
                if q.is_empty() {
                    return true;
                }
                t.term.to_lowercase().contains(&q)
                    || t.meaning.to_lowercase().contains(&q)
                    || t.category.label().to_lowercase().contains(&q)
                    || t.replaces.iter().any(|r| r.to_lowercase().contains(&q))
            })
            .cloned()
            .collect()
    }

    pub fn copy_term_to_clipboard(&mut self, term: &str) {
        match crate::platform::write_clipboard_text(term) {
            Ok(()) => self.status_toast = Some(format!("Copied '{term}' to clipboard.")),
            Err(e) => self.status_toast = Some(format!("Copy failed: {e}")),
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
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let id = self
            .editing_term_id
            .clone()
            .unwrap_or_else(|| slugify(&term_name));
        let entry = Term {
            id,
            term: term_name.clone(),
            category: Category::Custom,
            source: "user".to_string(),
            meaning,
            replaces,
            example_before: String::new(),
            example_after: String::new(),
            builtin: false,
        };
        match self.vocab.add_or_update(entry) {
            Ok(()) => {
                self.show_vocab_form = false;
                self.editing_term_id = None;
                self.status_toast = Some(format!("Saved '{term_name}'."));
                self.reanalyze();
            }
            Err(e) => self.status_toast = Some(format!("Save failed: {e}")),
        }
    }

    pub fn delete_vocab_term(&mut self, id: &str) {
        match self.vocab.remove(id) {
            Ok(true) => {
                self.status_toast = Some("Removed custom term.".to_string());
                self.reanalyze();
            }
            Ok(false) => self.status_toast = Some("Built-in terms cannot be deleted.".to_string()),
            Err(e) => self.status_toast = Some(format!("Delete failed: {e}")),
        }
    }

    pub fn handle_control_command(&mut self, cmd: ControlCommand) {
        match cmd {
            ControlCommand::AcceptTop => self.accept_top(),
            ControlCommand::DismissTop => self.dismiss_top(),
            ControlCommand::AddTopToVocab => self.add_top_to_vocab(),
            ControlCommand::TogglePause => self.toggle_observing(),
            ControlCommand::ToggleActionMenu => self.toggle_action_menu(),
        }
    }

    // -----------------------------------------------------------------------
    // Overlay Visibility, Placement, and Dynamic Shortcut Gating
    // -----------------------------------------------------------------------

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
            self.action_menu_open = false;
            self.unregister_overlay_shortcuts();
        }
    }

    fn position_overlay(&self) {
        let pos = match self.effective_overlay_mode() {
            OverlayDisplayMode::InlineGhost(rect) => {
                Some((rect.x.max(0.0) as i32, (rect.y - 6.0).max(0.0) as i32))
            }
            OverlayDisplayMode::FallbackStrip => self.last_anchor.as_ref().and_then(|r| {
                if r.is_valid() {
                    let x = r.x.max(16.0) as i32;
                    let y = (r.y - tokens::STRIP_H - tokens::STRIP_GAP).max(16.0) as i32;
                    Some((x, y))
                } else {
                    None
                }
            }),
        };
        let corner = OverlayPlacement::Edge {
            edge: ScreenEdge::Bottom,
            margin: 24.0,
            align: Align::Center,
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
            self.active_shortcut_plan = ActiveShortcutPlan::for_state(
                true,
                &self.settings_store.settings,
                self.tab_global_supported,
            );
            return;
        }
        let Some(ref ah) = self.app_handle else {
            self.active_shortcut_plan = ActiveShortcutPlan::for_state(
                true,
                &self.settings_store.settings,
                self.tab_global_supported,
            );
            return;
        };

        // 1. Accept: try Tab when configured; fall back cleanly to Ctrl+Alt+Enter if global Tab fails.
        let mut accept_bound = false;
        if self.settings_store.settings.shortcuts.accept == AcceptShortcut::Tab
            && let Ok(tab_sc) = "tab".parse::<Shortcut>()
            && let Ok(id) = ah.register_shortcut(tab_sc, |s: &mut AppState, _tx: &mut Tx| {
                if s.overlay_visible {
                    s.accept_top();
                }
            })
        {
            self.registered_shortcuts.push(id);
            self.tab_global_supported = true;
            accept_bound = true;
        }
        if !accept_bound {
            if self.settings_store.settings.shortcuts.accept == AcceptShortcut::Tab {
                self.tab_global_supported = false;
            }
            if let Ok(fb_sc) = AcceptShortcut::fallback_accelerator().parse::<Shortcut>()
                && let Ok(id) = ah.register_shortcut(fb_sc, |s: &mut AppState, _tx: &mut Tx| {
                    if s.overlay_visible {
                        s.accept_top();
                    }
                })
            {
                self.registered_shortcuts.push(id);
            }
        }

        // 2. Action menu (Ctrl+Alt+K)
        if let Ok(sc) = self
            .settings_store
            .settings
            .shortcuts
            .action_menu
            .parse::<Shortcut>()
            && let Ok(id) = ah.register_shortcut(sc, |s: &mut AppState, _tx: &mut Tx| {
                if s.overlay_visible {
                    s.toggle_action_menu();
                }
            })
        {
            self.registered_shortcuts.push(id);
        }

        // 3. Add to vocab (Ctrl+Alt+A)
        if let Ok(sc) = self
            .settings_store
            .settings
            .shortcuts
            .add_to_vocab
            .parse::<Shortcut>()
            && let Ok(id) = ah.register_shortcut(sc, |s: &mut AppState, _tx: &mut Tx| {
                if s.overlay_visible {
                    s.add_top_to_vocab();
                }
            })
        {
            self.registered_shortcuts.push(id);
        }

        // 4. Dismiss (Ctrl+Alt+Backspace)
        if let Ok(sc) = self
            .settings_store
            .settings
            .shortcuts
            .dismiss
            .parse::<Shortcut>()
            && let Ok(id) = ah.register_shortcut(sc, |s: &mut AppState, _tx: &mut Tx| {
                if s.overlay_visible {
                    s.dismiss_top();
                }
            })
        {
            self.registered_shortcuts.push(id);
        }

        // 5. Optional Esc dismiss while visible (best-effort; unregistered immediately on hide)
        if self.settings_store.settings.shortcuts.escape_dismisses
            && let Ok(esc_sc) = "escape".parse::<Shortcut>()
            && let Ok(id) = ah.register_shortcut(esc_sc, |s: &mut AppState, _tx: &mut Tx| {
                if s.overlay_visible {
                    s.dismiss_top();
                }
            })
        {
            self.registered_shortcuts.push(id);
        }

        self.active_shortcut_plan = ActiveShortcutPlan::for_state(
            true,
            &self.settings_store.settings,
            self.tab_global_supported,
        );
    }

    fn unregister_overlay_shortcuts(&mut self) {
        if let Some(ref ah) = self.app_handle {
            for id in self.registered_shortcuts.drain(..) {
                let _ = ah.unregister_shortcut(id);
            }
        } else {
            self.registered_shortcuts.clear();
        }
        self.active_shortcut_plan = ActiveShortcutPlan::empty();
    }
}

fn is_headless_invocation() -> bool {
    std::env::args().any(|a| a == "--snap" || a == "--scene" || a == "--tree")
}

/// Root view dispatcher used by main window and headless `--snap` scenes.
pub fn view_root(s: &AppState, cx: &mut Cx<AppState>) -> El {
    match s.headless_scene.as_deref() {
        Some("ghost-inline") => overlay::view_ghost_inline_scene(s),
        Some("fallback-strip") | Some("overlay") => overlay::view_fallback_strip_scene(s),
        Some("settings") => settings_window::view_settings_window(s),
        Some("vocab") => vocab_window::view_vocab_launcher(s),
        _ => match s.mode {
            SurfaceMode::FloatingOverlay => overlay::view_overlay(s, cx),
            SurfaceMode::SettingsWindow => settings_window::view_settings_window(s),
            SurfaceMode::MainWindow => match s.main_view {
                MainView::Vocabulary => vocab_window::view_vocab_launcher(s),
                MainView::Settings => settings_window::view_settings_window(s),
            },
        },
    }
}

fn setup_background_observers(s: &mut AppState, waker: rune::Waker) {
    if is_headless_invocation() {
        return;
    }
    s.waker = Some(waker.clone());
    let live_ipc = s.live_ipc.clone();
    let pending_cmds = Arc::clone(&s.pending_commands);
    let waker_hook = waker.clone();
    let waker_cmd = waker.clone();
    ipc::start_listener_with_callbacks(
        live_ipc.clone(),
        Arc::new(move || waker_hook()),
        Arc::new(move |cmd| {
            let mut g = pending_cmds.lock().unwrap_or_else(|e| e.into_inner());
            g.push(cmd);
            drop(g);
            waker_cmd();
        }),
    );

    spawn_observer_thread(
        Arc::clone(&s.observing_flag),
        Arc::clone(&s.shared_policy),
        Arc::clone(&s.platform),
        live_ipc,
        Arc::clone(&s.shared_observation),
        waker,
    );
}

/// Launch the native Rune desktop application (or headless `--snap` renderer).
pub fn launch_app(overlay_only: bool, composer_prefill: Option<String>) {
    let mode = if overlay_only {
        SurfaceMode::FloatingOverlay
    } else {
        SurfaceMode::MainWindow
    };
    run_app_with_prefill(mode, composer_prefill);
}

/// Launch the native Rune desktop application in a specific surface mode.
pub fn run_app(mode: SurfaceMode) {
    run_app_with_prefill(mode, None);
}

fn run_app_with_prefill(mode: SurfaceMode, prefill: Option<String>) {
    if is_headless_invocation() {
        rune::run(AppSpec::<AppState> {
            scenes: &[
                ("ghost-inline", AppState::load_demo_ghost_inline_scene),
                ("fallback-strip", AppState::load_demo_fallback_strip_scene),
                ("overlay", AppState::load_demo_fallback_strip_scene),
                ("vocab", AppState::load_demo_vocab_scene),
                ("settings", AppState::load_demo_settings_scene),
            ],
            ..AppSpec::new(
                "megacook",
                (tokens::LAUNCHER_W, tokens::LAUNCHER_H),
                || {
                    let mut st = AppState::new_with_deps(
                        SurfaceMode::MainWindow,
                        VocabStore::in_memory(),
                        Arc::new(OsPlatformBackend),
                        AiSuggestionEngine::default(),
                    );
                    st.load_demo_vocab_scene();
                    st
                },
                view_root,
            )
        });
        return;
    }

    // Keep layer-shell overlay defaults available for Wayland compositors.
    let _layer_shell_defaults = default_layer_shell_overlay_options();

    if mode == SurfaceMode::FloatingOverlay {
        let spec = AppSpec {
            setup: Some(setup_background_observers),
            poll: Some(poll_updates),
            ..AppSpec::new(
                "megacook",
                (tokens::STRIP_W, 260.0),
                || unreachable!(),
                overlay::view_overlay,
            )
        };
        let app = App::new(spec).keep_running();
        let handle = app.handle();
        let app = app.init(move || {
            let mut st = AppState::new(SurfaceMode::FloatingOverlay);
            st.app_handle = Some(handle.clone());
            if let Some(ref pre) = prefill {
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

    let (win_w, win_h) = match mode {
        SurfaceMode::SettingsWindow => (tokens::SETTINGS_W, tokens::SETTINGS_H),
        _ => (tokens::LAUNCHER_W, tokens::LAUNCHER_H),
    };

    let main_spec = AppSpec {
        setup: Some(setup_background_observers),
        poll: Some(poll_updates),
        ..AppSpec::new(
            "megacook",
            (win_w, win_h),
            || unreachable!(),
            view_root,
        )
    };
    let app = App::new(main_spec).keep_running();
    let app_handle = app.handle();
    let overlay_spec = SharedWindowSpec::new(
        "megacook-overlay",
        "megacook overlay",
        (tokens::STRIP_W, 260.0),
        overlay::view_overlay,
    )
    .options(overlay_window_options())
    .keep_running();
    let overlay_handle = app_handle.open_shared_window(overlay_spec);

    let app = app.init(move || {
        let mut st = AppState::new(mode);
        st.app_handle = Some(app_handle.clone());
        st.overlay_handle = Some(overlay_handle.clone());
        if let Some(ref pre) = prefill {
            st.draft = pre.clone();
            st.composer_edit = TextEdit::new(pre);
            st.reanalyze();
        }
        st
    });

    rune::run_windows(move |_displays| vec![WindowSpec::from_app("megacook", app)]);
}

/// Native click-through, non-focus-stealing overlay options (uses `zwlr_layer_shell_v1` on Wayland,
/// override-redirect on X11, non-activating `NSPanel` on macOS, `WS_EX_NOACTIVATE | WS_EX_TRANSPARENT`
/// on Windows).
pub fn default_layer_shell_overlay_options() -> OverlayOptions {
    OverlayOptions {
        level: OverlayLevel::default(),
        keys: KeyPolicy::None,
        input: OverlayInput::None,
        ..OverlayOptions::default()
    }
}

fn spawn_observer_thread(
    observing_flag: Arc<AtomicBool>,
    shared_policy: Arc<Mutex<PrivacyPolicy>>,
    platform: Arc<dyn PlatformBackend>,
    live_ipc: LiveContextStore,
    shared_obs: Arc<Mutex<Option<ObservedSnapshot>>>,
    waker: rune::Waker,
) {
    std::thread::spawn(move || {
        let mut last_state: Option<(String, String, String)> = None;
        loop {
            std::thread::sleep(Duration::from_millis(250));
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

            let policy = shared_policy
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            let focused = platform.read_focused_draft(&policy);
            let sig = focused
                .as_ref()
                .map(|f| (f.agent_id.clone(), f.app_name.clone(), f.text.clone()));

            if sig != last_state {
                last_state = sig;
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

    let cmds: Vec<ControlCommand> = {
        let mut g = s.pending_commands.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *g)
    };
    for cmd in cmds {
        s.handle_control_command(cmd);
        dirty = true;
    }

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
        let mut state = AppState::new_with_deps(
            SurfaceMode::MainWindow,
            VocabStore::in_memory(),
            Arc::new(OsPlatformBackend),
            AiSuggestionEngine::default(),
        );
        state.load_demo_vocab_scene();
        let mut rt = Runtime::new(state, view_root, (tokens::LAUNCHER_W, tokens::LAUNCHER_H), env);
        rt.frame(0.0);

        rt.state.load_demo_settings_scene();
        rt.frame(0.016);

        rt.state.load_demo_ghost_inline_scene();
        rt.frame(0.032);

        rt.state.load_demo_fallback_strip_scene();
        rt.frame(0.048);

        let top_id = rt.state.visible_suggestions()[0].id.clone();
        rt.state.accept_suggestion_in_composer(&top_id);
        rt.frame(0.064);
        assert!(rt.state.draft.contains("global illumination"));
    }

    #[test]
    fn shortcut_gating_binds_tab_only_when_visible_and_falls_back_cleanly() {
        let settings = AppSettings::default();

        let hidden = ActiveShortcutPlan::for_state(false, &settings, true);
        assert_eq!(hidden, ActiveShortcutPlan::empty());

        let visible_tab = ActiveShortcutPlan::for_state(true, &settings, true);
        assert_eq!(visible_tab.accept.as_deref(), Some("tab"));
        assert!(visible_tab.action_menu.as_deref().unwrap().ends_with("+k"));
        assert!(visible_tab.add_to_vocab.as_deref().unwrap().ends_with("+a"));
        assert!(visible_tab.dismiss.as_deref().unwrap().ends_with("+backspace"));
        assert_eq!(visible_tab.escape_dismiss.as_deref(), Some("escape"));

        let visible_fallback = ActiveShortcutPlan::for_state(true, &settings, false);
        assert_eq!(
            visible_fallback.accept.as_deref(),
            Some(AcceptShortcut::fallback_accelerator())
        );
    }
}
