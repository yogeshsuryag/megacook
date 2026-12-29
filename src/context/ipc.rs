//! Local IPC channel between coding-agent hooks, PTY wrapper sessions, CLI control commands,
//! and the running megacook app.
//! - Unix (Linux/macOS): Unix domain socket at `$XDG_RUNTIME_DIR/megacook.sock` (or `/tmp/megacook-$USER.sock`).
//! - Windows: Loopback TCP on `127.0.0.1:43197` (override via `MEGACOOK_IPC_ADDR`).

use super::LiveContextStore;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HookContextMessage {
    pub agent: String,
    pub role: String,
    pub text: String,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub transcript_path: Option<String>,
}

/// Live prompt draft pushed from `megacook run <agent>` PTY wrapper (in-memory only, never logged).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PtyDraftMessage {
    pub session_id: String,
    pub agent: String,
    pub text: String,
    #[serde(default)]
    pub caret_offset: Option<usize>,
    #[serde(default = "default_true")]
    pub active: bool,
}

fn default_true() -> bool {
    true
}

/// Active suggestion returned over IPC to a `megacook run` PTY wrapper for instant Tab-to-accept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PtySuggestionReply {
    pub vague_phrase: String,
    pub suggested_term: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ControlCommand {
    AcceptTop,
    DismissTop,
    AddTopToVocab,
    TogglePause,
    ToggleActionMenu,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum IpcEnvelope {
    Hook(HookContextMessage),
    Command { command: ControlCommand },
    PtyDraft(PtyDraftMessage),
    QueryPtySuggestion { session_id: String },
}

#[cfg(unix)]
pub fn ipc_socket_path() -> std::path::PathBuf {
    if let Ok(custom) = std::env::var("MEGACOOK_IPC_SOCKET")
        && !custom.trim().is_empty()
    {
        return std::path::PathBuf::from(custom);
    }
    if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR")
        && !dir.trim().is_empty()
    {
        return std::path::PathBuf::from(dir).join("megacook.sock");
    }
    let user = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
    std::env::temp_dir().join(format!("megacook-{user}.sock"))
}

#[cfg(windows)]
pub fn windows_ipc_addr() -> String {
    if let Ok(custom) = std::env::var("MEGACOOK_IPC_ADDR")
        && !custom.trim().is_empty()
    {
        return custom;
    }
    "127.0.0.1:43197".to_string()
}

pub fn parse_line(line: &str) -> Option<IpcEnvelope> {
    if let Ok(env) = serde_json::from_str::<IpcEnvelope>(line) {
        return Some(env);
    }
    serde_json::from_str::<HookContextMessage>(line)
        .ok()
        .map(IpcEnvelope::Hook)
}

pub type PtySuggestionQueryFn = Arc<dyn Fn(&str) -> Option<PtySuggestionReply> + Send + Sync>;

pub struct IpcCallbacks {
    pub on_hook: Arc<dyn Fn() + Send + Sync>,
    pub on_command: Arc<dyn Fn(ControlCommand) + Send + Sync>,
    pub on_pty_draft: Arc<dyn Fn(PtyDraftMessage) + Send + Sync>,
    pub query_pty_suggestion: PtySuggestionQueryFn,
}

impl Default for IpcCallbacks {
    fn default() -> Self {
        Self {
            on_hook: Arc::new(|| {}),
            on_command: Arc::new(|_| {}),
            on_pty_draft: Arc::new(|_| {}),
            query_pty_suggestion: Arc::new(|_| None),
        }
    }
}

fn handle_stream<R: std::io::Read, W: Write>(
    reader: R,
    mut writer: W,
    store: &LiveContextStore,
    cb: &IpcCallbacks,
) {
    let buf = BufReader::new(reader);
    for line in buf.lines().map_while(Result::ok) {
        match parse_line(&line) {
            Some(IpcEnvelope::Hook(msg)) => {
                store.push_hook_event(msg);
                (cb.on_hook)();
            }
            Some(IpcEnvelope::Command { command }) => {
                (cb.on_command)(command);
            }
            Some(IpcEnvelope::PtyDraft(draft)) => {
                (cb.on_pty_draft)(draft);
            }
            Some(IpcEnvelope::QueryPtySuggestion { session_id }) => {
                let reply = (cb.query_pty_suggestion)(&session_id);
                if let Ok(json) = serde_json::to_string(&reply) {
                    let _ = writer.write_all(format!("{json}\n").as_bytes());
                    let _ = writer.flush();
                }
            }
            None => {}
        }
    }
}

/// Start the background IPC listener thread (best-effort; never panics).
pub fn start_listener(store: LiveContextStore) {
    start_listener_full(store, IpcCallbacks::default());
}

/// Start the background IPC listener thread with hook and command callbacks.
pub fn start_listener_with_callbacks(
    store: LiveContextStore,
    on_hook: Arc<dyn Fn() + Send + Sync>,
    on_command: Arc<dyn Fn(ControlCommand) + Send + Sync>,
) {
    start_listener_full(
        store,
        IpcCallbacks {
            on_hook,
            on_command,
            ..IpcCallbacks::default()
        },
    );
}

/// Start the background IPC listener thread with full hook, command, and PTY draft callbacks.
pub fn start_listener_full(store: LiveContextStore, cb: IpcCallbacks) {
    std::thread::spawn(move || {
        #[cfg(unix)]
        {
            use std::os::unix::net::UnixListener;
            let path = ipc_socket_path();
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::remove_file(&path);
            let Ok(listener) = UnixListener::bind(&path) else {
                return;
            };
            for stream in listener.incoming().flatten() {
                if let Ok(writer) = stream.try_clone() {
                    handle_stream(stream, writer, &store, &cb);
                }
            }
        }
        #[cfg(windows)]
        {
            use std::net::TcpListener;
            let addr = windows_ipc_addr();
            let Ok(listener) = TcpListener::bind(&addr) else {
                return;
            };
            for stream in listener.incoming().flatten() {
                if let Ok(writer) = stream.try_clone() {
                    handle_stream(stream, writer, &store, &cb);
                }
            }
        }
    });
}

fn send_envelope(envelope: &IpcEnvelope) -> Result<(), String> {
    let payload = serde_json::to_string(envelope).map_err(|e| e.to_string())? + "\n";

    #[cfg(unix)]
    {
        use std::os::unix::net::UnixStream;
        let path = ipc_socket_path();
        let mut stream = UnixStream::connect(&path).map_err(|e| {
            format!(
                "Could not connect to running megacook instance at {}: {e}",
                path.display()
            )
        })?;
        let _ = stream.set_write_timeout(Some(Duration::from_millis(50)));
        stream
            .write_all(payload.as_bytes())
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    #[cfg(windows)]
    {
        use std::net::TcpStream;
        let addr = windows_ipc_addr();
        let mut stream = TcpStream::connect(&addr)
            .map_err(|e| format!("Could not connect to running megacook instance at {addr}: {e}"))?;
        let _ = stream.set_write_timeout(Some(Duration::from_millis(50)));
        stream
            .write_all(payload.as_bytes())
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// Send one hook context message to the running megacook overlay (fail-open).
pub fn send_hook_context(msg: &HookContextMessage) -> Result<(), String> {
    send_envelope(&IpcEnvelope::Hook(msg.clone()))
}

/// Send a control command (`megacook accept`, `megacook dismiss`, etc.) to the running overlay.
pub fn send_control_command(command: ControlCommand) -> Result<(), String> {
    send_envelope(&IpcEnvelope::Command { command })
}

/// Push a live PTY prompt draft from `megacook run <agent>` to the running megacook overlay.
pub fn send_pty_draft(msg: &PtyDraftMessage) -> Result<(), String> {
    send_envelope(&IpcEnvelope::PtyDraft(msg.clone()))
}

/// Ask the running megacook overlay for the active suggestion on `session_id` (fast 40ms timeout).
pub fn query_pty_suggestion(session_id: &str) -> Option<PtySuggestionReply> {
    let payload = serde_json::to_string(&IpcEnvelope::QueryPtySuggestion {
        session_id: session_id.to_string(),
    })
    .ok()?
        + "\n";

    #[cfg(unix)]
    {
        use std::os::unix::net::UnixStream;
        let mut stream = UnixStream::connect(ipc_socket_path()).ok()?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(40)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(40)));
        stream.write_all(payload.as_bytes()).ok()?;
        let _ = stream.flush();
        let mut line = String::new();
        let mut reader = BufReader::new(stream);
        reader.read_line(&mut line).ok()?;
        serde_json::from_str::<Option<PtySuggestionReply>>(line.trim()).ok()?
    }

    #[cfg(windows)]
    {
        use std::net::TcpStream;
        let mut stream = TcpStream::connect(windows_ipc_addr()).ok()?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(40)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(40)));
        stream.write_all(payload.as_bytes()).ok()?;
        let _ = stream.flush();
        let mut line = String::new();
        let mut reader = BufReader::new(stream);
        reader.read_line(&mut line).ok()?;
        serde_json::from_str::<Option<PtySuggestionReply>>(line.trim()).ok()?
    }
}
