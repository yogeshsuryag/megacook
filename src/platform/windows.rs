//! Windows UI Automation live draft reader & in-place text replacement.
//! Checks allowlist against both executable name and window title BEFORE reading any text,
//! uses `IUIAutomation` (`ValuePattern` / `TextPattern`), and refuses password fields
//! (`CurrentIsPassword()`).

use super::{FocusedDraft, PrivacyPolicy, ScreenRect};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationTextPattern, IUIAutomationValuePattern,
    UIA_TextPatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
};
use windows_core::{BSTR, PWSTR};

fn foreground_app_and_title() -> Option<(String, String)> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut title_buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut title_buf);
        let title = String::from_utf16_lossy(&title_buf[..len.max(0) as usize]);

        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut app_name = String::new();
        if pid != 0
            && let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
        {
            let mut path_buf = [0u16; 512];
            let mut size = path_buf.len() as u32;
            if QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(path_buf.as_mut_ptr()),
                &mut size,
            )
            .is_ok()
            {
                let full = String::from_utf16_lossy(&path_buf[..size as usize]);
                if let Some(stem) = Path::new(&full).file_stem().and_then(|s| s.to_str()) {
                    app_name = stem.to_string();
                }
            }
            let _ = CloseHandle(handle);
        }
        if app_name.is_empty() {
            app_name = title.clone();
        }
        if app_name.is_empty() && title.is_empty() {
            return None;
        }
        Some((app_name, title))
    }
}

fn create_uia() -> Option<IUIAutomation> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
    }
}

pub fn read_focused_draft(policy: &PrivacyPolicy) -> Option<FocusedDraft> {
    // Allowlist check happens BEFORE creating UIA or reading any element text.
    let (app_name, title) = foreground_app_and_title()?;
    let agent_id = policy.match_allowed_agent(&app_name, &title)?;
    let uia = create_uia()?;
    let focused = unsafe { uia.GetFocusedElement().ok()? };

    // Privacy boundary: never read password inputs.
    if unsafe {
        focused
            .CurrentIsPassword()
            .map(|b| b.as_bool())
            .unwrap_or(false)
    } {
        return None;
    }

    let mut text = None;
    let mut can_replace = false;
    if let Ok(vp) =
        unsafe { focused.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }
        && let Ok(val) = unsafe { vp.CurrentValue() }
    {
        text = Some(val.to_string());
        can_replace = true;
    }
    if text.is_none()
        && let Ok(tp) =
            unsafe { focused.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) }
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

    // UIA TextPattern per-character caret bounds when supported by the host editor.
    let caret_bounds = None;

    Some(FocusedDraft {
        app_name,
        agent_id,
        window_title: title,
        text: text?,
        anchor,
        caret_bounds,
        caret_offset: None,
        can_replace_in_place: can_replace,
    })
}

pub fn apply_text_in_place(new_text: &str) -> Result<(), String> {
    if let Some(uia) = create_uia()
        && let Ok(focused) = unsafe { uia.GetFocusedElement() }
    {
        if unsafe {
            focused
                .CurrentIsPassword()
                .map(|b| b.as_bool())
                .unwrap_or(false)
        } {
            return Err("Refused password field".to_string());
        }
        if let Ok(vp) =
            unsafe { focused.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }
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

pub fn probe_accessibility_status() -> (bool, String) {
    if create_uia().is_some() {
        (true, "Windows UI Automation initialized".to_string())
    } else {
        (false, "Could not initialize Windows UI Automation".to_string())
    }
}
