//! End-to-end integration tests exercising the live megacook pipeline
//! with a fake PlatformBackend, a fake AI CLI runner, and isolated in-memory vocab/temp dirs.

use megacook::adapters::{self, hook::parse_hook_payload};
use megacook::analyzer::ai::AiSuggestionEngine;
use megacook::analyzer::{Suggestion, SuggestionSource};
use megacook::context::{LiveContextStore, resolve_active_context};
use megacook::platform::{FocusedDraft, ObservedTarget, PlatformBackend, PrivacyPolicy, ScreenRect};
use megacook::ui::{AppState, ObservedSnapshot, SurfaceMode};
use megacook::vocab::VocabStore;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct FakePlatform {
    focused: Mutex<Option<FocusedDraft>>,
    applied: Mutex<Vec<String>>,
    read_count: AtomicUsize,
}

impl FakePlatform {
    fn new(initial: Option<FocusedDraft>) -> Self {
        Self {
            focused: Mutex::new(initial),
            applied: Mutex::new(Vec::new()),
            read_count: AtomicUsize::new(0),
        }
    }

    fn set_focused(&self, next: Option<FocusedDraft>) {
        *self.focused.lock().unwrap() = next;
    }

    fn applied_writes(&self) -> Vec<String> {
        self.applied.lock().unwrap().clone()
    }
}

impl PlatformBackend for FakePlatform {
    fn read_focused_draft(&self, policy: &PrivacyPolicy) -> Option<FocusedDraft> {
        self.read_count.fetch_add(1, Ordering::SeqCst);
        if !policy.observing {
            return None;
        }
        let f = self.focused.lock().unwrap().clone()?;
        policy.match_allowed_agent(&f.app_name, &f.window_title)?;
        Some(f)
    }

    fn apply_text_in_place_verified(
        &self,
        policy: &PrivacyPolicy,
        target: &ObservedTarget,
        new_text: &str,
    ) -> Result<(), String> {
        let current = self
            .read_focused_draft(policy)
            .ok_or_else(|| "No allowlisted input focused".to_string())?;
        if !target.matches(&current) {
            return Err("Target app or draft changed; refused write".to_string());
        }
        self.applied.lock().unwrap().push(new_text.to_string());
        if let Some(ref mut f) = *self.focused.lock().unwrap() {
            f.text = new_text.to_string();
        }
        Ok(())
    }
}

fn make_focused(app: &str, agent: &str, text: &str) -> FocusedDraft {
    FocusedDraft {
        app_name: app.to_string(),
        agent_id: agent.to_string(),
        window_title: format!("hacx - {app}"),
        text: text.to_string(),
        anchor: Some(ScreenRect {
            x: 100.0,
            y: 420.0,
            width: 500.0,
            height: 60.0,
        }),
        caret_bounds: None,
        caret_offset: Some(text.chars().count()),
        can_replace_in_place: true,
    }
}

#[test]
fn live_pipeline_offline_ai_debounce_cancel_dismiss_and_verified_accept() {
    let fake_plat = Arc::new(FakePlatform::new(Some(make_focused(
        "Cursor",
        "cursor",
        "Don't guess why it's slow and add realistic bounced lighting.",
    ))));

    let ai_calls = Arc::new(AtomicUsize::new(0));
    let ai_calls_ref = Arc::clone(&ai_calls);
    let ai_engine = AiSuggestionEngine::with_runner(
        Duration::from_millis(35),
        10,
        Arc::new(move |draft, ctx, _vocab, agent| {
            ai_calls_ref.fetch_add(1, Ordering::SeqCst);
            assert_eq!(agent, Some("cursor"));
            assert!(ctx.is_some(), "AI runner should receive active chat context");
            let phrase = "realistic bounced lighting";
            let start = draft.find(phrase).unwrap_or(0);
            Ok(vec![Suggestion {
                id: "ai:0:global-illumination".to_string(),
                vague_phrase: phrase.to_string(),
                suggested_term: "global illumination".to_string(),
                reason: "Standard graphics term for indirect bounced light.".to_string(),
                meaning: "Indirect light bouncing between surfaces.".to_string(),
                start,
                end: start + phrase.len(),
                is_new_term: true,
                source: SuggestionSource::Ai,
            }])
        }),
    );

    let mut state = AppState::new_with_deps(
        SurfaceMode::MainWindow,
        VocabStore::in_memory(),
        fake_plat.clone(),
        ai_engine,
    );

    // Push a hook with a real transcript_path so context resolution gets multi-turn context.
    let tmp_transcript = std::env::temp_dir().join(format!(
        "megacook-test-transcript-{}.jsonl",
        std::process::id()
    ));
    fs::write(
        &tmp_transcript,
        r#"{"role":"user","text":"Working on shader lighting in the preview"}
{"role":"assistant","text":"Let's check the fragment shader."}
"#,
    )
    .unwrap();
    let hook_json = serde_json::json!({
        "prompt": "Now let's tune the lighting",
        "cwd": "/tmp/hacx",
        "transcript_path": tmp_transcript.to_string_lossy()
    })
    .to_string();
    let live_ipc = LiveContextStore::new();
    live_ipc.push_hook_event(parse_hook_payload("cursor", &hook_json));
    let resolved_ctx = resolve_active_context(Some("cursor"), &live_ipc).unwrap();
    assert!(resolved_ctx.turns.len() >= 2);
    let _ = fs::remove_file(&tmp_transcript);

    // Rapid typing: first snapshot should be cancelled before debounce fires.
    let f1 = make_focused("Cursor", "cursor", "Don't guess why it's slow and add realistic");
    state.apply_observed_snapshot(ObservedSnapshot {
        focused: Some(f1),
        context: Some(resolved_ctx.clone()),
    });
    let f2 = make_focused(
        "Cursor",
        "cursor",
        "Don't guess why it's slow and add realistic bounced lighting.",
    );
    state.apply_observed_snapshot(ObservedSnapshot {
        focused: Some(f2),
        context: Some(resolved_ctx.clone()),
    });

    // Wait for debounce + fake AI completion.
    std::thread::sleep(Duration::from_millis(100));
    assert!(state.drain_pending_ai(), "AI result should arrive");
    assert_eq!(
        ai_calls.load(Ordering::SeqCst),
        1,
        "Stale first keystroke must be cancelled during debounce"
    );

    // Both offline ("empirical") and AI ("global illumination") suggestions should be visible.
    let vis = state.visible_suggestions();
    assert!(vis.iter().any(|s| s.suggested_term == "empirical"));
    assert!(vis.iter().any(|s| s.suggested_term == "global illumination"));
    assert!(state.overlay_visible, "Overlay should auto-show when suggestions exist");

    // Dismissing a suggestion must persist across the next keystroke!
    let emp_id = vis
        .iter()
        .find(|s| s.suggested_term == "empirical")
        .unwrap()
        .id
        .clone();
    state.dismiss_suggestion(&emp_id);
    assert!(
        !state
            .visible_suggestions()
            .iter()
            .any(|s| s.suggested_term == "empirical")
    );
    let f3 = make_focused(
        "Cursor",
        "cursor",
        "Don't guess why it's slow and add realistic bounced lighting please.",
    );
    fake_plat.set_focused(Some(f3.clone()));
    state.apply_observed_snapshot(ObservedSnapshot {
        focused: Some(f3),
        context: Some(resolved_ctx.clone()),
    });
    assert!(
        !state
            .visible_suggestions()
            .iter()
            .any(|s| s.suggested_term == "empirical"),
        "Dismissed suggestion must NOT reappear on subsequent keystrokes"
    );

    // Wait for AI on f3, then add novel term to vocab.
    std::thread::sleep(Duration::from_millis(100));
    state.drain_pending_ai();
    let gi = state
        .visible_suggestions()
        .into_iter()
        .find(|s| s.suggested_term == "global illumination")
        .unwrap();
    assert!(gi.is_new_term);
    state.add_suggested_term_to_vocab(&gi);
    assert!(state.vocab.contains_term("global illumination"));

    // Verified Accept: if focused field changed underneath us, Accept MUST refuse to write!
    fake_plat.set_focused(Some(make_focused("Cursor", "cursor", "totally different text")));
    state.accept_suggestion_from(&gi.id, false);
    assert!(
        fake_plat.applied_writes().is_empty(),
        "Verified Accept must refuse to write when draft changed"
    );

    // Restore matching focused field -> Verified Accept succeeds!
    fake_plat.set_focused(Some(make_focused(
        "Cursor",
        "cursor",
        "Don't guess why it's slow and add realistic bounced lighting please.",
    )));
    state.accept_suggestion_from(&gi.id, false);
    assert_eq!(fake_plat.applied_writes().len(), 1);
    assert!(fake_plat.applied_writes()[0].contains("global illumination"));

    // Pausing immediately sets atomic flag false and hides overlay.
    state.set_observing(false);
    assert!(!state.observing_flag.load(Ordering::Acquire));
    assert!(!state.overlay_visible);
}

#[test]
fn composer_accept_updates_composer_only_and_vocab_form_edits_in_memory() {
    let fake_plat = Arc::new(FakePlatform::new(Some(make_focused(
        "Cursor",
        "cursor",
        "external cursor draft",
    ))));
    let mut state = AppState::new_with_deps(
        SurfaceMode::MainWindow,
        VocabStore::in_memory(),
        fake_plat.clone(),
        AiSuggestionEngine::default(),
    );
    state.ai_enabled = false;
    state.composer_edit = rune::TextEdit::new("Don't guess why the build failed.");
    state.on_composer_changed();
    let first_id = state.visible_suggestions()[0].id.clone();
    state.accept_suggestion_from(&first_id, true);

    assert!(state.draft.contains("Empirical") || state.draft.contains("empirical"));
    assert_eq!(state.composer_edit.text, state.draft);
    assert!(
        fake_plat.applied_writes().is_empty(),
        "Composer Accept must NEVER write into another app"
    );

    // Test inline Vocab Add & Delete in UI state (in-memory, zero disk writes).
    state.open_new_vocab_form();
    state.vocab_term_edit = rune::TextEdit::new("backpressure");
    state.vocab_meaning_edit = rune::TextEdit::new("Slow producers when consumers saturate.");
    state.vocab_replaces_edit = rune::TextEdit::new("too many queued items");
    state.save_vocab_form();
    assert!(state.vocab.contains_term("backpressure"));
    state.delete_vocab_term("backpressure");
    assert!(!state.vocab.contains_term("backpressure"));
}

#[test]
fn adapter_install_and_uninstall_match_official_schemas_for_all_6_agents() {
    let tmp = std::env::temp_dir().join(format!("megacook-adapters-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let home = tmp.join("home");
    let project = tmp.join("proj");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();

    for &agent in adapters::SUPPORTED_AGENTS {
        adapters::install_agent_in(agent, false, false, &home, &project).unwrap();
    }

    // Verify Grok Build official schema: { "hooks": { "UserPromptSubmit": [{ "hooks": [{ "type": "command", ... }] }] } }
    let grok_raw = fs::read_to_string(home.join(".grok/hooks/megacook.json")).unwrap();
    let grok_v: serde_json::Value = serde_json::from_str(&grok_raw).unwrap();
    assert!(grok_v.pointer("/hooks/UserPromptSubmit/0/hooks/0/command").is_some());

    // Verify Antigravity official schema: { "megacook": { "PreInvocation": [{ "type": "command", ... }] } }
    let agy_raw = fs::read_to_string(home.join(".gemini/config/hooks.json")).unwrap();
    let agy_v: serde_json::Value = serde_json::from_str(&agy_raw).unwrap();
    assert!(agy_v.pointer("/megacook/PreInvocation/0/command").is_some());

    // Verify uninstall cleans Antigravity "megacook" key without error.
    for &agent in adapters::SUPPORTED_AGENTS {
        adapters::uninstall_agent_in(agent, false, false, &home, &project).unwrap();
    }
    let agy_after: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(home.join(".gemini/config/hooks.json")).unwrap())
            .unwrap();
    assert!(agy_after.get("megacook").is_none());

    let _ = fs::remove_dir_all(&tmp);
}
