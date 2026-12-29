//! Authenticated local IPC channel between coding-agent hooks, PTY wrapper sessions,
//! CLI control commands, and the running megacook app.
//! - Unix (Linux/macOS): Unix domain socket (0600 perms in 0700 parent dir) + per-user 256-bit token.
//! - Windows: Loopback TCP on `127.0.0.1:43197` (override via `MEGACOOK_IPC_ADDR`) authenticated
//!   with a per-user random 256-bit token stored in `<app_data_dir>/ipc.token`.

use super::LiveContextStore;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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
    /// Authenticated per-session callback endpoint for daemon -> wrapper replacements.
    #[serde(default)]
    pub reply_endpoint: Option<String>,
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

/// Replacement request sent from the GUI daemon back to a `megacook run` PTY wrapper when the
/// user clicks Replace or presses Ctrl+Alt+Enter in the overlay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PtyApplyReplacement {
    pub session_id: String,
    pub expected_draft: String,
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
    OpenVocab,
    OpenSettings,
    Quit,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum IpcEnvelope {
    Hook(HookContextMessage),
    Command { command: ControlCommand },
    PtyDraft(PtyDraftMessage),
    QueryPtySuggestion { session_id: String },
    ApplyPtyReplacement(PtyApplyReplacement),
    Ping,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct AuthenticatedEnvelope {
    auth_token: String,
    #[serde(flatten)]
    envelope: IpcEnvelope,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CallbackAck {
    ok: bool,
    #[serde(default)]
    message: Option<String>,
}

pub fn ipc_token_path() -> PathBuf {
    if let Ok(custom) = std::env::var("MEGACOOK_IPC_TOKEN_FILE")
        && !custom.trim().is_empty()
    {
        return PathBuf::from(custom);
    }
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("megacook").join("ipc.token")
}

fn generate_random_token() -> String {
    let mut bytes = [0u8; 32];
    #[cfg(unix)]
    {
        if let Ok(mut f) = std::fs::File::open("/dev/urandom")
            && f.read_exact(&mut bytes).is_ok()
        {
            return bytes.iter().map(|b| format!("{b:02x}")).collect();
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    let addr = (&bytes as *const [u8; 32] as usize) as u128;
    let mut state = now ^ (pid.wrapping_shl(32)) ^ addr.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for chunk in bytes.chunks_mut(8) {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let v = (state >> 64) as u64 ^ (state as u64);
        chunk.copy_from_slice(&v.to_le_bytes());
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() || ab.is_empty() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(unix)]
fn set_unix_mode(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

/// Load or create the per-user 256-bit IPC authentication token (mode 0600 on Unix).
pub fn load_or_create_ipc_token() -> Result<String, String> {
    let path = ipc_token_path();
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let trimmed = existing.trim();
        if trimmed.len() >= 32 {
            #[cfg(unix)]
            set_unix_mode(&path, 0o600);
            return Ok(trimmed.to_string());
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create ipc token dir: {e}"))?;
        #[cfg(unix)]
        set_unix_mode(parent, 0o700);
    }
    let token = generate_random_token();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| format!("failed to create ipc token file: {e}"))?;
        f.write_all(token.as_bytes())
            .map_err(|e| format!("failed to write ipc token: {e}"))?;
        set_unix_mode(&path, 0o600);
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&path, token.as_bytes())
            .map_err(|e| format!("failed to write ipc token: {e}"))?;
    }
    Ok(token)
}

#[cfg(unix)]
pub fn ipc_socket_path() -> PathBuf {
    if let Ok(custom) = std::env::var("MEGACOOK_IPC_SOCKET")
        && !custom.trim().is_empty()
    {
        return PathBuf::from(custom);
    }
    if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR")
        && !dir.trim().is_empty()
    {
        return PathBuf::from(dir).join("megacook.sock");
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
    if let Ok(auth) = serde_json::from_str::<AuthenticatedEnvelope>(line) {
        return Some(auth.envelope);
    }
    if let Ok(env) = serde_json::from_str::<IpcEnvelope>(line) {
        return Some(env);
    }
    serde_json::from_str::<HookContextMessage>(line)
        .ok()
        .map(IpcEnvelope::Hook)
}

fn parse_authenticated_line(line: &str, expected_token: &str) -> Option<IpcEnvelope> {
    let auth = serde_json::from_str::<AuthenticatedEnvelope>(line).ok()?;
    if !constant_time_eq(&auth.auth_token, expected_token) {
        return None;
    }
    Some(auth.envelope)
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

fn handle_stream<R: Read, W: Write>(
    reader: R,
    mut writer: W,
    expected_token: &str,
    store: &LiveContextStore,
    cb: &IpcCallbacks,
) {
    let buf = BufReader::new(reader);
    for line in buf.lines().map_while(Result::ok) {
        match parse_authenticated_line(&line, expected_token) {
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
            Some(IpcEnvelope::Ping) => {
                let _ = writer.write_all(b"pong\n");
                let _ = writer.flush();
            }
            Some(IpcEnvelope::ApplyPtyReplacement(_)) | None => {}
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
        let Ok(token) = load_or_create_ipc_token() else {
            return;
        };
        #[cfg(unix)]
        {
            use std::os::unix::net::UnixListener;
            let path = ipc_socket_path();
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
                set_unix_mode(parent, 0o700);
            }
            let _ = std::fs::remove_file(&path);
            let Ok(listener) = UnixListener::bind(&path) else {
                return;
            };
            set_unix_mode(&path, 0o600);
            for stream in listener.incoming().flatten() {
                if let Ok(writer) = stream.try_clone() {
                    handle_stream(stream, writer, &token, &store, &cb);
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
                    handle_stream(stream, writer, &token, &store, &cb);
                }
            }
        }
    });
}

fn send_envelope(envelope: &IpcEnvelope) -> Result<(), String> {
    let auth_token = load_or_create_ipc_token()?;
    let payload = serde_json::to_string(&AuthenticatedEnvelope {
        auth_token,
        envelope: envelope.clone(),
    })
    .map_err(|e| e.to_string())?
        + "\n";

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
        let _ = stream.set_write_timeout(Some(Duration::from_millis(80)));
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
        let _ = stream.set_write_timeout(Some(Duration::from_millis(80)));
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

/// Ask the running megacook overlay for the active suggestion on `session_id` (fast 60ms timeout).
pub fn query_pty_suggestion(session_id: &str) -> Option<PtySuggestionReply> {
    let auth_token = load_or_create_ipc_token().ok()?;
    let payload = serde_json::to_string(&AuthenticatedEnvelope {
        auth_token,
        envelope: IpcEnvelope::QueryPtySuggestion {
            session_id: session_id.to_string(),
        },
    })
    .ok()?
        + "\n";

    #[cfg(unix)]
    {
        use std::os::unix::net::UnixStream;
        let mut stream = UnixStream::connect(ipc_socket_path()).ok()?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(60)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(60)));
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
        let _ = stream.set_read_timeout(Some(Duration::from_millis(60)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(60)));
        stream.write_all(payload.as_bytes()).ok()?;
        let _ = stream.flush();
        let mut line = String::new();
        let mut reader = BufReader::new(stream);
        reader.read_line(&mut line).ok()?;
        serde_json::from_str::<Option<PtySuggestionReply>>(line.trim()).ok()?
    }
}

/// Per-session authenticated callback server inside `megacook run` so the GUI daemon can apply
/// replacements when the user clicks Replace or presses Ctrl+Alt+Enter in the overlay.
pub struct PtyCallbackHandle {
    pub endpoint: String,
    stop: Arc<AtomicBool>,
    #[cfg(unix)]
    path: PathBuf,
}

impl Drop for PtyCallbackHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        #[cfg(unix)]
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn handle_pty_callback<S: Read + Write>(
    mut stream: S,
    expected_token: &str,
    handler: &Arc<dyn Fn(PtyApplyReplacement) -> Result<(), String> + Send + Sync>,
) {
    let mut line = String::new();
    {
        let mut reader = BufReader::new(&mut stream);
        let _ = reader.read_line(&mut line);
    }
    let ack = match parse_authenticated_line(line.trim(), expected_token) {
        Some(IpcEnvelope::ApplyPtyReplacement(req)) => match handler(req) {
            Ok(()) => CallbackAck {
                ok: true,
                message: None,
            },
            Err(err) => CallbackAck {
                ok: false,
                message: Some(err),
            },
        },
        _ => CallbackAck {
            ok: false,
            message: Some("unauthorized or invalid PTY callback request".to_string()),
        },
    };
    if let Ok(json) = serde_json::to_string(&ack) {
        let _ = stream.write_all(format!("{json}\n").as_bytes());
        let _ = stream.flush();
    }
}

#[cfg(unix)]
pub fn start_pty_callback_server(
    session_id: &str,
    handler: Arc<dyn Fn(PtyApplyReplacement) -> Result<(), String> + Send + Sync>,
) -> Option<PtyCallbackHandle> {
    use std::os::unix::net::UnixListener;
    let token = load_or_create_ipc_token().ok()?;
    let base = ipc_socket_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("megacook"));
    let _ = std::fs::create_dir_all(&base);
    set_unix_mode(&base, 0o700);
    let safe_id: String = session_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let path = base.join(format!("megacook-pty-{safe_id}.sock"));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).ok()?;
    set_unix_mode(&path, 0o600);
    let _ = listener.set_nonblocking(true);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    std::thread::spawn(move || {
        while !stop_bg.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                    handle_pty_callback(stream, &token, &handler);
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
    });
    Some(PtyCallbackHandle {
        endpoint: path.display().to_string(),
        stop,
        path,
    })
}

#[cfg(windows)]
pub fn start_pty_callback_server(
    _session_id: &str,
    handler: Arc<dyn Fn(PtyApplyReplacement) -> Result<(), String> + Send + Sync>,
) -> Option<PtyCallbackHandle> {
    use std::net::TcpListener;
    let token = load_or_create_ipc_token().ok()?;
    let listener = TcpListener::bind("127.0.0.1:0").ok()?;
    let local_addr = listener.local_addr().ok()?;
    let _ = listener.set_nonblocking(true);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    std::thread::spawn(move || {
        while !stop_bg.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                    handle_pty_callback(stream, &token, &handler);
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
    });
    Some(PtyCallbackHandle {
        endpoint: local_addr.to_string(),
        stop,
    })
}

/// Send an authenticated `PtyApplyReplacement` request from the GUI daemon to a `megacook run`
/// wrapper's callback endpoint.
pub fn send_pty_apply_replacement(
    endpoint: &str,
    req: &PtyApplyReplacement,
) -> Result<(), String> {
    let auth_token = load_or_create_ipc_token()?;
    let payload = serde_json::to_string(&AuthenticatedEnvelope {
        auth_token,
        envelope: IpcEnvelope::ApplyPtyReplacement(req.clone()),
    })
    .map_err(|e| e.to_string())?
        + "\n";

    #[cfg(unix)]
    let mut stream = {
        use std::os::unix::net::UnixStream;
        UnixStream::connect(endpoint)
            .map_err(|e| format!("Could not reach PTY session at {endpoint}: {e}"))?
    };
    #[cfg(windows)]
    let mut stream = {
        use std::net::TcpStream;
        TcpStream::connect(endpoint)
            .map_err(|e| format!("Could not reach PTY session at {endpoint}: {e}"))?
    };

    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    stream
        .write_all(payload.as_bytes())
        .map_err(|e| format!("Failed sending PTY replacement: {e}"))?;
    let _ = stream.flush();

    let mut line = String::new();
    let mut reader = BufReader::new(stream);
    let _ = reader.read_line(&mut line);
    let ack = serde_json::from_str::<CallbackAck>(line.trim())
        .map_err(|e| format!("Invalid PTY callback ack: {e}"))?;
    if ack.ok {
        Ok(())
    } else {
        Err(ack
            .message
            .unwrap_or_else(|| "PTY session rejected replacement".to_string()))
    }
}

/// Fast authenticated ping to verify whether a live megacook background instance is listening
/// (returns false for stale socket files or unauthenticated listeners).
pub fn ping_running_instance() -> bool {
    let Ok(auth_token) = load_or_create_ipc_token() else {
        return false;
    };
    let Ok(mut payload) = serde_json::to_string(&AuthenticatedEnvelope {
        auth_token,
        envelope: IpcEnvelope::Ping,
    }) else {
        return false;
    };
    payload.push('\n');

    #[cfg(unix)]
    {
        use std::os::unix::net::UnixStream;
        let Ok(mut stream) = UnixStream::connect(ipc_socket_path()) else {
            return false;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_millis(120)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(120)));
        if stream.write_all(payload.as_bytes()).is_err() {
            return false;
        }
        let _ = stream.flush();
        let mut line = String::new();
        let mut reader = BufReader::new(stream);
        reader.read_line(&mut line).is_ok() && line.trim() == "pong"
    }

    #[cfg(windows)]
    {
        use std::net::TcpStream;
        let Ok(mut stream) = TcpStream::connect(windows_ipc_addr()) else {
            return false;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_millis(120)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(120)));
        if stream.write_all(payload.as_bytes()).is_err() {
            return false;
        }
        let _ = stream.flush();
        let mut line = String::new();
        let mut reader = BufReader::new(stream);
        reader.read_line(&mut line).is_ok() && line.trim() == "pong"
    }
}
