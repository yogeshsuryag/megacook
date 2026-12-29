//! Active chat context aggregation across local agent session storage and hook IPC.

pub mod ipc;
pub mod sessions;

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTurn {
    pub role: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChatContext {
    pub agent: String,
    pub session_id: Option<String>,
    pub project_cwd: Option<String>,
    pub source: String,
    pub turns: Vec<ChatTurn>,
}

impl ChatContext {
    pub fn short_topic(&self) -> Option<String> {
        let last_user = self
            .turns
            .iter()
            .rev()
            .find(|t| t.role == "user" && !t.text.trim().is_empty())
            .or_else(|| self.turns.last())?;
        let cleaned = last_user
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if cleaned.is_empty() {
            return None;
        }
        let clipped: String = cleaned.chars().take(54).collect();
        if cleaned.chars().count() > 54 {
            Some(format!("{clipped}..."))
        } else {
            Some(clipped)
        }
    }

    pub fn compact_prompt_block(&self, max_chars: usize) -> String {
        let mut lines = Vec::new();
        if !self.agent.is_empty() {
            let cwd = self.project_cwd.as_deref().unwrap_or("");
            lines.push(format!("[agent: {} | cwd: {}]", self.agent, cwd));
        }
        let mut used = lines.first().map_or(0, String::len);
        let mut selected = Vec::new();
        for turn in self.turns.iter().rev().take(8) {
            let body: String = turn
                .text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(260)
                .collect();
            if body.is_empty() {
                continue;
            }
            let line = format!("{}: {}", turn.role, body);
            if used + line.len() + 1 > max_chars {
                break;
            }
            used += line.len() + 1;
            selected.push(line);
        }
        selected.reverse();
        lines.extend(selected);
        lines.join("\n")
    }
}

/// Thread-safe ring buffer of live chat turns pushed by agent hooks over local IPC.
#[derive(Clone, Default)]
pub struct LiveContextStore {
    inner: Arc<Mutex<LiveContextInner>>,
}

#[derive(Default)]
struct LiveContextInner {
    agent: String,
    project_cwd: Option<String>,
    turns: VecDeque<ChatTurn>,
}

impl LiveContextStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_hook_event(&self, event: ipc::HookContextMessage) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.agent = event.agent;
        if event.cwd.is_some() {
            guard.project_cwd = event.cwd;
        }
        let text = event.text.trim();
        if !text.is_empty() {
            guard.turns.push_back(ChatTurn {
                role: event.role,
                text: text.chars().take(600).collect(),
            });
            while guard.turns.len() > 16 {
                guard.turns.pop_front();
            }
        }
    }

    pub fn snapshot(&self) -> Option<ChatContext> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.turns.is_empty() {
            return None;
        }
        Some(ChatContext {
            agent: guard.agent.clone(),
            session_id: None,
            project_cwd: guard.project_cwd.clone(),
            source: "hook-ipc".to_string(),
            turns: guard.turns.iter().cloned().collect(),
        })
    }
}

/// Resolve the best available active chat context for the given detected agent hint
/// (combining live hook IPC with local session/transcript storage).
pub fn resolve_active_context(
    agent_hint: Option<&str>,
    live_ipc: &LiveContextStore,
) -> Option<ChatContext> {
    if let Some(live) = live_ipc.snapshot()
        && agent_hint.is_none_or(|h| live.agent.eq_ignore_ascii_case(h))
    {
        return Some(live);
    }
    if let Some(disk) = sessions::read_latest_session(agent_hint) {
        return Some(disk);
    }
    live_ipc.snapshot()
}
