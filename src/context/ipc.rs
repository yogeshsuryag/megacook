//! Local IPC channel between coding-agent hooks, CLI control commands, and the running megacook app.
//! - Unix (Linux/macOS): Unix domain socket at `$XDG_RUNTIME_DIR/megacook.sock` (or `/tmp/megacook-$UID.sock`).
//! - Windows: Loopback TCP on `127.0.0.1:43197`.

use super::LiveContextStore;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::sync::Arc;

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
const WINDOWS_IPC_ADDR: &str = "127.0.0.1:43197";

fn parse_line(line: &str) -> Option<IpcEnvelope> {
    if let Ok(env) = serde_json::from_str::<IpcEnvelope>(line) {
        return Some(env);
    }
    // Backward compatibility for bare HookContextMessage JSON.
    serde_json::from_str::<HookContextMessage>(line)
        .ok()
        .map(IpcEnvelope::Hook)
}

fn dispatch_line(
    line: &str,
    store: &LiveContextStore,
    on_hook: &Arc<dyn Fn() + Send + Sync>,
    on_command: &Arc<dyn Fn(ControlCommand) + Send + Sync>,
) {
    match parse_line(line) {
        Some(IpcEnvelope::Hook(msg)) => {
            store.push_hook_event(msg);
            (on_hook)();
        }
        Some(IpcEnvelope::Command { command }) => {
            (on_command)(command);
        }
        None => {}
    }
}

/// Start the background IPC listener thread (best-effort; never panics).
pub fn start_listener(store: LiveContextStore) {
    start_listener_with_callbacks(store, Arc::new(|| {}), Arc::new(|_| {}));
}

/// Start the background IPC listener thread with wake/command callbacks.
pub fn start_listener_with_callbacks(
    store: LiveContextStore,
    on_hook: Arc<dyn Fn() + Send + Sync>,
    on_command: Arc<dyn Fn(ControlCommand) + Send + Sync>,
) {
    std::thread::spawn(move || {
        #[cfg(unix)]
        {
            use std::os::unix::net::UnixListener;
            let path = ipc_socket_path();
            let _ = std::fs::remove_file(&path);
            let Ok(listener) = UnixListener::bind(&path) else {
                return;
            };
            for stream in listener.incoming().flatten() {
                let reader = BufReader::new(stream);
                for line in reader.lines().map_while(Result::ok) {
                    dispatch_line(&line, &store, &on_hook, &on_command);
                }
            }
        }
        #[cfg(windows)]
        {
            use std::net::TcpListener;
            let Ok(listener) = TcpListener::bind(WINDOWS_IPC_ADDR) else {
                return;
            };
            for stream in listener.incoming().flatten() {
                let reader = BufReader::new(stream);
                for line in reader.lines().map_while(Result::ok) {
                    dispatch_line(&line, &store, &on_hook, &on_command);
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
        stream
            .write_all(payload.as_bytes())
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    #[cfg(windows)]
    {
        use std::net::TcpStream;
        let mut stream = TcpStream::connect(WINDOWS_IPC_ADDR)
            .map_err(|e| format!("Could not connect to running megacook instance: {e}"))?;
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
