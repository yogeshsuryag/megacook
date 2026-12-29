//! Verified local session and transcript readers for supported coding agents:
//! - Codex: `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` (and `~/.codex/history.jsonl`)
//! - OpenCode: `$XDG_DATA_HOME/opencode/opencode.db` (`session`/`message`/`part` SQLite tables)
//! - T3 Code: `$T3CODE_HOME/userdata/statev2.sqlite` or `~/.t3/userdata/statev2.sqlite`
//!   (`projection_threads`/`projection_thread_messages` SQLite tables, verified from pingdotgg/t3code;
//!   also supports V1 `state.sqlite` and falls back to underlying Codex sessions)
//! - Cursor: `~/.cursor/projects/*/agent-transcripts/*.jsonl` (plus `transcript_path` from `beforeSubmitPrompt` hook)
//! - Grok Build & Antigravity (agy): internal local session storage formats are opaque/undocumented,
//!   so megacook reads their chat context via their official hooks (`UserPromptSubmit` / `PreInvocation`)
//!   and any `transcript_path` supplied in the hook payload.

use super::{ChatContext, ChatTurn};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub fn read_latest_session(agent_hint: Option<&str>) -> Option<ChatContext> {
    let normalized = agent_hint.map(crate::adapters::normalize_agent_name);
    match normalized.as_deref() {
        Some("codex") => read_codex_session(),
        Some("opencode") => read_opencode_session(),
        Some("cursor") => read_cursor_session(),
        Some("t3code") => read_t3code_session().or_else(read_codex_session),
        // Grok Build & Antigravity rely on official hooks + hook transcript_path rather than guessed files.
        Some("grok-build") | Some("antigravity") => None,
        _ => read_newest_across_all(),
    }
}

fn read_newest_across_all() -> Option<ChatContext> {
    let mut candidates: Vec<(SystemTime, ChatContext)> = Vec::new();
    if let Some((m, c)) = read_codex_session_with_mtime() {
        candidates.push((m, c));
    }
    if let Some((m, c)) = read_opencode_session_with_mtime() {
        candidates.push((m, c));
    }
    if let Some((m, c)) = read_t3code_session_with_mtime() {
        candidates.push((m, c));
    }
    if let Some((m, c)) = read_cursor_session_with_mtime() {
        candidates.push((m, c));
    }
    candidates.sort_by_key(|(m, _)| *m);
    candidates.pop().map(|(_, c)| c)
}

/// Parse an explicit `transcript_path` supplied by an agent hook payload (Codex, Cursor, etc.).
pub fn parse_transcript_file(path: &Path, agent: &str) -> Option<ChatContext> {
    if !path.is_file() {
        return None;
    }
    if agent == "codex"
        && let Some(ctx) = parse_codex_rollout(path)
    {
        return Some(ctx);
    }
    if let Some(ctx) = parse_generic_jsonl(path, agent, &format!("hook-transcript:{}", path.display())) {
        return Some(ctx);
    }
    // Fallback: single JSON document with a `messages` / `turns` array.
    let raw = fs::read_to_string(path).ok()?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    let arr = v
        .get("messages")
        .or_else(|| v.get("turns"))
        .and_then(Value::as_array)
        .or_else(|| v.as_array())?;
    let mut turns = Vec::new();
    for item in arr {
        let role = item
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("user");
        let text = item
            .get("text")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .or_else(|| extract_content_text(item.get("content")));
        if let Some(t) = text
            && !t.trim().is_empty()
        {
            turns.push(ChatTurn {
                role: role.to_string(),
                text: t,
            });
        }
    }
    if turns.is_empty() {
        return None;
    }
    if turns.len() > 16 {
        turns = turns.split_off(turns.len() - 16);
    }
    Some(ChatContext {
        agent: agent.to_string(),
        session_id: v.get("session_id").or_else(|| v.get("id")).and_then(Value::as_str).map(ToOwned::to_owned),
        project_cwd: v.get("cwd").and_then(Value::as_str).map(ToOwned::to_owned),
        source: format!("hook-transcript:{}", path.display()),
        turns,
    })
}

fn codex_home() -> PathBuf {
    if let Ok(p) = std::env::var("CODEX_HOME")
        && !p.trim().is_empty()
    {
        return PathBuf::from(p);
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".codex")
}

pub fn read_codex_session() -> Option<ChatContext> {
    read_codex_session_with_mtime().map(|(_, c)| c)
}

fn read_codex_session_with_mtime() -> Option<(SystemTime, ChatContext)> {
    let sessions_dir = codex_home().join("sessions");
    if let Some((path, mtime)) = newest_file_matching(&sessions_dir, "rollout-", ".jsonl", 4)
        && let Some(ctx) = parse_codex_rollout(&path)
    {
        return Some((mtime, ctx));
    }
    let hist = codex_home().join("history.jsonl");
    if hist.is_file()
        && let Ok(meta) = fs::metadata(&hist)
        && let Ok(mtime) = meta.modified()
        && let Some(ctx) = parse_generic_jsonl(&hist, "codex", "codex-history")
    {
        return Some((mtime, ctx));
    }
    None
}

pub fn parse_codex_rollout(path: &Path) -> Option<ChatContext> {
    let raw = fs::read_to_string(path).ok()?;
    let mut session_id = None;
    let mut project_cwd = None;
    let mut turns = Vec::new();

    for line in raw.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
        if kind == "session_meta"
            && let Some(payload) = v.get("payload")
        {
            session_id = payload
                .get("id")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            project_cwd = payload
                .get("cwd")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
        } else if kind == "response_item"
            && let Some(payload) = v.get("payload")
            && payload.get("type").and_then(Value::as_str) == Some("message")
        {
            let role = payload
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("user");
            if !matches!(role, "user" | "assistant") {
                continue;
            }
            if let Some(text) = extract_content_text(payload.get("content")) {
                turns.push(ChatTurn {
                    role: role.to_string(),
                    text,
                });
            }
        }
    }

    if turns.is_empty() {
        return None;
    }
    if turns.len() > 16 {
        turns = turns.split_off(turns.len() - 16);
    }
    Some(ChatContext {
        agent: "codex".to_string(),
        session_id,
        project_cwd,
        source: format!("file:{}", path.display()),
        turns,
    })
}

fn opencode_db_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("opencode").join("opencode.db");
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".local/share/opencode/opencode.db")
}

pub fn read_opencode_session() -> Option<ChatContext> {
    read_opencode_session_with_mtime().map(|(_, c)| c)
}

fn read_opencode_session_with_mtime() -> Option<(SystemTime, ChatContext)> {
    let db_path = opencode_db_path();
    if !db_path.is_file() {
        return None;
    }
    let mtime = fs::metadata(&db_path).ok()?.modified().ok()?;
    let ctx = parse_opencode_sqlite(&db_path)?;
    Some((mtime, ctx))
}

pub fn parse_opencode_sqlite(db_path: &Path) -> Option<ChatContext> {
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;

    let (session_id, directory): (String, Option<String>) = conn
        .query_row(
            "SELECT id, directory FROM session ORDER BY time_updated DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1).ok())),
        )
        .ok()?;

    let mut stmt = conn
        .prepare(
            "SELECT m.data, p.data              FROM message m              JOIN part p ON p.message_id = m.id              WHERE m.session_id = ?1              ORDER BY m.time_created DESC, p.time_created DESC              LIMIT 32",
        )
        .ok()?;

    let rows = stmt
        .query_map([&session_id], |row| {
            let msg_json: String = row.get(0)?;
            let part_json: String = row.get(1)?;
            Ok((msg_json, part_json))
        })
        .ok()?;

    let mut turns = Vec::new();
    for item in rows.flatten() {
        let Ok(msg_v) = serde_json::from_str::<Value>(&item.0) else {
            continue;
        };
        let Ok(part_v) = serde_json::from_str::<Value>(&item.1) else {
            continue;
        };
        if part_v.get("type").and_then(Value::as_str) != Some("text") {
            continue;
        }
        let Some(text) = part_v.get("text").and_then(Value::as_str) else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        let role = msg_v
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("user")
            .to_string();
        turns.push(ChatTurn {
            role,
            text: text.to_string(),
        });
    }

    if turns.is_empty() {
        return None;
    }
    turns.reverse();
    if turns.len() > 16 {
        turns = turns.split_off(turns.len() - 16);
    }
    Some(ChatContext {
        agent: "opencode".to_string(),
        session_id: Some(session_id),
        project_cwd: directory,
        source: format!("sqlite:{}", db_path.display()),
        turns,
    })
}

fn t3code_db_paths() -> Vec<PathBuf> {
    let base = if let Ok(custom) = std::env::var("T3CODE_HOME")
        && !custom.trim().is_empty()
    {
        PathBuf::from(custom)
    } else {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".t3")
    };
    vec![
        base.join("userdata/statev2.sqlite"),
        base.join("userdata/state.sqlite"),
        base.join("dev/statev2.sqlite"),
    ]
}

pub fn read_t3code_session() -> Option<ChatContext> {
    read_t3code_session_with_mtime().map(|(_, c)| c)
}

fn read_t3code_session_with_mtime() -> Option<(SystemTime, ChatContext)> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for path in t3code_db_paths() {
        if path.is_file()
            && let Ok(meta) = fs::metadata(&path)
            && let Ok(mtime) = meta.modified()
            && best.as_ref().is_none_or(|(b, _)| mtime > *b)
        {
            best = Some((mtime, path));
        }
    }
    let (mtime, path) = best?;
    let ctx = parse_t3code_sqlite(&path)?;
    Some((mtime, ctx))
}

/// Parse T3 Code's `statev2.sqlite` / `state.sqlite` (`projection_threads` + `projection_thread_messages`).
pub fn parse_t3code_sqlite(db_path: &Path) -> Option<ChatContext> {
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;

    let thread_id: String = conn
        .query_row(
            "SELECT thread_id FROM projection_threads ORDER BY updated_at DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .ok()?;

    let mut stmt = conn
        .prepare(
            "SELECT role, text FROM projection_thread_messages              WHERE thread_id = ?1 AND role IN ('user', 'assistant')              ORDER BY created_at DESC, message_id DESC              LIMIT 16",
        )
        .ok()?;

    let rows = stmt
        .query_map([&thread_id], |row| {
            let role: String = row.get(0)?;
            let text: String = row.get(1)?;
            Ok(ChatTurn { role, text })
        })
        .ok()?;

    let mut turns: Vec<ChatTurn> = rows
        .flatten()
        .filter(|t| !t.text.trim().is_empty())
        .collect();
    if turns.is_empty() {
        return None;
    }
    turns.reverse();
    Some(ChatContext {
        agent: "t3code".to_string(),
        session_id: Some(thread_id),
        project_cwd: None,
        source: format!("sqlite:{}", db_path.display()),
        turns,
    })
}

pub fn read_cursor_session() -> Option<ChatContext> {
    read_cursor_session_with_mtime().map(|(_, c)| c)
}

fn read_cursor_session_with_mtime() -> Option<(SystemTime, ChatContext)> {
    let projects = dirs::home_dir()?.join(".cursor/projects");
    let (path, mtime) = newest_file_matching(&projects, "", ".jsonl", 4)?;
    if !path.to_string_lossy().contains("agent-transcripts") {
        return None;
    }
    let ctx = parse_generic_jsonl(&path, "cursor", &format!("file:{}", path.display()))?;
    Some((mtime, ctx))
}

fn parse_generic_jsonl(path: &Path, agent: &str, source: &str) -> Option<ChatContext> {
    let raw = fs::read_to_string(path).ok()?;
    let mut turns = Vec::new();
    let mut cwd = None;

    for line in raw.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if cwd.is_none() {
            cwd = v
                .get("cwd")
                .or_else(|| v.get("workspace"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
        }
        let role = v
            .get("role")
            .and_then(Value::as_str)
            .or_else(|| v.pointer("/message/role").and_then(Value::as_str))
            .unwrap_or("user");
        let text = v
            .get("text")
            .and_then(Value::as_str)
            .or_else(|| v.get("prompt").and_then(Value::as_str))
            .map(ToOwned::to_owned)
            .or_else(|| extract_content_text(v.get("content")))
            .or_else(|| extract_content_text(v.pointer("/message/content")));

        if let Some(t) = text
            && !t.trim().is_empty()
        {
            turns.push(ChatTurn {
                role: role.to_string(),
                text: t,
            });
        }
    }

    if turns.is_empty() {
        return None;
    }
    if turns.len() > 16 {
        turns = turns.split_off(turns.len() - 16);
    }
    Some(ChatContext {
        agent: agent.to_string(),
        session_id: None,
        project_cwd: cwd,
        source: source.to_string(),
        turns,
    })
}

fn extract_content_text(val: Option<&Value>) -> Option<String> {
    let val = val?;
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    if let Some(arr) = val.as_array() {
        let parts: Vec<&str> = arr
            .iter()
            .filter_map(|item| {
                item.get("text")
                    .and_then(Value::as_str)
                    .or_else(|| item.as_str())
            })
            .filter(|s| !s.trim().is_empty())
            .collect();
        if !parts.is_empty() {
            return Some(parts.join("\n"));
        }
    }
    None
}

fn newest_file_matching(
    dir: &Path,
    prefix: &str,
    suffix: &str,
    max_depth: usize,
) -> Option<(PathBuf, SystemTime)> {
    if !dir.is_dir() || max_depth == 0 {
        return None;
    }
    let mut best: Option<(PathBuf, SystemTime)> = None;
    let Ok(entries) = fs::read_dir(dir) else {
        return None;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(cand) = newest_file_matching(&path, prefix, suffix, max_depth - 1)
                && best.as_ref().is_none_or(|(_, t)| cand.1 > *t)
            {
                best = Some(cand);
            }
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && name.starts_with(prefix)
            && name.ends_with(suffix)
            && let Ok(meta) = entry.metadata()
            && let Ok(mtime) = meta.modified()
            && best.as_ref().is_none_or(|(_, t)| mtime > *t)
        {
            best = Some((path, mtime));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codex_rollout_jsonl() {
        let tmp = std::env::temp_dir().join(format!("megacook-rollout-{}.jsonl", std::process::id()));
        let sample = r#"{"type":"session_meta","payload":{"id":"ses_123","cwd":"/tmp/demo"}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Let's fix the messy loading states in our checkout flow."}]}}
{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"I will inspect the checkout component."}]}}
"#;
        fs::write(&tmp, sample).unwrap();
        let ctx = parse_codex_rollout(&tmp).unwrap();
        assert_eq!(ctx.agent, "codex");
        assert_eq!(ctx.session_id.as_deref(), Some("ses_123"));
        assert_eq!(ctx.project_cwd.as_deref(), Some("/tmp/demo"));
        assert_eq!(ctx.turns.len(), 2);
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn parses_opencode_sqlite_schema() {
        let tmp = std::env::temp_dir().join(format!("megacook-oc-{}.db", std::process::id()));
        let _ = fs::remove_file(&tmp);
        let conn = Connection::open(&tmp).unwrap();
        conn.execute_batch(
            r#"CREATE TABLE session (id TEXT, directory TEXT, time_updated INTEGER);
             CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);
             CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);
             INSERT INTO session VALUES ('ses_oc1', '/workspace/game', 1000);
             INSERT INTO message VALUES ('msg_1', 'ses_oc1', 100, '{"role":"user"}');
             INSERT INTO part VALUES ('prt_1', 'msg_1', 'ses_oc1', 100, '{"type":"text","text":"The jump controls feel unresponsive"}');"#,
        )
        .unwrap();
        drop(conn);

        let ctx = parse_opencode_sqlite(&tmp).unwrap();
        assert_eq!(ctx.agent, "opencode");
        assert_eq!(ctx.project_cwd.as_deref(), Some("/workspace/game"));
        assert_eq!(ctx.turns.len(), 1);
        assert!(ctx.turns[0].text.contains("unresponsive"));
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn parses_t3code_sqlite_schema() {
        let tmp = std::env::temp_dir().join(format!("megacook-t3-{}.sqlite", std::process::id()));
        let _ = fs::remove_file(&tmp);
        let conn = Connection::open(&tmp).unwrap();
        conn.execute_batch(
            r#"CREATE TABLE projection_threads (thread_id TEXT, title TEXT, updated_at INTEGER);
             CREATE TABLE projection_thread_messages (message_id TEXT, thread_id TEXT, role TEXT, text TEXT, created_at INTEGER);
             INSERT INTO projection_threads VALUES ('thr_1', 'Shader work', 2000);
             INSERT INTO projection_thread_messages VALUES ('m1', 'thr_1', 'user', 'We need better lighting in the hallway', 100);
             INSERT INTO projection_thread_messages VALUES ('m2', 'thr_1', 'assistant', 'I will inspect the shader.', 200);"#,
        )
        .unwrap();
        drop(conn);

        let ctx = parse_t3code_sqlite(&tmp).unwrap();
        assert_eq!(ctx.agent, "t3code");
        assert_eq!(ctx.session_id.as_deref(), Some("thr_1"));
        assert_eq!(ctx.turns.len(), 2);
        assert!(ctx.turns[0].text.contains("lighting"));
        let _ = fs::remove_file(&tmp);
    }
}
