//! macOS Accessibility (AXUIElement) live draft reader, caret/range bounds, & verified replacement.
//! - Frontmost app identity uses native AppKit `NSWorkspace.sharedWorkspace.frontmostApplication`
//!   (`localizedName` + `bundleIdentifier` + `processIdentifier`) via the Objective-C runtime —
//!   zero subprocess spawning and zero macOS Automation permission prompts.
//! - Window title is read via `AXUIElementCreateApplication(pid)` ONLY after the app matches
//!   the allowlist (or for allowlisted terminals).
//! - Clipboard non-text check uses native `NSPasteboard.generalPasteboard.types`, and paste
//!   fallback uses native `CGEventCreateKeyboardEvent` / `CGEventPost` (zero `osascript`).
//! - Refuses `AXSecureTextField` (password inputs) at the AX layer.

use super::{FocusedDraft, ObservedTarget, PrivacyPolicy, ScreenRect};
use std::ffi::{CStr, c_char, c_void};
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type AXUIElementRef = *const c_void;
type AXValueRef = *const c_void;
type CGEventRef = *mut c_void;
type Id = *mut c_void;
type Sel = *const c_void;
type Class = *const c_void;
type AXError = i32;
type AXValueType = u32;

const K_AX_ERROR_SUCCESS: AXError = 0;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_AX_VALUE_CGPOINT_TYPE: AXValueType = 1;
const K_AX_VALUE_CGSIZE_TYPE: AXValueType = 2;
const K_AX_VALUE_CGRECT_TYPE: AXValueType = 3;
const K_AX_VALUE_CFRANGE_TYPE: AXValueType = 4;

const K_CG_HID_EVENT_TAP: u32 = 0;
const K_CG_EVENT_FLAG_MASK_COMMAND: u64 = 0x0010_0000;
const K_VK_ANSI_A: u16 = 0x00;
const K_VK_ANSI_V: u16 = 0x09;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CFRange {
    location: isize,
    length: isize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXUIElementCreateSystemWide() -> AXUIElementRef;
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> AXError;
    fn AXUIElementCopyParameterizedAttributeValue(
        element: AXUIElementRef,
        parameterized_attribute: CFStringRef,
        parameter: CFTypeRef,
        result: *mut CFTypeRef,
    ) -> AXError;
    fn AXUIElementSetAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: CFTypeRef,
    ) -> AXError;
    fn AXValueCreate(the_type: AXValueType, value_ptr: *const c_void) -> AXValueRef;
    fn AXValueGetValue(
        value: AXValueRef,
        the_type: AXValueType,
        value_ptr: *mut c_void,
    ) -> bool;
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

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreateKeyboardEvent(
        source: *const c_void,
        virtual_key: u16,
        key_down: bool,
    ) -> CGEventRef;
    fn CGEventSetFlags(event: CGEventRef, flags: u64);
    fn CGEventPost(tap: u32, event: CGEventRef);
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Class;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
    fn objc_msgSend();
}

struct AutoreleasePool(*mut c_void);
impl AutoreleasePool {
    fn new() -> Self {
        Self(unsafe { objc_autoreleasePoolPush() })
    }
}
impl Drop for AutoreleasePool {
    fn drop(&mut self) {
        unsafe { objc_autoreleasePoolPop(self.0) };
    }
}

unsafe fn msg_send_0_id(obj: *const c_void, sel: Sel) -> Id {
    let f: unsafe extern "C" fn(*const c_void, Sel) -> Id =
        unsafe { std::mem::transmute(objc_msgSend as *const c_void) };
    unsafe { f(obj, sel) }
}

unsafe fn msg_send_0_i32(obj: *const c_void, sel: Sel) -> i32 {
    let f: unsafe extern "C" fn(*const c_void, Sel) -> i32 =
        unsafe { std::mem::transmute(objc_msgSend as *const c_void) };
    unsafe { f(obj, sel) }
}

unsafe fn msg_send_0_usize(obj: *const c_void, sel: Sel) -> usize {
    let f: unsafe extern "C" fn(*const c_void, Sel) -> usize =
        unsafe { std::mem::transmute(objc_msgSend as *const c_void) };
    unsafe { f(obj, sel) }
}

unsafe fn msg_send_0_cstr(obj: *const c_void, sel: Sel) -> *const c_char {
    let f: unsafe extern "C" fn(*const c_void, Sel) -> *const c_char =
        unsafe { std::mem::transmute(objc_msgSend as *const c_void) };
    unsafe { f(obj, sel) }
}

unsafe fn msg_send_1_usize_id(obj: *const c_void, sel: Sel, idx: usize) -> Id {
    let f: unsafe extern "C" fn(*const c_void, Sel, usize) -> Id =
        unsafe { std::mem::transmute(objc_msgSend as *const c_void) };
    unsafe { f(obj, sel, idx) }
}

fn nsstring_to_string(ns: Id) -> Option<String> {
    if ns.is_null() {
        return None;
    }
    unsafe {
        let sel = sel_registerName(c"UTF8String".as_ptr());
        let ptr = msg_send_0_cstr(ns, sel);
        if ptr.is_null() {
            return None;
        }
        Some(CStr::from_ptr(ptr).to_string_lossy().into_owned())
    }
}

/// Native AppKit `NSWorkspace.sharedWorkspace.frontmostApplication` lookup.
/// Returns `(identity, pid)` with zero subprocesses and zero Automation permission prompts.
fn frontmost_app_identity_and_pid() -> Option<(String, i32)> {
    let _pool = AutoreleasePool::new();
    unsafe {
        let ws_cls = objc_getClass(c"NSWorkspace".as_ptr());
        if ws_cls.is_null() {
            return None;
        }
        let ws = msg_send_0_id(ws_cls, sel_registerName(c"sharedWorkspace".as_ptr()));
        if ws.is_null() {
            return None;
        }
        let app = msg_send_0_id(ws, sel_registerName(c"frontmostApplication".as_ptr()));
        if app.is_null() {
            return None;
        }
        let name = nsstring_to_string(msg_send_0_id(
            app,
            sel_registerName(c"localizedName".as_ptr()),
        ))
        .unwrap_or_default();
        let bundle_id = nsstring_to_string(msg_send_0_id(
            app,
            sel_registerName(c"bundleIdentifier".as_ptr()),
        ))
        .unwrap_or_default();
        let pid = msg_send_0_i32(app, sel_registerName(c"processIdentifier".as_ptr()));

        if name.is_empty() && bundle_id.is_empty() {
            return None;
        }
        let identity = if bundle_id.is_empty() {
            name
        } else {
            format!("{name} ({bundle_id})")
        };
        Some((identity, pid))
    }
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

fn copy_ax_attr(el: AXUIElementRef, attr: &str) -> Option<CFTypeRef> {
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
    Some(val)
}

fn copy_ax_string(el: AXUIElementRef, attr: &str) -> Option<String> {
    let val = copy_ax_attr(el, attr)?;
    let out = cf_to_string(val);
    unsafe { CFRelease(val) };
    out
}

/// Read the focused window title via AX ONLY after the app identity has matched.
fn frontmost_window_title_ax(pid: i32) -> String {
    if pid <= 0 || !unsafe { AXIsProcessTrusted() } {
        return String::new();
    }
    let app_el = unsafe { AXUIElementCreateApplication(pid) };
    if app_el.is_null() {
        return String::new();
    }
    let title = copy_ax_attr(app_el, "AXFocusedWindow")
        .or_else(|| copy_ax_attr(app_el, "AXMainWindow"))
        .map(|win_el| {
            let t = copy_ax_string(win_el, "AXTitle").unwrap_or_default();
            unsafe { CFRelease(win_el) };
            t
        })
        .unwrap_or_default();
    unsafe { CFRelease(app_el) };
    title
}

fn ax_element_rect(el: AXUIElementRef) -> Option<ScreenRect> {
    let pos_val = copy_ax_attr(el, "AXPosition")?;
    let mut pt = CGPoint::default();
    let pos_ok = unsafe {
        AXValueGetValue(
            pos_val,
            K_AX_VALUE_CGPOINT_TYPE,
            (&mut pt as *mut CGPoint).cast(),
        )
    };
    unsafe { CFRelease(pos_val) };
    if !pos_ok {
        return None;
    }

    let size_val = copy_ax_attr(el, "AXSize")?;
    let mut sz = CGSize::default();
    let size_ok = unsafe {
        AXValueGetValue(
            size_val,
            K_AX_VALUE_CGSIZE_TYPE,
            (&mut sz as *mut CGSize).cast(),
        )
    };
    unsafe { CFRelease(size_val) };
    if !size_ok || sz.width <= 0.0 || sz.height <= 0.0 {
        return None;
    }

    Some(ScreenRect {
        x: pt.x as f32,
        y: pt.y as f32,
        width: sz.width as f32,
        height: sz.height as f32,
    })
}

fn ax_selected_range(el: AXUIElementRef) -> Option<CFRange> {
    let val = copy_ax_attr(el, "AXSelectedTextRange")?;
    let mut range = CFRange::default();
    let ok = unsafe {
        AXValueGetValue(
            val,
            K_AX_VALUE_CFRANGE_TYPE,
            (&mut range as *mut CFRange).cast(),
        )
    };
    unsafe { CFRelease(val) };
    ok.then_some(range)
}

fn ax_bounds_for_range(el: AXUIElementRef, location: isize, length: isize) -> Option<ScreenRect> {
    let range = CFRange {
        location: location.max(0),
        length: length.max(0),
    };
    let param = unsafe { AXValueCreate(K_AX_VALUE_CFRANGE_TYPE, (&range as *const CFRange).cast()) };
    if param.is_null() {
        return None;
    }
    let key = cf_str("AXBoundsForRange");
    if key.is_null() {
        unsafe { CFRelease(param) };
        return None;
    }
    let mut result: CFTypeRef = std::ptr::null();
    let err = unsafe { AXUIElementCopyParameterizedAttributeValue(el, key, param, &mut result) };
    unsafe {
        CFRelease(key);
        CFRelease(param);
    }
    if err != K_AX_ERROR_SUCCESS || result.is_null() {
        return None;
    }
    let mut rect = CGRect::default();
    let ok = unsafe {
        AXValueGetValue(
            result,
            K_AX_VALUE_CGRECT_TYPE,
            (&mut rect as *mut CGRect).cast(),
        )
    };
    unsafe { CFRelease(result) };
    if !ok || rect.size.height <= 0.0 {
        return None;
    }
    Some(ScreenRect {
        x: rect.origin.x as f32,
        y: rect.origin.y as f32,
        width: rect.size.width as f32,
        height: rect.size.height as f32,
    })
}

fn is_secure_field(el: AXUIElementRef) -> bool {
    let role = copy_ax_string(el, "AXRole").unwrap_or_default();
    let subrole = copy_ax_string(el, "AXSubrole").unwrap_or_default();
    role == "AXSecureTextField" || subrole == "AXSecureTextField"
}

/// Cheap frontmost-application identity check via native `NSWorkspace` (zero `osascript`,
/// zero Automation prompts, zero AX calls on non-matching apps).
pub fn foreground_agent(policy: &PrivacyPolicy) -> Option<String> {
    let (app_identity, pid) = frontmost_app_identity_and_pid()?;
    if let Some(agent_id) = policy.match_allowed_agent(&app_identity, "") {
        return Some(agent_id);
    }
    if policy.include_terminals && crate::platform::is_terminal_app_name(&app_identity) {
        let title = frontmost_window_title_ax(pid);
        return policy.match_allowed_agent(&app_identity, &title);
    }
    None
}

fn copy_focused_element() -> Option<AXUIElementRef> {
    if !unsafe { AXIsProcessTrusted() } {
        return None;
    }
    let sys = unsafe { AXUIElementCreateSystemWide() };
    if sys.is_null() {
        return None;
    }
    let focused = copy_ax_attr(sys, "AXFocusedUIElement");
    unsafe { CFRelease(sys) };
    focused
}

pub fn read_focused_draft(policy: &PrivacyPolicy) -> Option<FocusedDraft> {
    if !unsafe { AXIsProcessTrusted() } {
        return None;
    }
    // Native NSWorkspace allowlist check BEFORE touching AXUIElement.
    let (app_name, pid) = frontmost_app_identity_and_pid()?;
    let (agent_id, window_title) = if let Some(id) = policy.match_allowed_agent(&app_name, "") {
        (id, frontmost_window_title_ax(pid))
    } else if policy.include_terminals && crate::platform::is_terminal_app_name(&app_name) {
        let title = frontmost_window_title_ax(pid);
        let id = policy.match_allowed_agent(&app_name, &title)?;
        (id, title)
    } else {
        return None;
    };

    let focused = copy_focused_element()?;
    if is_secure_field(focused) {
        unsafe { CFRelease(focused) };
        return None;
    }

    let text = copy_ax_string(focused, "AXValue");
    let anchor = ax_element_rect(focused);
    let sel_range = ax_selected_range(focused);
    let caret_offset = sel_range.and_then(|r| usize::try_from(r.location).ok());
    let caret_bounds = sel_range.and_then(|r| {
        if r.location > 0 {
            ax_bounds_for_range(focused, r.location - 1, 1).map(|b| ScreenRect {
                x: b.x + b.width,
                y: b.y,
                width: 1.5,
                height: b.height,
            })
        } else {
            ax_bounds_for_range(focused, 0, 0).map(|b| ScreenRect {
                x: b.x,
                y: b.y,
                width: 1.5,
                height: b.height,
            })
        }
    });

    unsafe { CFRelease(focused) };

    Some(FocusedDraft {
        app_name,
        agent_id,
        window_title,
        text: text?,
        anchor,
        caret_bounds,
        caret_offset,
        can_replace_in_place: true,
    })
}

/// Query macOS `AXBoundsForRange` for `char_start..char_end` in the focused allowlisted input.
pub fn read_range_bounds(
    policy: &PrivacyPolicy,
    target: &ObservedTarget,
    char_start: usize,
    char_end: usize,
) -> Option<ScreenRect> {
    let (app_name, pid) = frontmost_app_identity_and_pid()?;
    let agent_id = policy.match_allowed_agent(&app_name, "").or_else(|| {
        if policy.include_terminals && crate::platform::is_terminal_app_name(&app_name) {
            let title = frontmost_window_title_ax(pid);
            policy.match_allowed_agent(&app_name, &title)
        } else {
            None
        }
    })?;
    if agent_id != target.agent_id || app_name != target.app_name {
        return None;
    }
    let focused = copy_focused_element()?;
    if is_secure_field(focused) {
        unsafe { CFRelease(focused) };
        return None;
    }
    let bounds = ax_bounds_for_range(
        focused,
        char_start as isize,
        char_end.saturating_sub(char_start) as isize,
    );
    unsafe { CFRelease(focused) };
    bounds.filter(|r| r.is_valid())
}

struct ClipboardRestoreGuard(Option<String>);
impl Drop for ClipboardRestoreGuard {
    fn drop(&mut self) {
        if let Some(ref prev) = self.0 {
            let _ = write_clipboard_text(prev);
        }
    }
}

/// Native AppKit `NSPasteboard.generalPasteboard.types` check (zero `osascript`).
fn clipboard_has_non_text() -> bool {
    let _pool = AutoreleasePool::new();
    unsafe {
        let pb_cls = objc_getClass(c"NSPasteboard".as_ptr());
        if pb_cls.is_null() {
            return false;
        }
        let pb = msg_send_0_id(pb_cls, sel_registerName(c"generalPasteboard".as_ptr()));
        if pb.is_null() {
            return false;
        }
        let types = msg_send_0_id(pb, sel_registerName(c"types".as_ptr()));
        if types.is_null() {
            return false;
        }
        let count = msg_send_0_usize(types, sel_registerName(c"count".as_ptr()));
        let obj_at = sel_registerName(c"objectAtIndex:".as_ptr());
        for i in 0..count {
            let item = msg_send_1_usize_id(types, obj_at, i);
            if let Some(uti) = nsstring_to_string(item) {
                let u = uti.to_ascii_lowercase();
                if u.contains("public.png")
                    || u.contains("public.tiff")
                    || u.contains("public.jpeg")
                    || u.contains("public.file-url")
                    || u.contains("nsfilenamespboardtype")
                {
                    return true;
                }
            }
        }
    }
    false
}

/// Post a native `CGEvent` Cmd+<key> chord (zero `osascript`, zero Automation permission).
fn post_cmd_key(virtual_key: u16) -> bool {
    unsafe {
        let down = CGEventCreateKeyboardEvent(std::ptr::null(), virtual_key, true);
        let up = CGEventCreateKeyboardEvent(std::ptr::null(), virtual_key, false);
        if down.is_null() || up.is_null() {
            if !down.is_null() {
                CFRelease(down.cast());
            }
            if !up.is_null() {
                CFRelease(up.cast());
            }
            return false;
        }
        CGEventSetFlags(down, K_CG_EVENT_FLAG_MASK_COMMAND);
        CGEventSetFlags(up, K_CG_EVENT_FLAG_MASK_COMMAND);
        CGEventPost(K_CG_HID_EVENT_TAP, down);
        CGEventPost(K_CG_HID_EVENT_TAP, up);
        CFRelease(down.cast());
        CFRelease(up.cast());
    }
    true
}

fn read_focused_ax_text() -> Option<String> {
    let focused = copy_focused_element()?;
    if is_secure_field(focused) {
        unsafe { CFRelease(focused) };
        return None;
    }
    let txt = copy_ax_string(focused, "AXValue");
    unsafe { CFRelease(focused) };
    txt
}

pub fn apply_text_in_place(new_text: &str) -> Result<(), String> {
    let app_name = frontmost_app_identity_and_pid()
        .map(|(a, _)| a)
        .unwrap_or_default();

    let focused = copy_focused_element()
        .ok_or_else(|| "No focused macOS AX element found.".to_string())?;
    if is_secure_field(focused) {
        unsafe { CFRelease(focused) };
        return Err("Refused password field".to_string());
    }

    let val_key = cf_str("AXValue");
    let val_str = cf_str(new_text);
    let set_err = unsafe { AXUIElementSetAttributeValue(focused, val_key, val_str) };
    unsafe {
        CFRelease(val_key);
        CFRelease(val_str);
        CFRelease(focused);
    }
    if set_err == K_AX_ERROR_SUCCESS {
        for _ in 0..4 {
            if read_focused_ax_text().as_deref() == Some(new_text) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    if crate::platform::is_terminal_app_name(&app_name) {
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

    if !post_cmd_key(K_VK_ANSI_A) {
        return Err("AXValue replacement failed and CGEvent Cmd+A failed.".to_string());
    }
    std::thread::sleep(Duration::from_millis(20));
    if !post_cmd_key(K_VK_ANSI_V) {
        return Err("AXValue replacement failed and CGEvent Cmd+V failed.".to_string());
    }

    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(35));
        if read_focused_ax_text().as_deref() == Some(new_text) {
            return Ok(());
        }
    }
    Err("Paste fallback did not change the focused prompt input.".to_string())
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

pub fn probe_accessibility_status() -> (bool, String) {
    let trusted = unsafe { AXIsProcessTrusted() };
    if trusted {
        (true, "macOS Accessibility permission granted".to_string())
    } else {
        (
            false,
            "Grant Accessibility permission to megacook in System Settings -> Privacy & Security -> Accessibility"
                .to_string(),
        )
    }
}
