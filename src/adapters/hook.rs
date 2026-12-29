//! Fail-open hook runner invoked by coding agents (`megacook hook <agent>`).
//! Reads the hook payload from stdin, extracts the prompt & cwd, and forwards
//! it over local IPC to the running megacook overlay daemon. Always exits 0.

use crate::analyzer::ai::INTERNAL_ENV_KEY;
use crate::context::ipc::{HookContextMessage, send_hook_context};
use serde_json::Value;
use std::io::{self, Read};

pub fn run_hook(agent: &str) {
    if std::env::var(INTERNAL_ENV_KEY).ok().as_deref() == Some("1") {
        return;
    }

    let mut raw = String::new();
    if io::stdin().read_to_string(&mut raw).is_err() {
        return;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }

    let (text, cwd) = match serde_json::from_str::<Value>(trimmed) {
        Ok(v) => {
            let prompt = v
                .get("prompt")
                .and_then(Value::as_str)
                .or_else(|| v.get("text").and_then(Value::as_str))
                .or_else(|| v.get("user_prompt").and_then(Value::as_str))
                .or_else(|| v.pointer("/input/prompt").and_then(Value::as_str))
                .unwrap_or("")
                .to_string();
            let cwd = v
                .get("cwd")
                .and_then(Value::as_str)
                .or_else(|| v.get("workspace_root").and_then(Value::as_str))
                .map(ToOwned::to_owned);
            (prompt, cwd)
        }
        Err(_) => (trimmed.to_string(), None),
    };

    if text.trim().is_empty() {
        return;
    }

    let _ = send_hook_context(&HookContextMessage {
        agent: crate::adapters::normalize_agent_name(agent),
        role: "user".to_string(),
        text,
        cwd,
    });
}
