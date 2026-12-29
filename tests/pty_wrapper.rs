//! End-to-end integration test for `megacook run <agent>` wrapping a real fake TUI process
//! inside a pseudo-terminal on Linux.
#![cfg(target_os = "linux")]

use megacook::context::LiveContextStore;
use megacook::context::ipc::{IpcCallbacks, PtyDraftMessage, start_listener_full};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::fs;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[test]
fn pty_wrapper_streams_draft_over_ipc_accepts_on_tab_passes_through_and_propagates_exit_code() {
    let tmp = std::env::temp_dir().join(format!("megacook-pty-e2e-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let sock_path = tmp.join("megacook.sock");
    let log_path = tmp.join("submitted.txt");
    let fake_tui_path = tmp.join("fake_tui.py");

    // Minimal raw-mode fake TUI agent that renders `> <buf>`, handles Backspace (0x7f),
    // logs submitted lines + raw Tab passthrough to `submitted.txt`, and exits 42 on `EXIT`.
    let py = r#"import os, sys, tty, termios
log_path = sys.argv[1]
fd = sys.stdin.fileno()
old = termios.tcgetattr(fd)
tty.setraw(fd)
buf = []
def redraw():
    sys.stdout.write("\r\x1b[2K> " + "".join(buf))
    sys.stdout.flush()
try:
    redraw()
    while True:
        ch = os.read(fd, 1)
        if not ch:
            break
        b = ch[0]
        if b in (13, 10):
            line = "".join(buf)
            with open(log_path, "a") as f:
                f.write("LINE:" + line + "\n")
            if line == "EXIT":
                sys.stdout.write("\r\nbye\r\n")
                sys.stdout.flush()
                sys.exit(42)
            buf.clear()
            sys.stdout.write("\r\n")
            redraw()
        elif b in (127, 8):
            if buf:
                buf.pop()
            redraw()
        elif b == 9:
            with open(log_path, "a") as f:
                f.write("RAW_TAB\n")
        else:
            buf.append(ch.decode("utf-8", errors="ignore"))
            redraw()
finally:
    termios.tcsetattr(fd, termios.TCSADRAIN, old)
"#;
    fs::write(&fake_tui_path, py).unwrap();

    // Start a real IPC listener on `sock_path` to record PtyDraftMessage updates.
    // SAFETY: single-threaded test setup before spawning child.
    unsafe { std::env::set_var("MEGACOOK_IPC_SOCKET", &sock_path) };
    let seen_drafts: Arc<Mutex<Vec<PtyDraftMessage>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_ref = Arc::clone(&seen_drafts);
    start_listener_full(
        LiveContextStore::new(),
        IpcCallbacks {
            on_pty_draft: Arc::new(move |msg| {
                seen_ref.lock().unwrap().push(msg);
            }),
            ..IpcCallbacks::default()
        },
    );
    std::thread::sleep(Duration::from_millis(80));

    // Spawn the compiled `megacook` binary inside an outer PTY.
    let bin = env!("CARGO_BIN_EXE_megacook");
    let pty_sys = native_pty_system();
    let pair = pty_sys
        .openpty(PtySize {
            rows: 24,
            cols: 100,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();

    let mut cmd = CommandBuilder::new(bin);
    cmd.args([
        "run",
        "codex",
        "--bin",
        "python3",
        "--",
        fake_tui_path.to_str().unwrap(),
        log_path.to_str().unwrap(),
    ]);
    cmd.env("MEGACOOK_IPC_SOCKET", sock_path.to_str().unwrap());

    let mut child = pair.slave.spawn_command(cmd).unwrap();
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader().unwrap();
    let drain = std::thread::spawn(move || {
        let mut buf = [0u8; 1024];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
        }
    });
    let mut writer = pair.master.take_writer().unwrap();

    // Wait for fake TUI prompt to initialize.
    std::thread::sleep(Duration::from_millis(250));

    // 1. Type a vague prompt and wait for IPC to receive the extracted draft.
    writer.write_all(b"audit for hidden assumptions").unwrap();
    writer.flush().unwrap();

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut saw_vague_ipc = false;
    while Instant::now() < deadline {
        if seen_drafts
            .lock()
            .unwrap()
            .iter()
            .any(|d| d.agent == "codex" && d.text.contains("hidden assumptions"))
        {
            saw_vague_ipc = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(saw_vague_ipc, "expected PtyDraftMessage over IPC with vague prompt");

    // 2. Press Tab -> wrapper should accept and replace `hidden assumptions` -> `implicit invariants`.
    writer.write_all(b"\t").unwrap();
    writer.flush().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    writer.write_all(b"\r").unwrap();
    writer.flush().unwrap();
    std::thread::sleep(Duration::from_millis(150));

    // 3. Type a clean prompt with no vague phrase -> Tab must pass through untouched!
    writer.write_all(b"check invariants").unwrap();
    writer.flush().unwrap();
    std::thread::sleep(Duration::from_millis(150));
    writer.write_all(b"\t").unwrap();
    writer.flush().unwrap();
    std::thread::sleep(Duration::from_millis(120));
    writer.write_all(b"\r").unwrap();
    writer.flush().unwrap();
    std::thread::sleep(Duration::from_millis(120));

    // 4. Send EXIT -> fake TUI exits with code 42, wrapper must propagate 42.
    writer.write_all(b"EXIT\r").unwrap();
    writer.flush().unwrap();

    let status = child.wait().unwrap();
    drop(writer);
    drop(pair.master);
    let _ = drain.join();

    assert_eq!(status.exit_code(), 42, "wrapper must propagate child exit code");

    let log = fs::read_to_string(&log_path).unwrap();
    assert!(
        log.contains("LINE:audit for implicit invariants"),
        "expected Tab accept to rewrite prompt in PTY, got:\n{log}"
    );
    assert!(
        log.contains("RAW_TAB"),
        "expected Tab to pass through when no suggestion is active, got:\n{log}"
    );

    let _ = fs::remove_dir_all(&tmp);
}
