//! Live Xvfb + AT-SPI2 + GTK3 verification test for megacook Linux accessibility.
//! Run under Xvfb + dbus-run-session + at-spi-bus-launcher with:
//!   cargo test --test atspi_live -- --ignored --nocapture
#![cfg(target_os = "linux")]

use megacook::analyzer::{analyze_offline, apply_suggestion_in_place};
use megacook::platform::{
    ObservedTarget, PrivacyPolicy, apply_text_in_place_verified, read_focused_draft,
    read_range_bounds,
};
use megacook::vocab::VocabStore;

#[test]
#[ignore = "Requires live X11/Xvfb + AT-SPI2 bus + focused GTK3 window"]
fn live_atspi_reads_caret_range_bounds_and_replaces_in_real_gtk_textview() {
    let policy = PrivacyPolicy::default();
    let draft = read_focused_draft(&policy)
        .expect("read_focused_draft must find the focused GTK3 TextView via AT-SPI2");
    println!("READ DRAFT: {:?}", draft);
    assert_eq!(draft.agent_id, "cursor");
    assert!(draft.text.contains("hidden assumptions"));
    assert!(draft.anchor.as_ref().is_some_and(|a| a.is_valid()), "expected valid anchor rect");
    assert!(draft.caret_offset.is_some(), "expected caret_offset");
    assert!(draft.caret_bounds.as_ref().is_some_and(|c| c.is_valid()), "expected valid caret_bounds");

    let vocab = VocabStore::in_memory();
    let analysis = analyze_offline(&draft.text, vocab.terms(), None);
    let sug = analysis.suggestions.first().expect("expected offline suggestion");
    assert_eq!(sug.suggested_term, "implicit invariants");

    let target = ObservedTarget::from_focused(&draft);
    let char_start = draft.text[..sug.start].chars().count();
    let char_end = draft.text[..sug.end].chars().count();
    let range_rect = read_range_bounds(&policy, &target, char_start, char_end)
        .expect("expected AT-SPI2 GetRangeExtents bounds for vague phrase");
    println!("RANGE BOUNDS ({char_start}..{char_end}): {:?}", range_rect);
    assert!(range_rect.is_valid());

    let rewritten = apply_suggestion_in_place(&draft.text, sug);
    apply_text_in_place_verified(&policy, &target, &rewritten)
        .expect("verified in-place replacement should succeed via AT-SPI2");

    let after = read_focused_draft(&policy).expect("re-read after replacement");
    println!("AFTER REPLACEMENT: {:?}", after.text);
    assert_eq!(after.text, rewritten);
    assert!(after.text.contains("implicit invariants"));
}
