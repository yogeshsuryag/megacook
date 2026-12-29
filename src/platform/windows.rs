//! Windows UI Automation live draft reader, caret/range bounds, & verified in-place replacement.
//! Checks allowlist against both executable name and window title BEFORE reading any text,
//! uses `IUIAutomation` (`ValuePattern` / `TextPattern`), and refuses password fields
//! (`CurrentIsPassword()`).

use super::{FocusedDraft, ObservedTarget, PrivacyPolicy, ScreenRect};
use std::path::Path;
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, SAFEARRAY,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound,
    SafeArrayUnaccessData,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationTextRange, IUIAutomationValuePattern, TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start,
    TextUnit_Character, UIA_TextPatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY,
    VK_CONTROL,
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

/// Extract the first `[x, y, width, height]` rectangle from a UIA `SAFEARRAY` of `f64`.
fn first_rect_from_safearray(psa: *mut SAFEARRAY) -> Option<ScreenRect> {
    if psa.is_null() {
        return None;
    }
    unsafe {
        let lb = SafeArrayGetLBound(psa, 1).ok();
        let ub = SafeArrayGetUBound(psa, 1).ok();
        let mut out = None;
        if let (Some(l), Some(u)) = (lb, ub) {
            let count = (u - l + 1).max(0) as usize;
            if count >= 4 {
                let mut ptr = std::ptr::null_mut();
                if SafeArrayAccessData(psa, &mut ptr).is_ok() && !ptr.is_null() {
                    let slice = std::slice::from_raw_parts(ptr as *const f64, count);
                    let (x, y, w, h) = (
                        slice[0] as f32,
                        slice[1] as f32,
                        slice[2] as f32,
                        slice[3] as f32,
                    );
                    if w >= 0.0 && h > 0.0 {
                        out = Some(ScreenRect {
                            x,
                            y,
                            width: w,
                            height: h,
                        });
                    }
                    let _ = SafeArrayUnaccessData(psa);
                }
            }
        }
        let _ = SafeArrayDestroy(psa);
        out
    }
}

fn range_first_rect(range: &IUIAutomationTextRange) -> Option<ScreenRect> {
    let psa = unsafe { range.GetBoundingRectangles().ok()? };
    first_rect_from_safearray(psa)
}

fn read_text_pattern_caret(
    tp: &IUIAutomationTextPattern,
) -> (Option<usize>, Option<ScreenRect>) {
    let Ok(sel_arr) = (unsafe { tp.GetSelection() }) else {
        return (None, None);
    };
    let len = unsafe { sel_arr.Length().unwrap_or(0) };
    if len <= 0 {
        return (None, None);
    }
    let Ok(sel) = (unsafe { sel_arr.GetElement(0) }) else {
        return (None, None);
    };

    // Compute caret char offset from start of DocumentRange to selection Start.
    let caret_offset = unsafe { tp.DocumentRange().ok() }.and_then(|doc| {
        let prefix = unsafe { doc.Clone().ok()? };
        unsafe {
            prefix
                .MoveEndpointByRange(
                    TextPatternRangeEndpoint_End,
                    &sel,
                    TextPatternRangeEndpoint_Start,
                )
                .ok()?;
        }
        let prefix_text = unsafe { prefix.GetText(-1).ok()? }.to_string();
        Some(prefix_text.chars().count())
    });

    // Get caret screen rect; if degenerate range returns empty, step back 1 character.
    let caret_bounds = range_first_rect(&sel)
        .filter(|r| r.height > 0.0)
        .map(|r| ScreenRect {
            x: r.x + r.width,
            y: r.y,
            width: 1.5,
            height: r.height,
        })
        .or_else(|| {
            let probe = unsafe { sel.Clone().ok()? };
            let moved = unsafe {
                probe
                    .MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -1)
                    .ok()?
            };
            if moved == 0 {
                return None;
            }
            range_first_rect(&probe).map(|r| ScreenRect {
                x: r.x + r.width,
                y: r.y,
                width: 1.5,
                height: r.height,
            })
        });

    (caret_offset, caret_bounds)
}

/// Cheap Win32 foreground-window check (GetForegroundWindow + exe name, zero UIA COM calls).
pub fn foreground_agent(policy: &PrivacyPolicy) -> Option<String> {
    let (app_name, window_title) = foreground_app_and_title()?;
    policy.match_allowed_agent(&app_name, &window_title)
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

    let mut caret_offset = None;
    let mut caret_bounds = None;
    if let Ok(tp) =
        unsafe { focused.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) }
    {
        if text.is_none()
            && let Ok(range) = unsafe { tp.DocumentRange() }
            && let Ok(val) = unsafe { range.GetText(-1) }
        {
            text = Some(val.to_string());
        }
        let (co, cb) = read_text_pattern_caret(&tp);
        caret_offset = co;
        caret_bounds = cb;
    }

    let anchor = unsafe { focused.CurrentBoundingRectangle().ok() }.map(|r| ScreenRect {
        x: r.left as f32,
        y: r.top as f32,
        width: (r.right - r.left) as f32,
        height: (r.bottom - r.top) as f32,
    });

    Some(FocusedDraft {
        app_name,
        agent_id,
        window_title: title,
        text: text?,
        anchor,
        caret_bounds,
        caret_offset,
        can_replace_in_place: can_replace,
    })
}

/// Query UIA `TextPattern` bounding rectangle for `char_start..char_end` in the focused input.
pub fn read_range_bounds(
    policy: &PrivacyPolicy,
    target: &ObservedTarget,
    char_start: usize,
    char_end: usize,
) -> Option<ScreenRect> {
    let (app_name, title) = foreground_app_and_title()?;
    let agent_id = policy.match_allowed_agent(&app_name, &title)?;
    if agent_id != target.agent_id || app_name != target.app_name {
        return None;
    }

    let uia = create_uia()?;
    let focused = unsafe { uia.GetFocusedElement().ok()? };
    if unsafe {
        focused
            .CurrentIsPassword()
            .map(|b| b.as_bool())
            .unwrap_or(false)
    } {
        return None;
    }
    let tp =
        unsafe { focused.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok()? };
    let doc = unsafe { tp.DocumentRange().ok()? };
    let range = unsafe { doc.Clone().ok()? };
    let start_i32 = i32::try_from(char_start).ok()?;
    let len_i32 = i32::try_from(char_end.saturating_sub(char_start)).ok()?;
    unsafe {
        range
            .MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, start_i32)
            .ok()?;
        range
            .MoveEndpointByRange(
                TextPatternRangeEndpoint_End,
                &range,
                TextPatternRangeEndpoint_Start,
            )
            .ok()?;
        range
            .MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, len_i32)
            .ok()?;
    }
    range_first_rect(&range).filter(|r| r.is_valid())
}

fn send_ctrl_chord(vk: VIRTUAL_KEY) {
    let key_input = |key: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [
        key_input(VK_CONTROL, false),
        key_input(vk, false),
        key_input(vk, true),
        key_input(VK_CONTROL, true),
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

const CF_BITMAP: u32 = 2;
const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;

struct ClipboardRestoreGuard(Option<String>);
impl Drop for ClipboardRestoreGuard {
    fn drop(&mut self) {
        if let Some(ref prev) = self.0 {
            let _ = write_clipboard_text(prev);
        }
    }
}

fn clipboard_has_non_text() -> bool {
    unsafe {
        IsClipboardFormatAvailable(CF_BITMAP).is_ok()
            || IsClipboardFormatAvailable(CF_DIB).is_ok()
            || IsClipboardFormatAvailable(CF_DIBV5).is_ok()
            || IsClipboardFormatAvailable(CF_HDROP).is_ok()
    }
}

fn read_uia_element_text(focused: &IUIAutomationElement) -> Option<String> {
    if let Ok(vp) =
        unsafe { focused.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }
        && let Ok(val) = unsafe { vp.CurrentValue() }
    {
        return Some(val.to_string());
    }
    if let Ok(tp) =
        unsafe { focused.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) }
        && let Ok(doc) = unsafe { tp.DocumentRange() }
        && let Ok(txt) = unsafe { doc.GetText(-1) }
    {
        return Some(txt.to_string());
    }
    None
}

pub fn apply_text_in_place(new_text: &str) -> Result<(), String> {
    let fg_app = foreground_app_and_title()
        .map(|(a, _)| a)
        .unwrap_or_default();
    let uia = create_uia().ok_or_else(|| "Windows UI Automation unavailable.".to_string())?;
    let focused = unsafe { uia.GetFocusedElement() }
        .map_err(|_| "No focused UIA element found.".to_string())?;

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
        for _ in 0..4 {
            if read_uia_element_text(&focused).as_deref() == Some(new_text) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    if crate::platform::is_terminal_app_name(&fg_app) {
        return Err(
            "Refused select-all + paste on terminal; use `megacook run <agent>` for CLI agents."
                .to_string(),
        );
    }
    if clipboard_has_non_text() {
        return Err(
            "Clipboard holds non-text data (image/files); skipped paste fallback to avoid overwriting it."
                .to_string(),
        );
    }

    let _restore = ClipboardRestoreGuard(read_clipboard_text());
    write_clipboard_text(new_text)?;
    send_ctrl_chord(VIRTUAL_KEY(0x41)); // Ctrl+A
    std::thread::sleep(Duration::from_millis(20));
    send_ctrl_chord(VIRTUAL_KEY(0x56)); // Ctrl+V

    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(35));
        if read_uia_element_text(&focused).as_deref() == Some(new_text) {
            return Ok(());
        }
    }
    Err("Paste fallback did not change the focused prompt input.".to_string())
}

pub fn read_clipboard_text() -> Option<String> {
    unsafe {
        if OpenClipboard(None).is_err() {
            return None;
        }
        let result = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 {
                len += 1;
                if len > 200_000 {
                    break;
                }
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let text = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(hglobal);
            Some(text)
        })();
        let _ = CloseClipboard();
        result
    }
}

pub fn write_clipboard_text(text: &str) -> Result<(), String> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let bytes_len = wide.len() * std::mem::size_of::<u16>();

    unsafe {
        OpenClipboard(None).map_err(|e| format!("OpenClipboard failed: {e}"))?;
        let res = (|| {
            EmptyClipboard().map_err(|e| format!("EmptyClipboard failed: {e}"))?;
            let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes_len)
                .map_err(|e| format!("GlobalAlloc failed: {e}"))?;
            let ptr = GlobalLock(hglobal) as *mut u16;
            if ptr.is_null() {
                return Err("GlobalLock returned null".to_string());
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(hglobal);
            SetClipboardData(CF_UNICODETEXT, Some(HANDLE(hglobal.0)))
                .map_err(|e| format!("SetClipboardData failed: {e}"))?;
            Ok(())
        })();
        let _ = CloseClipboard();
        res
    }
}

pub fn probe_accessibility_status() -> (bool, String) {
    if create_uia().is_some() {
        (true, "Windows UI Automation initialized".to_string())
    } else {
        (false, "Could not initialize Windows UI Automation".to_string())
    }
}
