//! Context-aware AI suggestion engine powered by the user's installed coding agents.
//! Features: debounce, stale-request cancellation, LRU cache, rate limiting,
//! isolated read-only temp working directory, and structured JSON parsing.

use crate::analyzer::{Suggestion, SuggestionSource};
use crate::context::ChatContext;
use crate::vocab::Term;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const INTERNAL_ENV_KEY: &str = "MEGACOOK_INTERNAL";
pub const INTERNAL_PREAMBLE: &str = "You are megacook, a concise prompt precision translator";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedAgentCli {
    pub id: String,
    pub label: String,
    pub binary_path: PathBuf,
    pub kind: AgentCliKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentCliKind {
    OpenCodeService,
    Codex,
    GrokBuild,
    Antigravity,
    OpenCodeCli,
    CursorAgent,
}

#[derive(Clone, Debug, Deserialize)]
struct AiResponseEnvelope {
    #[serde(default)]
    suggestions: Vec<AiSuggestionRaw>,
}

#[derive(Clone, Debug, Deserialize)]
struct AiSuggestionRaw {
    vague_phrase: String,
    suggested_term: String,
    reason: String,
    #[serde(default)]
    meaning: String,
}

/// Auto-detect installed coding agent CLIs and running OpenCode local service.
pub fn detect_agent_clis() -> Vec<DetectedAgentCli> {
    let mut found = Vec::new();

    if opencode_service_reachable() {
        found.push(DetectedAgentCli {
            id: "opencode-service".to_string(),
            label: "OpenCode Local Service (127.0.0.1:4096)".to_string(),
            binary_path: PathBuf::from("http://127.0.0.1:4096"),
            kind: AgentCliKind::OpenCodeService,
        });
    }

    let candidates: &[(&str, &str, &[&str], AgentCliKind)] = &[
        ("codex", "OpenAI Codex CLI", &["codex"], AgentCliKind::Codex),
        ("grok-build", "Grok Build CLI", &["grok"], AgentCliKind::GrokBuild),
        ("antigravity", "Antigravity CLI (agy)", &["agy"], AgentCliKind::Antigravity),
        ("opencode", "OpenCode CLI", &["opencode"], AgentCliKind::OpenCodeCli),
        ("cursor", "Cursor Agent CLI", &["agent", "cursor-agent"], AgentCliKind::CursorAgent),
    ];

    for (id, label, bins, kind) in candidates {
        for bin in *bins {
            if let Some(path) = find_on_path(bin) {
                found.push(DetectedAgentCli {
                    id: (*id).to_string(),
                    label: (*label).to_string(),
                    binary_path: path,
                    kind: *kind,
                });
                break;
            }
        }
    }

    found
}

fn find_on_path(bin: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(bin);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(target_os = "windows")]
        {
            for ext in ["exe", "cmd", "bat"] {
                let win_cand = dir.join(format!("{bin}.{ext}"));
                if win_cand.is_file() {
                    return Some(win_cand);
                }
            }
        }
    }
    None
}

fn opencode_service_reachable() -> bool {
    let url = std::env::var("OPENCODE_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:4096".to_string());
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_millis(250)))
        .build()
        .new_agent();
    agent.get(&format!("{}/api/info", url.trim_end_matches('/'))).call().is_ok()
}

/// Manages debounced, cancellable, cached, rate-limited AI suggestion requests.
pub type AiCliRunner = Arc<
    dyn Fn(&str, Option<&ChatContext>, &[Term], Option<&str>) -> Result<Vec<Suggestion>, String>
        + Send
        + Sync,
>;

#[derive(Clone)]
pub struct AiSuggestionEngine {
    generation: Arc<AtomicU64>,
    cache: Arc<Mutex<LruCache>>,
    rate_window: Arc<Mutex<VecDeque<Instant>>>,
    max_per_minute: usize,
    debounce: Duration,
    runner: Option<AiCliRunner>,
}

struct LruCache {
    cap: usize,
    order: VecDeque<String>,
    map: HashMap<String, Vec<Suggestion>>,
}

impl LruCache {
    fn new(cap: usize) -> Self {
        Self {
            cap,
            order: VecDeque::new(),
            map: HashMap::new(),
        }
    }

    fn get(&mut self, key: &str) -> Option<Vec<Suggestion>> {
        let val = self.map.get(key).cloned()?;
        self.order.retain(|k| k != key);
        self.order.push_back(key.to_string());
        Some(val)
    }

    fn insert(&mut self, key: String, val: Vec<Suggestion>) {
        if self.map.contains_key(&key) {
            self.order.retain(|k| k != &key);
        } else if self.order.len() >= self.cap
            && let Some(oldest) = self.order.pop_front()
        {
            self.map.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, val);
    }
}

impl Default for AiSuggestionEngine {
    fn default() -> Self {
        Self::new(Duration::from_millis(550), 12)
    }
}

impl AiSuggestionEngine {
    pub fn new(debounce: Duration, max_per_minute: usize) -> Self {
        Self {
            generation: Arc::new(AtomicU64::new(0)),
            cache: Arc::new(Mutex::new(LruCache::new(64))),
            rate_window: Arc::new(Mutex::new(VecDeque::new())),
            max_per_minute,
            debounce,
            runner: None,
        }
    }

    /// Create an engine backed by a custom runner (used in integration tests with a fake AI CLI).
    pub fn with_runner(debounce: Duration, max_per_minute: usize, runner: AiCliRunner) -> Self {
        Self {
            generation: Arc::new(AtomicU64::new(0)),
            cache: Arc::new(Mutex::new(LruCache::new(64))),
            rate_window: Arc::new(Mutex::new(VecDeque::new())),
            max_per_minute,
            debounce,
            runner: Some(runner),
        }
    }

    /// Cancels any in-flight suggestion request by bumping the generation counter.
    pub fn cancel_pending(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    fn allow_rate(&self) -> bool {
        let now = Instant::now();
        let mut window = self.rate_window.lock().unwrap_or_else(|e| e.into_inner());
        while window
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60))
        {
            window.pop_front();
        }
        if window.len() >= self.max_per_minute {
            return false;
        }
        window.push_back(now);
        true
    }

    /// Run a debounced AI suggestion request on a background thread and invoke `on_result`
    /// only if the request is still the latest generation.
    pub fn request_debounced(
        &self,
        draft: String,
        context: Option<ChatContext>,
        vocab: Vec<Term>,
        preferred_agent: Option<String>,
        on_result: impl FnOnce(u64, Result<Vec<Suggestion>, String>) + Send + 'static,
    ) -> u64 {
        let req_gen = self.cancel_pending();
        let gen_ref = Arc::clone(&self.generation);
        let cache = Arc::clone(&self.cache);
        let rate_window = Arc::clone(&self.rate_window);
        let max_per_minute = self.max_per_minute;
        let debounce = self.debounce;
        let runner = self.runner.clone();

        std::thread::spawn(move || {
            std::thread::sleep(debounce);
            if gen_ref.load(Ordering::SeqCst) != req_gen {
                return; // Stale request cancelled during debounce.
            }

            let cache_key = build_cache_key(&draft, context.as_ref(), &vocab);
            if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&cache_key) {
                if gen_ref.load(Ordering::SeqCst) == req_gen {
                    on_result(req_gen, Ok(hit));
                }
                return;
            }

            // Rate limit check.
            {
                let now = Instant::now();
                let mut w = rate_window.lock().unwrap_or_else(|e| e.into_inner());
                while w
                    .front()
                    .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60))
                {
                    w.pop_front();
                }
                if w.len() >= max_per_minute {
                    if gen_ref.load(Ordering::SeqCst) == req_gen {
                        on_result(req_gen, Err("Rate limit reached; using offline matcher.".to_string()));
                    }
                    return;
                }
                w.push_back(now);
            }

            let result = if let Some(ref custom) = runner {
                custom(&draft, context.as_ref(), &vocab, preferred_agent.as_deref())
            } else {
                query_installed_agent(&draft, context.as_ref(), &vocab, preferred_agent.as_deref())
            };
            if gen_ref.load(Ordering::SeqCst) != req_gen {
                return; // Cancelled while agent CLI was running.
            }
            if let Ok(ref suggestions) = result {
                cache
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(cache_key, suggestions.clone());
            }
            on_result(req_gen, result);
        });

        req_gen
    }

    pub fn request_sync(
        &self,
        draft: &str,
        context: Option<&ChatContext>,
        vocab: &[Term],
        preferred_agent: Option<&str>,
    ) -> Result<Vec<Suggestion>, String> {
        let cache_key = build_cache_key(draft, context, vocab);
        if let Some(hit) = self
            .cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&cache_key)
        {
            return Ok(hit);
        }
        if !self.allow_rate() {
            return Err("Rate limit reached; using offline matcher.".to_string());
        }
        let result = if let Some(ref custom) = self.runner {
            custom(draft, context, vocab, preferred_agent)?
        } else {
            query_installed_agent(draft, context, vocab, preferred_agent)?
        };
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(cache_key, result.clone());
        Ok(result)
    }
}

fn build_cache_key(draft: &str, context: Option<&ChatContext>, vocab: &[Term]) -> String {
    let ctx_tail = context
        .map(|c| c.compact_prompt_block(600))
        .unwrap_or_default();
    format!("{}|{}|{}", draft.trim(), ctx_tail, vocab.len())
}

pub fn build_ai_prompt(draft: &str, context: Option<&ChatContext>, vocab: &[Term]) -> String {
    let vocab_list = vocab
        .iter()
        .map(|t| format!("- {}: {}", t.term, t.meaning))
        .collect::<Vec<_>>()
        .join("\n");
    let ctx_block = context
        .map(|c| c.compact_prompt_block(1200))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "(no active chat context)".to_string());

    let schema = r#"{"suggestions": [{"vague_phrase": "exact substring from draft", "suggested_term": "term", "reason": "short reason tied to chat context (<= 16 words)", "meaning": "1-line definition of term"}]}"#;
    format!(
        "{INTERNAL_PREAMBLE}.\n\
         Given the user's ACTIVE CHAT CONTEXT and the DRAFT PROMPT they are currently typing, \
         suggest up to 3 higher-precision technical terms that replace vague phrases in the draft.\n\
         Prefer terms from the USER VOCABULARY below, but you MAY suggest a genuinely better domain term outside the vocabulary when warranted.\n\
         Return STRICT JSON ONLY with no markdown prose outside JSON:\n\
         {schema}\n\
         If the draft is already precise, return {{\"suggestions\": []}}.\n\n\
         USER VOCABULARY:\n{vocab_list}\n\n\
         ACTIVE CHAT CONTEXT:\n{ctx_block}\n\n\
         DRAFT PROMPT:\n{draft}"
    )
}

fn query_installed_agent(
    draft: &str,
    context: Option<&ChatContext>,
    vocab: &[Term],
    preferred_agent: Option<&str>,
) -> Result<Vec<Suggestion>, String> {
    let mut clis = detect_agent_clis();
    if clis.is_empty() {
        return Err("No installed coding agent CLI found on PATH (codex, grok, agy, opencode, agent).".to_string());
    }
    if let Some(pref) = preferred_agent {
        clis.sort_by_key(|c| if c.id == pref { 0 } else { 1 });
    }

    let prompt = build_ai_prompt(draft, context, vocab);
    let mut last_err = String::new();

    for cli in &clis {
        match run_single_agent(cli, &prompt) {
            Ok(raw_output) => {
                match parse_ai_suggestions(&raw_output, draft, vocab) {
                    Ok(parsed) => return Ok(parsed),
                    Err(e) => last_err = format!("{}: {e}", cli.label),
                }
            }
            Err(e) => last_err = format!("{}: {e}", cli.label),
        }
    }

    Err(if last_err.is_empty() {
        "All coding agent CLIs failed.".to_string()
    } else {
        last_err
    })
}

fn run_single_agent(cli: &DetectedAgentCli, prompt: &str) -> Result<String, String> {
    // Isolated empty temp directory so the agent has no repo context or write target.
    let tmp_dir = std::env::temp_dir().join(format!(
        "megacook-ai-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("temp dir: {e}"))?;

    let result = match cli.kind {
        AgentCliKind::OpenCodeService => {
            // Query running OpenCode local server if available, else fall through to CLI.
            Err("OpenCode HTTP service requires session auth; falling back to CLI".to_string())
        }
        AgentCliKind::Codex => {
            let mut child = Command::new(&cli.binary_path)
                .args([
                    "exec",
                    "--skip-git-repo-check",
                    "--sandbox",
                    "read-only",
                    "--ephemeral",
                    "--color",
                    "never",
                    "-C",
                ])
                .arg(&tmp_dir)
                .arg("-")
                .current_dir(&tmp_dir)
                .env(INTERNAL_ENV_KEY, "1")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("spawn codex: {e}"))?;
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(prompt.as_bytes());
            }
            wait_with_output(child)
        }
        AgentCliKind::GrokBuild => {
            let child = Command::new(&cli.binary_path)
                .args(["--no-auto-update", "-p", prompt, "--cwd"])
                .arg(&tmp_dir)
                .args(["--output-format", "plain"])
                .current_dir(&tmp_dir)
                .env(INTERNAL_ENV_KEY, "1")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("spawn grok: {e}"))?;
            wait_with_output(child)
        }
        AgentCliKind::Antigravity => {
            let child = Command::new(&cli.binary_path)
                .args(["-p", prompt, "--output-format", "json", "--sandbox", "--print-timeout", "25s"])
                .current_dir(&tmp_dir)
                .env(INTERNAL_ENV_KEY, "1")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("spawn agy: {e}"))?;
            wait_with_output(child)
        }
        AgentCliKind::OpenCodeCli => {
            let child = Command::new(&cli.binary_path)
                .args(["run", prompt])
                .current_dir(&tmp_dir)
                .env(INTERNAL_ENV_KEY, "1")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("spawn opencode: {e}"))?;
            wait_with_output(child)
        }
        AgentCliKind::CursorAgent => {
            let child = Command::new(&cli.binary_path)
                .args(["-p", prompt, "--output-format", "text"])
                .current_dir(&tmp_dir)
                .env(INTERNAL_ENV_KEY, "1")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("spawn cursor agent: {e}"))?;
            wait_with_output(child)
        }
    };

    let _ = std::fs::remove_dir_all(&tmp_dir);
    result
}

fn wait_with_output(child: std::process::Child) -> Result<String, String> {
    let output = child
        .wait_with_output()
        .map_err(|e| format!("wait failed: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "exited with {}: {}",
            output.status,
            stderr.trim().chars().take(180).collect::<String>()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Extract structured JSON suggestions from agent CLI output (raw JSON or fenced code block).
pub fn parse_ai_suggestions(
    raw: &str,
    draft: &str,
    vocab: &[Term],
) -> Result<Vec<Suggestion>, String> {
    let json_slice = extract_json_object(raw)
        .ok_or_else(|| "No JSON object found in agent response".to_string())?;
    let envelope: AiResponseEnvelope =
        serde_json::from_str(json_slice).map_err(|e| format!("JSON parse error: {e}"))?;

    let lower_draft = draft.to_lowercase();
    let mut out = Vec::new();
    for (i, item) in envelope.suggestions.into_iter().take(4).enumerate() {
        let vague = item.vague_phrase.trim();
        let term = item.suggested_term.trim();
        if vague.is_empty() || term.is_empty() {
            continue;
        }
        let lower_vague = vague.to_lowercase();
        let (start, end) = match lower_draft.find(&lower_vague) {
            Some(pos) => (pos, (pos + lower_vague.len()).min(draft.len())),
            None => (0, 0),
        };
        let in_vocab = vocab
            .iter()
            .find(|t| t.term.eq_ignore_ascii_case(term));
        let meaning = if !item.meaning.trim().is_empty() {
            item.meaning.trim().to_string()
        } else if let Some(existing) = in_vocab {
            existing.meaning.clone()
        } else {
            item.reason.trim().to_string()
        };
        out.push(Suggestion {
            id: format!("ai:{i}:{}", crate::vocab::slugify(term)),
            vague_phrase: vague.to_string(),
            suggested_term: term.to_string(),
            reason: item.reason.trim().to_string(),
            meaning,
            start,
            end,
            is_new_term: in_vocab.is_none(),
            source: SuggestionSource::Ai,
        });
    }
    Ok(out)
}

fn extract_json_object(raw: &str) -> Option<&str> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end > start {
        Some(&raw[start..=end])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vocab::builtin::poteto_43;

    #[test]
    fn parses_fenced_json_and_marks_novel_terms() {
        let vocab = poteto_43();
        let draft = "Add realistic bounced lighting and don't guess the frame time.";
        let raw = r#"Here you go:
```json
{
  "suggestions": [
    {
      "vague_phrase": "realistic bounced lighting",
      "suggested_term": "global illumination",
      "reason": "Matches the 3D shader discussion in this chat.",
      "meaning": "Indirect light bouncing between surfaces in a scene."
    },
    {
      "vague_phrase": "don't guess",
      "suggested_term": "empirical",
      "reason": "Asks the agent to profile frame timings directly.",
      "meaning": ""
    }
  ]
}
```"#;
        let parsed = parse_ai_suggestions(raw, draft, &vocab).unwrap();
        assert_eq!(parsed.len(), 2);
        assert!(parsed[0].is_new_term);
        assert_eq!(parsed[0].suggested_term, "global illumination");
        assert!(!parsed[1].is_new_term);
        assert_eq!(parsed[1].suggested_term, "empirical");
    }
}
