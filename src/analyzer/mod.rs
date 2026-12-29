//! Instant offline prompt analyzer and in-place suggestion applier.
//! Runs on every keystroke with zero latency as a first pass before AI suggestions arrive.

pub mod ai;

use crate::context::ChatContext;
use crate::vocab::Term;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SuggestionSource {
    Offline,
    Ai,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    pub id: String,
    pub vague_phrase: String,
    pub suggested_term: String,
    pub reason: String,
    pub meaning: String,
    pub start: usize,
    pub end: usize,
    pub is_new_term: bool,
    pub source: SuggestionSource,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Analysis {
    pub draft: String,
    pub suggestions: Vec<Suggestion>,
    pub used_terms: Vec<String>,
    pub score: u8,
    pub grade: String,
}

fn is_word_boundary(bytes: &[u8], idx: usize) -> bool {
    if idx == 0 || idx >= bytes.len() {
        return true;
    }
    let prev = bytes[idx - 1];
    let curr = bytes[idx];
    let prev_word = prev.is_ascii_alphanumeric() || prev == b'_';
    let curr_word = curr.is_ascii_alphanumeric() || curr == b'_';
    prev_word != curr_word
}

fn find_case_insensitive_span(haystack: &str, needle: &str) -> Option<(usize, usize)> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    let lower_h = haystack.to_lowercase();
    let lower_n = needle.to_lowercase();
    if lower_h.len() != haystack.len() {
        // Fallback for non-ASCII case expansion: find byte offset on lowercased copy safely.
        let pos = lower_h.find(&lower_n)?;
        let end = (pos + lower_n.len()).min(haystack.len());
        return Some((pos, end));
    }
    let bytes = lower_h.as_bytes();
    let mut offset = 0;
    while let Some(rel) = lower_h[offset..].find(&lower_n) {
        let start = offset + rel;
        let end = start + lower_n.len();
        if is_word_boundary(bytes, start) && is_word_boundary(bytes, end) {
            return Some((start, end));
        }
        offset = start + 1;
    }
    None
}

/// Analyze a draft prompt instantly against the local vocabulary.
/// If chat context is present, enriches the reason with a brief context cue.
pub fn analyze_offline(draft: &str, terms: &[Term], context: Option<&ChatContext>) -> Analysis {
    let trimmed = draft.trim();
    if trimmed.is_empty() {
        return Analysis {
            draft: draft.to_string(),
            suggestions: Vec::new(),
            used_terms: Vec::new(),
            score: 100,
            grade: "Ready".to_string(),
        };
    }

    let mut used_terms = Vec::new();
    let mut raw_hits: Vec<Suggestion> = Vec::new();

    let ctx_topic = context.and_then(|c| c.short_topic());

    for term in terms {
        if find_case_insensitive_span(draft, &term.term).is_some() {
            used_terms.push(term.term.clone());
            continue;
        }
        for phrase in &term.replaces {
            if let Some((start, end)) = find_case_insensitive_span(draft, phrase) {
                let matched = draft.get(start..end).unwrap_or(phrase).to_string();
                let reason = match &ctx_topic {
                    Some(topic) => format!("{} (fits active chat: {})", term.meaning, topic),
                    None => term.meaning.clone(),
                };
                raw_hits.push(Suggestion {
                    id: format!("offline:{}:{start}", term.id),
                    vague_phrase: matched,
                    suggested_term: term.term.clone(),
                    reason,
                    meaning: term.meaning.clone(),
                    start,
                    end,
                    is_new_term: false,
                    source: SuggestionSource::Offline,
                });
                break;
            }
        }
    }

    // Sort by start position, prefer longer matches on overlap, deduplicate overlaps.
    raw_hits.sort_by(|a, b| a.start.cmp(&b.start).then((b.end - b.start).cmp(&(a.end - a.start))));
    let mut suggestions: Vec<Suggestion> = Vec::new();
    let mut last_end = 0usize;
    for hit in raw_hits {
        if hit.start >= last_end {
            last_end = hit.end;
            suggestions.push(hit);
        }
    }

    let penalty = (suggestions.len() as i32) * 14;
    let bonus = (used_terms.len() as i32).min(4) * 6;
    let score = (88 - penalty + bonus).clamp(25, 100) as u8;
    let grade = match score {
        90..=100 => "Sharp",
        75..=89 => "Solid",
        55..=74 => "Vague",
        _ => "Muddy",
    }
    .to_string();

    Analysis {
        draft: draft.to_string(),
        suggestions,
        used_terms,
        score,
        grade,
    }
}

/// Apply one suggestion in place, preserving capitalization if the matched phrase started uppercase.
pub fn apply_suggestion_in_place(draft: &str, suggestion: &Suggestion) -> String {
    let replacement = preserve_leading_case(&suggestion.vague_phrase, &suggestion.suggested_term);

    // Prefer exact span if still valid and matching.
    if suggestion.end <= draft.len()
        && draft.is_char_boundary(suggestion.start)
        && draft.is_char_boundary(suggestion.end)
        && draft[suggestion.start..suggestion.end]
            .eq_ignore_ascii_case(&suggestion.vague_phrase)
    {
        let mut out = String::with_capacity(draft.len() + replacement.len());
        out.push_str(&draft[..suggestion.start]);
        out.push_str(&replacement);
        out.push_str(&draft[suggestion.end..]);
        return out;
    }

    // Fallback: locate vague_phrase case-insensitively.
    if let Some((start, end)) = find_case_insensitive_span(draft, &suggestion.vague_phrase) {
        let mut out = String::with_capacity(draft.len() + replacement.len());
        out.push_str(&draft[..start]);
        out.push_str(&replacement);
        out.push_str(&draft[end..]);
        return out;
    }

    draft.to_string()
}

fn preserve_leading_case(original: &str, replacement: &str) -> String {
    let first_orig = original.chars().next();
    if first_orig.is_some_and(|c| c.is_uppercase()) {
        let mut chars = replacement.chars();
        if let Some(first) = chars.next() {
            return format!("{}{}", first.to_uppercase(), chars.as_str());
        }
    }
    replacement.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vocab::builtin::poteto_43;

    #[test]
    fn offline_matcher_catches_vague_phrases_and_applies_in_place() {
        let terms = poteto_43();
        let draft = "Don't guess why it's slow, and clean up these confusing flags.";
        let analysis = analyze_offline(draft, &terms, None);
        assert_eq!(analysis.suggestions.len(), 2);
        assert_eq!(analysis.suggestions[0].suggested_term, "empirical");
        assert_eq!(analysis.suggestions[1].suggested_term, "implicit state machines");

        let updated = apply_suggestion_in_place(draft, &analysis.suggestions[0]);
        assert!(updated.starts_with("Empirical why it's slow"));
    }

    #[test]
    fn recognizes_already_used_terms() {
        let terms = poteto_43();
        let draft = "Shift left and use property based testing on the parser.";
        let analysis = analyze_offline(draft, &terms, None);
        assert!(analysis.used_terms.contains(&"shift left".to_string()));
        assert!(analysis.used_terms.contains(&"property based testing".to_string()));
        assert!(analysis.score >= 90);
    }
}
