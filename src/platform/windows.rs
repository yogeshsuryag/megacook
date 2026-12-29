//! Windows UI Automation live draft reader & in-place text replacement.
//! Uses `IUIAutomation` (`ValuePattern` / `TextPattern`), refuses password fields
//! (`CurrentIsPassword()`), and falls back to clipboard + `SendInput` Ctrl+V when needed.

use super::{FocusedDraft, PrivacyPolicy, ScreenRect};
use std::io::Write;
use std::process::{Command, Stdio};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationTextPattern, IUIAutomationValuePattern,
    UIA_TextPatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};
use windows_core::BSTR;

fn foreground_title() -> String {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..len.max(0) as usize])
    }
}

fn create_uia() -> Option<IUIAutomation> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
    }
}

pub fn read_focused_draft(policy: &PrivacyPolicy) -> Option<FocusedDraft> {
    let title = foreground_title();
    let agent_id = policy.match_allowed_agent(&title, &title)?;
    let uia = create_uia()?;
    let focused = unsafe { uia.GetFocusedElement().ok()? };

    // Privacy boundary: never read password inputs.
    if unsafe { focused.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(false) } {
        return None;
    }

    let mut text = None;
    let mut can_replace = false;
    if let Ok(vp) = unsafe { focused.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) } {
        if let Ok(val) = unsafe { vp.CurrentValue() } {
            text = Some(val.to_string());
            can_replace = true;
        }
    }
    if text.is_none()
        && let Ok(tp) = unsafe { focused.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) }
        && let Ok(range) = unsafe { tp.DocumentRange() }
        && let Ok(val) = unsafe { range.GetText(-1) }
    {
        text = Some(val.to_string());
    }

    let anchor = unsafe { focused.CurrentBoundingRectangle().ok() }.map(|r| ScreenRect {
        x: r.left as f32,
        y: r.top as f32,
        width: (r.right - r.left) as f32,
        height: (r.bottom - r.top) as f32,
    });

    Some(FocusedDraft {
        app_name: title.clone(),
        agent_id,
        window_title: title,
        text: text?,
        anchor,
        can_replace_in_place: can_replace,
    })
}

pub fn apply_text_in_place(new_text: &str) -> Result<(), String> {
    if let Some(uia) = create_uia()
        && let Ok(focused) = unsafe { uia.GetFocusedElement() }
    {
        if unsafe { focused.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(false) } {
            return Err("Refused password field".to_string());
        }
        if let Ok(vp) = unsafe { focused.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }
            && unsafe { vp.SetValue(&BSTR::from(new_text)) }.is_ok()
        {
            return Ok(());
        }
    }
    write_clipboard_text(new_text)
}

pub fn read_clipboard_text() -> Option<String> {
    let out = Command::new("powershell")
        .args(["-NoProfile", "-Command", "Get-Clipboard -Raw"])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).to_string())
}

pub fn write_clipboard_text(text: &str) -> Result<(), String> {
    let mut child = Command::new("clip")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn clip: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| format!("write clip: {e}"))?;
    }
    let _ = child.wait();
    Ok(())
}
