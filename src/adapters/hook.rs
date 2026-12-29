//! Fail-open hook runner invoked by coding agents (`megacook hook <agent>`).
//! Reads the hook payload from stdin, extracts prompt, cwd, session_id, and `transcript_path`,
//! forwards them over local IPC to the running megacook overlay, prints `{}`, and exits 0.

use crate::analyzer::ai::INTERNAL_ENV_KEY;
use crate::context::ipc::{HookContextMessage, send_hook_context};
use serde_json::Value;
use std::io::{self, Read};

pub fn run_hook(agent: &str) {
    if std::env::var(INTERNAL_ENV_KEY).ok().as_deref() == Some("1") {
        println!("{{}}");
        return;
    }

    let mut raw = String::new();
    if io::stdin().read_to_string(&mut raw).is_err() {
        println!("{{}}");
        return;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        println!("{{}}");
        return;
    }

    let msg = parse_hook_payload(agent, trimmed);
    if !msg.text.trim().is_empty() || msg.transcript_path.is_some() {
        let _ = send_hook_context(&msg);
    }
    // Print valid empty JSON object (required by Antigravity and accepted by Codex/Cursor/Grok Build).
    println!("{{}}");
}

pub fn parse_hook_payload(agent: &str, trimmed: &str) -> HookContextMessage {
    let norm_agent = crate::adapters::normalize_agent_name(agent);
    match serde_json::from_str::<Value>(trimmed) {
        Ok(v) => {
            let prompt = v
                .get("prompt")
                .and_then(Value::as_str)
                .or_else(|| v.get("text").and_then(Value::as_str))
                .or_else(|| v.get("user_prompt").and_then(Value::as_str))
                .or_else(|| v.get("userPrompt").and_then(Value::as_str))
                .or_else(|| v.pointer("/input/prompt").and_then(Value::as_str))
                .unwrap_or("")
                .to_string();
            let cwd = v
                .get("cwd")
                .and_then(Value::as_str)
                .or_else(|| v.get("workspace_root").and_then(Value::as_str))
                .or_else(|| v.get("workspaceRoot").and_then(Value::as_str))
                .or_else(|| {
                    v.get("workspace_roots")
                        .and_then(Value::as_array)
                        .and_then(|arr| arr.first())
                        .and_then(Value::as_str)
                })
                .map(ToOwned::to_owned);
            let session_id = v
                .get("session_id")
                .and_then(Value::as_str)
                .or_else(|| v.get("sessionId").and_then(Value::as_str))
                .or_else(|| v.get("conversation_id").and_then(Value::as_str))
                .map(ToOwned::to_owned);
            let transcript_path = v
                .get("transcript_path")
                .and_then(Value::as_str)
                .or_else(|| v.get("transcriptPath").and_then(Value::as_str))
                .filter(|s| !s.trim().is_empty())
                .map(ToOwned::to_owned);
            HookContextMessage {
                agent: norm_agent,
                role: "user".to_string(),
                text: prompt,
                cwd,
                session_id,
                transcript_path,
            }
        }
        Err(_) => HookContextMessage {
            agent: norm_agent,
            role: "user".to_string(),
            text: trimmed.to_string(),
            cwd: None,
            session_id: None,
            transcript_path: None,
        },
    }
}
