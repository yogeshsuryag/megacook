//! End-to-end integration tests for megacook run <agent> wrapping a real fake TUI process
//! inside a pseudo-terminal on Linux:
//! - Authenticated IPC draft streaming (including reply_endpoint)
//! - Visible-only Tab-to-accept (respecting daemon None / pause / dismiss)
//! - Overlay-initiated replacement (send_pty_apply_replacement from daemon -> wrapper)
//! - Tab passthrough when clean
//! - Child exit code propagation
#![cfg(target_os = "linux")]

use megacook::context::LiveContextStore;
use megacook::context::ipc::{
    IpcCallbacks, PtyApplyReplacement, PtyDraftMessage, PtySuggestionReply,
    send_pty_apply_replacement, start_listener_full,
};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::fs;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[test]
fn pty_wrapper_e2e_ipc_tab_overlay_apply_passthrough_and_exit_code() {
    let tmp = std::env::temp_dir().join(format!("megacook-pty-e2e-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let sock_path = tmp.join("megacook.sock");
    let token_path = tmp.join("ipc.token");
    let log_path = tmp.join("submitted.txt");
    let fake_tui_path = tmp.join("fake_tui.py");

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

    // SAFETY: single-threaded test setup before spawning child.
    unsafe {
        std::env::set_var("MEGACOOK_IPC_SOCKET", &sock_path);
        std::env::set_var("MEGACOOK_IPC_TOKEN_FILE", &token_path);
    }

    let seen_drafts: Arc<Mutex<Vec<PtyDraftMessage>>> = Arc::new(Mutex::new(Vec::new()));
    let active_sug: Arc<Mutex<Option<PtySuggestionReply>>> = Arc::new(Mutex::new(None));
    let seen_ref = Arc::clone(&seen_drafts);
    let sug_for_draft = Arc::clone(&active_sug);
    let sug_for_query = Arc::clone(&active_sug);

    start_listener_full(
        LiveContextStore::new(),
        IpcCallbacks {
            on_pty_draft: Arc::new(move |msg| {
                if let Some(pos) = msg.text.find("hidden assumptions") {
                    *sug_for_draft.lock().unwrap() = Some(PtySuggestionReply {
                        vague_phrase: "hidden assumptions".to_string(),
                        suggested_term: "implicit invariants".to_string(),
                        start: pos,
                        end: pos + "hidden assumptions".len(),
                    });
                } else {
                    *sug_for_draft.lock().unwrap() = None;
                }
                seen_ref.lock().unwrap().push(msg);
            }),
            query_pty_suggestion: Arc::new(move |_sid| sug_for_query.lock().unwrap().clone()),
            ..IpcCallbacks::default()
        },
    );
    std::thread::sleep(Duration::from_millis(80));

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
    cmd.env("MEGACOOK_IPC_TOKEN_FILE", token_path.to_str().unwrap());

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

    std::thread::sleep(Duration::from_millis(250));

    // 1. Type a vague prompt and wait for IPC to receive the extracted draft + reply_endpoint.
    writer.write_all(b"audit for hidden assumptions").unwrap();
    writer.flush().unwrap();

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut first_msg: Option<PtyDraftMessage> = None;
    while Instant::now() < deadline {
        if let Some(d) = seen_drafts
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|d| d.agent == "codex" && d.text == "audit for hidden assumptions")
            .cloned()
        {
            first_msg = Some(d);
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let first_msg = first_msg.expect("expected PtyDraftMessage over authenticated IPC");
    let reply_ep = first_msg
        .reply_endpoint
        .clone()
        .expect("expected reply_endpoint for overlay accept");

    // 2. Press Tab -> wrapper accepts via daemon suggestion -> rewrites to implicit invariants.
    writer.write_all(b"\t").unwrap();
    writer.flush().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    writer.write_all(b"\r").unwrap();
    writer.flush().unwrap();
    std::thread::sleep(Duration::from_millis(180));

    // 3. Test overlay-initiated accept (daemon -> wrapper callback over authenticated IPC)!
    writer.write_all(b"check for hidden assumptions").unwrap();
    writer.flush().unwrap();
    let deadline2 = Instant::now() + Duration::from_secs(3);
    let mut saw_second = false;
    while Instant::now() < deadline2 {
        if seen_drafts
            .lock()
            .unwrap()
            .iter()
            .any(|d| d.text == "check for hidden assumptions")
        {
            saw_second = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(saw_second, "expected second PtyDraftMessage over IPC");

    let pos = "check for hidden assumptions".find("hidden assumptions").unwrap();
    send_pty_apply_replacement(
        &reply_ep,
        &PtyApplyReplacement {
            session_id: first_msg.session_id.clone(),
            expected_draft: "check for hidden assumptions".to_string(),
            vague_phrase: "hidden assumptions".to_string(),
            suggested_term: "implicit invariants".to_string(),
            start: pos,
            end: pos + "hidden assumptions".len(),
        },
    )
    .expect("overlay callback replacement must succeed");
    std::thread::sleep(Duration::from_millis(200));
    writer.write_all(b"\r").unwrap();
    writer.flush().unwrap();
    std::thread::sleep(Duration::from_millis(180));

    // 4. Type a clean prompt -> Tab must pass through untouched!
    writer.write_all(b"check invariants").unwrap();
    writer.flush().unwrap();
    std::thread::sleep(Duration::from_millis(150));
    writer.write_all(b"\t").unwrap();
    writer.flush().unwrap();
    std::thread::sleep(Duration::from_millis(120));
    writer.write_all(b"\r").unwrap();
    writer.flush().unwrap();
    std::thread::sleep(Duration::from_millis(120));

    // 5. Send EXIT -> fake TUI exits 42 -> wrapper must propagate 42.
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
        log.contains("LINE:check for implicit invariants"),
        "expected overlay IPC callback to rewrite prompt in PTY, got:\n{log}"
    );
    assert!(
        log.contains("RAW_TAB"),
        "expected Tab to pass through when no suggestion is active, got:\n{log}"
    );

    let _ = fs::remove_dir_all(&tmp);
}
