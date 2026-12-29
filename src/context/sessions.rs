//! Local session and transcript readers for supported coding agents:
//! - Codex: ~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl (and history.jsonl)
//! - OpenCode: ~/.local/share/opencode/opencode.db (SQLite session/message/part)
//! - Cursor: ~/.cursor/projects/*/agent-transcripts/*.jsonl
//! - Grok Build: ~/.grok/sessions/*.jsonl
//! - Antigravity (agy): ~/.gemini/antigravity/
//! - T3 Code: ~/.t3code / falls back to underlying Codex/agent session

use super::{ChatContext, ChatTurn};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub fn read_latest_session(agent_hint: Option<&str>) -> Option<ChatContext> {
    let normalized = agent_hint.map(|s| s.to_lowercase());
    match normalized.as_deref() {
        Some("codex") => read_codex_session(),
        Some("opencode") => read_opencode_session(),
        Some("cursor") => read_cursor_session(),
        Some("grok-build") | Some("grok") => read_grok_session(),
        Some("antigravity") | Some("agy") => read_antigravity_session(),
        Some("t3code") | Some("t3-code") => read_t3code_session().or_else(read_codex_session),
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
    if let Some((m, c)) = read_cursor_session_with_mtime() {
        candidates.push((m, c));
    }
    if let Some((m, c)) = read_grok_session_with_mtime() {
        candidates.push((m, c));
    }
    if let Some((m, c)) = read_antigravity_session_with_mtime() {
        candidates.push((m, c));
    }
    candidates.sort_by_key(|(m, _)| *m);
    candidates.pop().map(|(_, c)| c)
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
    // Fallback: ~/.codex/history.jsonl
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
        .join(".local")
        .join("share")
        .join("opencode")
        .join("opencode.db")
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
    let _ = conn.busy_timeout(std::time::Duration::from_millis(200));

    let (session_id, directory): (String, Option<String>) = conn
        .query_row(
            "SELECT id, directory FROM session ORDER BY time_updated DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1).ok())),
        )
        .ok()?;

    let mut stmt = conn
        .prepare(
            "SELECT m.data, p.data
             FROM message m
             JOIN part p ON p.message_id = m.id
             WHERE m.session_id = ?1
             ORDER BY m.time_created DESC, p.time_created DESC
             LIMIT 32",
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
    for row in rows.flatten() {
        let Ok(msg_v) = serde_json::from_str::<Value>(&row.0) else {
            continue;
        };
        let Ok(part_v) = serde_json::from_str::<Value>(&row.1) else {
            continue;
        };
        if part_v.get("type").and_then(Value::as_str) != Some("text") {
            continue;
        }
        let Some(text) = part_v.get("text").and_then(Value::as_str) else {
            continue;
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let role = msg_v
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("user")
            .to_string();
        turns.push(ChatTurn {
            role,
            text: trimmed.chars().take(600).collect(),
        });
    }

    if turns.is_empty() {
        return None;
    }
    turns.reverse();
    Some(ChatContext {
        agent: "opencode".to_string(),
        session_id: Some(session_id),
        project_cwd: directory,
        source: format!("sqlite:{}", db_path.display()),
        turns,
    })
}

pub fn read_cursor_session() -> Option<ChatContext> {
    read_cursor_session_with_mtime().map(|(_, c)| c)
}

fn read_cursor_session_with_mtime() -> Option<(SystemTime, ChatContext)> {
    let projects = dirs::home_dir()?.join(".cursor").join("projects");
    let (path, mtime) = newest_file_matching(&projects, "", ".jsonl", 4)?;
    let ctx = parse_generic_jsonl(&path, "cursor", "cursor-transcript")?;
    Some((mtime, ctx))
}

fn read_grok_session() -> Option<ChatContext> {
    read_grok_session_with_mtime().map(|(_, c)| c)
}

fn read_grok_session_with_mtime() -> Option<(SystemTime, ChatContext)> {
    let root = dirs::home_dir()?.join(".grok");
    let (path, mtime) = newest_file_matching(&root, "", ".jsonl", 3)?;
    let ctx = parse_generic_jsonl(&path, "grok-build", "grok-session")?;
    Some((mtime, ctx))
}

fn read_antigravity_session() -> Option<ChatContext> {
    read_antigravity_session_with_mtime().map(|(_, c)| c)
}

fn read_antigravity_session_with_mtime() -> Option<(SystemTime, ChatContext)> {
    let root = dirs::home_dir()?.join(".gemini").join("antigravity");
    let (path, mtime) = newest_file_matching(&root, "", ".jsonl", 3)?;
    let ctx = parse_generic_jsonl(&path, "antigravity", "antigravity-session")?;
    Some((mtime, ctx))
}

fn read_t3code_session() -> Option<ChatContext> {
    let root = dirs::home_dir()?.join(".t3code");
    let (path, _) = newest_file_matching(&root, "", ".jsonl", 3)?;
    parse_generic_jsonl(&path, "t3code", "t3code-session")
}

fn parse_generic_jsonl(path: &Path, agent: &str, source_tag: &str) -> Option<ChatContext> {
    let raw = fs::read_to_string(path).ok()?;
    let mut turns = Vec::new();
    for line in raw.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let role = v
            .get("role")
            .and_then(Value::as_str)
            .or_else(|| v.pointer("/message/role").and_then(Value::as_str))
            .unwrap_or("user");
        let text = extract_content_text(v.get("content"))
            .or_else(|| extract_content_text(v.pointer("/message/content")))
            .or_else(|| v.get("prompt").and_then(Value::as_str).map(ToOwned::to_owned))
            .or_else(|| v.get("text").and_then(Value::as_str).map(ToOwned::to_owned));
        if let Some(t) = text {
            let trimmed = t.trim();
            if !trimmed.is_empty() {
                turns.push(ChatTurn {
                    role: role.to_string(),
                    text: trimmed.chars().take(600).collect(),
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
        agent: agent.to_string(),
        session_id: path.file_stem().map(|s| s.to_string_lossy().to_string()),
        project_cwd: None,
        source: format!("{source_tag}:{}", path.display()),
        turns,
    })
}

fn extract_content_text(val: Option<&Value>) -> Option<String> {
    let val = val?;
    if let Some(s) = val.as_str() {
        let t = s.trim();
        return (!t.is_empty()).then(|| t.to_string());
    }
    if let Some(arr) = val.as_array() {
        let joined = arr
            .iter()
            .filter_map(|item| {
                item.get("text")
                    .and_then(Value::as_str)
                    .or_else(|| item.get("input_text").and_then(Value::as_str))
            })
            .collect::<Vec<_>>()
            .join("\n");
        let t = joined.trim();
        return (!t.is_empty()).then(|| t.to_string());
    }
    None
}

fn newest_file_matching(
    root: &Path,
    prefix: &str,
    suffix: &str,
    max_depth: usize,
) -> Option<(PathBuf, SystemTime)> {
    if !root.is_dir() {
        return None;
    }
    let mut best: Option<(PathBuf, SystemTime)> = None;
    walk_newest(root, prefix, suffix, max_depth, &mut best);
    best
}

fn walk_newest(
    dir: &Path,
    prefix: &str,
    suffix: &str,
    depth: usize,
    best: &mut Option<(PathBuf, SystemTime)>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() && depth > 0 {
            walk_newest(&path, prefix, suffix, depth - 1, best);
        } else if ft.is_file() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(prefix)
                && name.ends_with(suffix)
                && let Ok(meta) = entry.metadata()
                && let Ok(mtime) = meta.modified()
                && best.as_ref().is_none_or(|(_, b)| mtime > *b)
            {
                *best = Some((path, mtime));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codex_rollout_jsonl() {
        let tmp = std::env::temp_dir().join(format!("megacook-codex-{}.jsonl", std::process::id()));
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
}
