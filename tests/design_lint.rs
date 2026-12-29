//! Design-system lint test for megacook v2.
//! Enforces that all UI code under `src/ui/` (except `src/ui/tokens.rs` and unit tests)
//! uses ONLY tokens from `crate::ui::tokens` — no raw color literals, no raw spacing/padding/
//! radius/border numeric literals, and no raw `TextStyle {` structs — and verifies that every
//! spacing token in `tokens::SPACING_SCALE` lies on the 2pt/4pt design scale.

use megacook::ui::tokens;
use std::fs;
use std::path::Path;

const LAYOUT_METHODS: &[&str] = &[
    ".padding(",
    ".px(",
    ".py(",
    ".pt(",
    ".pb(",
    ".pl(",
    ".pr(",
    ".gap(",
    ".radius(",
    ".border(",
    ".w(",
    ".h(",
    ".min_w(",
    ".min_h(",
    ".max_w(",
    ".max_h(",
];

const BANNED_COLOR_PATTERNS: &[&str] = &[
    "Color {",
    "Color::rgb",
    "Color::rgba",
    "Color::from",
    "hex(",
    "0x",
    "TextStyle {",
];

fn strip_cfg_test(src: &str) -> &str {
    src.split("#[cfg(test)]").next().unwrap_or(src)
}

#[test]
fn spacing_scale_tokens_are_on_scale_and_monotonic() {
    let scale = tokens::SPACING_SCALE;
    assert!(!scale.is_empty());
    let mut prev = -1.0f32;
    for &v in scale {
        assert!(v >= 0.0, "Negative spacing token: {v}");
        assert!(
            (v % 2.0).abs() < f32::EPSILON,
            "Off-scale spacing token {v} (must be on 2pt/4pt grid)"
        );
        assert!(v > prev, "Spacing scale must be strictly increasing at {v}");
        prev = v;
    }
}

#[test]
fn ui_code_uses_only_design_tokens() {
    let ui_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui");
    let mut violations = Vec::new();

    for entry in fs::read_dir(&ui_dir).expect("read src/ui") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if fname == "tokens.rs" {
            continue;
        }

        let raw = fs::read_to_string(&path).expect("read ui file");
        let code = strip_cfg_test(&raw);

        for (idx, line) in code.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }

            // 1. Disallow raw Color / hex / TextStyle construction outside tokens.rs
            for pat in BANNED_COLOR_PATTERNS {
                if trimmed.contains(pat) {
                    violations.push(format!(
                        "{}:{}: raw color/style pattern `{pat}` is forbidden outside tokens.rs: {trimmed}",
                        fname,
                        idx + 1
                    ));
                }
            }

            // 2. Disallow raw numeric literals passed to layout/spacing/radius/border methods
            for method in LAYOUT_METHODS {
                if let Some(pos) = trimmed.find(method) {
                    let after = trimmed[pos + method.len()..].trim_start();
                    if after
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_digit() || c == '-')
                    {
                        violations.push(format!(
                            "{}:{}: raw numeric literal in `{method}...)` — use `tokens::*`: {trimmed}",
                            fname,
                            idx + 1
                        ));
                    }
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "Design system lint violations found:\n{}",
        violations.join("\n")
    );
}
