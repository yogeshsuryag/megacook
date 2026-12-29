//! macOS Accessibility (AXUIElement) live draft reader & in-place text replacement.
//! Requires macOS Accessibility permission (System Settings -> Privacy & Security -> Accessibility).
//! Refuses AXSecureTextField (password inputs).

use super::{FocusedDraft, PrivacyPolicy};
use std::ffi::c_void;
use std::io::Write;
use std::process::{Command, Stdio};

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type AXUIElementRef = *const c_void;
type AXError = i32;

const K_AX_ERROR_SUCCESS: AXError = 0;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXUIElementCreateSystemWide() -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> AXError;
    fn AXUIElementSetAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: CFTypeRef,
    ) -> AXError;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithBytes(
        alloc: *const c_void,
        bytes: *const u8,
        num_bytes: isize,
        encoding: u32,
        is_external: bool,
    ) -> CFStringRef;
    fn CFStringGetCString(
        the_string: CFStringRef,
        buffer: *mut u8,
        buffer_size: isize,
        encoding: u32,
    ) -> bool;
    fn CFRelease(cf: CFTypeRef);
}

fn cf_str(s: &str) -> CFStringRef {
    unsafe {
        CFStringCreateWithBytes(
            std::ptr::null(),
            s.as_ptr(),
            s.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
            false,
        )
    }
}

fn cf_to_string(cf: CFTypeRef) -> Option<String> {
    if cf.is_null() {
        return None;
    }
    let mut buf = vec![0u8; 16_384];
    let ok = unsafe {
        CFStringGetCString(
            cf as CFStringRef,
            buf.as_mut_ptr(),
            buf.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
        )
    };
    if !ok {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8(buf[..end].to_vec()).ok()
}

fn copy_ax_string(el: AXUIElementRef, attr: &str) -> Option<String> {
    let key = cf_str(attr);
    if key.is_null() {
        return None;
    }
    let mut val: CFTypeRef = std::ptr::null();
    let err = unsafe { AXUIElementCopyAttributeValue(el, key, &mut val) };
    unsafe { CFRelease(key) };
    if err != K_AX_ERROR_SUCCESS || val.is_null() {
        return None;
    }
    let out = cf_to_string(val);
    unsafe { CFRelease(val) };
    out
}

fn frontmost_app_name() -> Option<String> {
    let out = Command::new("osascript")
        .args(["-e", "tell application \"System Events\" to get name of first application process whose frontmost is true"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

pub fn read_focused_draft(policy: &PrivacyPolicy) -> Option<FocusedDraft> {
    if !unsafe { AXIsProcessTrusted() } {
        return None;
    }
    let app_name = frontmost_app_name()?;
    let agent_id = policy.match_allowed_agent(&app_name, "")?;

    let sys = unsafe { AXUIElementCreateSystemWide() };
    if sys.is_null() {
        return None;
    }
    let focused_key = cf_str("AXFocusedUIElement");
    let mut focused: CFTypeRef = std::ptr::null();
    let err = unsafe { AXUIElementCopyAttributeValue(sys, focused_key, &mut focused) };
    unsafe {
        CFRelease(focused_key);
        CFRelease(sys);
    }
    if err != K_AX_ERROR_SUCCESS || focused.is_null() {
        return None;
    }

    let role = copy_ax_string(focused, "AXRole").unwrap_or_default();
    if role == "AXSecureTextField" {
        unsafe { CFRelease(focused) };
        return None; // Privacy boundary: never read password fields.
    }

    let text = copy_ax_string(focused, "AXValue");
    unsafe { CFRelease(focused) };

    Some(FocusedDraft {
        app_name,
        agent_id,
        window_title: String::new(),
        text: text?,
        anchor: None,
        can_replace_in_place: true,
    })
}

pub fn apply_text_in_place(new_text: &str) -> Result<(), String> {
    if unsafe { AXIsProcessTrusted() } {
        let sys = unsafe { AXUIElementCreateSystemWide() };
        if !sys.is_null() {
            let focused_key = cf_str("AXFocusedUIElement");
            let mut focused: CFTypeRef = std::ptr::null();
            let err = unsafe { AXUIElementCopyAttributeValue(sys, focused_key, &mut focused) };
            unsafe {
                CFRelease(focused_key);
                CFRelease(sys);
            }
            if err == K_AX_ERROR_SUCCESS && !focused.is_null() {
                let role = copy_ax_string(focused, "AXRole").unwrap_or_default();
                if role != "AXSecureTextField" {
                    let val_key = cf_str("AXValue");
                    let val_str = cf_str(new_text);
                    let set_err = unsafe { AXUIElementSetAttributeValue(focused, val_key, val_str) };
                    unsafe {
                        CFRelease(val_key);
                        CFRelease(val_str);
                        CFRelease(focused);
                    }
                    if set_err == K_AX_ERROR_SUCCESS {
                        return Ok(());
                    }
                } else {
                    unsafe { CFRelease(focused) };
                    return Err("Refused password field".to_string());
                }
            }
        }
    }
    write_clipboard_text(new_text)
}

pub fn read_clipboard_text() -> Option<String> {
    let out = Command::new("pbpaste").output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).to_string())
}

pub fn write_clipboard_text(text: &str) -> Result<(), String> {
    let mut child = Command::new("pbcopy")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn pbcopy: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| format!("write pbcopy: {e}"))?;
    }
    let _ = child.wait();
    Ok(())
}
