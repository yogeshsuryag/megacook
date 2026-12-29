//! Local IPC channel for streaming chat context from fail-open agent hooks
//! to the running megacook native app.
//! - Linux & macOS: Unix domain socket at ~/.config/megacook/megacook.sock (0600)
//! - Windows: local loopback TCP on 127.0.0.1 with ephemeral port recorded in ~/.config/megacook/ipc.port

use crate::context::LiveContextStore;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HookContextMessage {
    pub agent: String,
    pub role: String,
    pub text: String,
    #[serde(default)]
    pub cwd: Option<String>,
}

pub fn ipc_endpoint_path() -> PathBuf {
    #[cfg(unix)]
    {
        crate::vocab::config_dir().join("megacook.sock")
    }
    #[cfg(not(unix))]
    {
        crate::vocab::config_dir().join("ipc.port")
    }
}

/// Start the background IPC listener thread that feeds incoming hook turns into `store`.
pub fn start_listener(store: LiveContextStore) {
    #[cfg(unix)]
    start_unix_listener(store);
    #[cfg(not(unix))]
    start_windows_listener(store);
}

#[cfg(unix)]
fn start_unix_listener(store: LiveContextStore) {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    let sock_path = ipc_endpoint_path();
    if let Some(parent) = sock_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::remove_file(&sock_path);

    let Ok(listener) = UnixListener::bind(&sock_path) else {
        return;
    };
    let _ = std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o600));

    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            if reader.read_line(&mut line).is_ok()
                && let Ok(msg) = serde_json::from_str::<HookContextMessage>(line.trim())
            {
                store.push_hook_event(msg);
            }
        }
    });
}

#[cfg(not(unix))]
fn start_windows_listener(store: LiveContextStore) {
    use std::net::TcpListener;

    let port_file = ipc_endpoint_path();
    if let Some(parent) = port_file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
        return;
    };
    if let Ok(addr) = listener.local_addr() {
        let _ = std::fs::write(&port_file, addr.port().to_string());
    }
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            if reader.read_line(&mut line).is_ok()
                && let Ok(msg) = serde_json::from_str::<HookContextMessage>(line.trim())
            {
                store.push_hook_event(msg);
            }
        }
    });
}

/// Fail-open client send used by `megacook hook <agent>`.
/// Returns Ok(()) if delivered, Err(_) if the app isn't running (callers ignore errors).
pub fn send_hook_context(msg: &HookContextMessage) -> std::io::Result<()> {
    let payload = serde_json::to_string(msg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

    #[cfg(unix)]
    {
        use std::os::unix::net::UnixStream;
        let mut stream = UnixStream::connect(ipc_endpoint_path())?;
        let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(200)));
        writeln!(stream, "{payload}")?;
        Ok(())
    }

    #[cfg(not(unix))]
    {
        use std::net::TcpStream;
        let port_str = std::fs::read_to_string(ipc_endpoint_path())?;
        let port: u16 = port_str
            .trim()
            .parse()
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let mut stream = TcpStream::connect(("127.0.0.1", port))?;
        let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(200)));
        writeln!(stream, "{payload}")?;
        Ok(())
    }
}
