//! Native Win32 WebView2 COM memory controls (zero extra Cargo dependencies).
//!
//! Uses `tauri::WebviewWindow::with_webview` to invoke two official Edge WebView2
//! interfaces directly via COM `QueryInterface`:
//! - `ICoreWebView2_19::SetMemoryUsageTargetLevel(LOW)` — instructs Chromium/WebView2
//!   to aggressively trim V8 heaps, blink caches, and renderer working sets.
//! - `ICoreWebView2_3::TrySuspend()` / `Resume()` — suspends the hidden WebView2
//!   renderer when minimized to the system tray and resumes it cleanly on restore.

use std::{ffi::c_void, ptr};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

impl Guid {
    const fn from_u128(v: u128) -> Self {
        Self {
            data1: (v >> 96) as u32,
            data2: (v >> 80) as u16,
            data3: (v >> 64) as u16,
            data4: (v as u64).to_be_bytes(),
        }
    }
}

const S_OK: i32 = 0;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;

const IID_IUNKNOWN: Guid = Guid::from_u128(0x00000000_0000_0000_c000_000000000046);
// Verified against webview2-com-sys 0.39.1 bindings.rs:
const IID_ICOREWEBVIEW2_3: Guid = Guid::from_u128(0xa0d6df20_3b92_416d_aa0c_437a9c727857);
const IID_ICOREWEBVIEW2_19: Guid = Guid::from_u128(0x6921f954_79b0_437f_a997_c85811897c68);
const IID_ICOREWEBVIEW2_SETTINGS3: Guid = Guid::from_u128(0xfdb5ab74_af33_4854_84f0_0a631deb5eba);
const IID_TRY_SUSPEND_COMPLETED_HANDLER: Guid =
    Guid::from_u128(0x00f206a7_9d17_4605_91f6_4e8e4de192e3);

// Verified vtable method indices (including IUnknown[0..3]):
const VTBL_QUERY_INTERFACE: usize = 0;
const VTBL_RELEASE: usize = 2;
const VTBL_ICOREWEBVIEW2_3_TRY_SUSPEND: usize = 68;
const VTBL_ICOREWEBVIEW2_3_RESUME: usize = 69;
const VTBL_ICOREWEBVIEW2_19_SET_MEMORY_USAGE_TARGET_LEVEL: usize = 120;
const VTBL_ICOREWEBVIEW2_SETTINGS3_PUT_BROWSER_ACCEL_KEYS: usize = 24;

const COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL: i32 = 0;
const COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW: i32 = 1;

type QueryInterfaceFn =
    unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32;
type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
type TrySuspendFn = unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32;
type ResumeFn = unsafe extern "system" fn(*mut c_void) -> i32;
type SetMemoryUsageTargetLevelFn = unsafe extern "system" fn(*mut c_void, i32) -> i32;
type PutBoolFn = unsafe extern "system" fn(*mut c_void, i32) -> i32;

#[repr(C)]
struct NoopSuspendHandlerVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    invoke: unsafe extern "system" fn(*mut c_void, i32, i32) -> i32,
}

#[repr(C)]
struct NoopSuspendHandler {
    vtbl: *const NoopSuspendHandlerVtbl,
}

unsafe impl Sync for NoopSuspendHandler {}

unsafe extern "system" fn noop_qi(
    this: *mut c_void,
    riid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() {
        return E_NOINTERFACE;
    }
    if !riid.is_null() {
        let iid = unsafe { *riid };
        if iid == IID_IUNKNOWN || iid == IID_TRY_SUSPEND_COMPLETED_HANDLER {
            unsafe {
                *out = this;
            }
            return S_OK;
        }
    }
    unsafe {
        *out = ptr::null_mut();
    }
    E_NOINTERFACE
}

unsafe extern "system" fn noop_add_ref(_this: *mut c_void) -> u32 {
    1
}

unsafe extern "system" fn noop_release(_this: *mut c_void) -> u32 {
    1
}

unsafe extern "system" fn noop_invoke(
    _this: *mut c_void,
    _error_code: i32,
    _is_successful: i32,
) -> i32 {
    S_OK
}

static NOOP_SUSPEND_VTBL: NoopSuspendHandlerVtbl = NoopSuspendHandlerVtbl {
    query_interface: noop_qi,
    add_ref: noop_add_ref,
    release: noop_release,
    invoke: noop_invoke,
};

static NOOP_SUSPEND_HANDLER: NoopSuspendHandler = NoopSuspendHandler {
    vtbl: &NOOP_SUSPEND_VTBL,
};

unsafe fn query_interface(obj: *mut c_void, iid: &Guid) -> Option<*mut c_void> {
    if obj.is_null() {
        return None;
    }
    let vtbl = unsafe { *(obj as *const *const usize) };
    if vtbl.is_null() {
        return None;
    }
    let qi: QueryInterfaceFn = unsafe { std::mem::transmute(*vtbl.add(VTBL_QUERY_INTERFACE)) };
    let mut out: *mut c_void = ptr::null_mut();
    let hr = unsafe { qi(obj, iid, &mut out) };
    if hr >= 0 && !out.is_null() {
        Some(out)
    } else {
        None
    }
}

unsafe fn release_interface(obj: *mut c_void) {
    if obj.is_null() {
        return;
    }
    let vtbl = unsafe { *(obj as *const *const usize) };
    if !vtbl.is_null() {
        let release: ReleaseFn = unsafe { std::mem::transmute(*vtbl.add(VTBL_RELEASE)) };
        unsafe {
            let _ = release(obj);
        }
    }
}

/// Applies `ICoreWebView2_19::SetMemoryUsageTargetLevel` (`LOW` or `NORMAL`) on the
/// window's WebView2 instance. Silently ignores older WebView2 runtimes that do not
/// expose `ICoreWebView2_19`.
pub fn set_memory_usage_target(window: &tauri::WebviewWindow, low: bool) {
    let level = if low {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    };
    let _ = window.with_webview(move |wv| {
        let Ok(core) = (unsafe { wv.controller().CoreWebView2() }) else {
            return;
        };
        if std::mem::size_of_val(&core) != std::mem::size_of::<*mut c_void>() {
            return;
        }
        let raw = unsafe { *(&raw const core).cast::<*mut c_void>() };
        unsafe {
            if let Some(wv19) = query_interface(raw, &IID_ICOREWEBVIEW2_19) {
                let vtbl = *(wv19 as *const *const usize);
                if !vtbl.is_null() {
                    let set_level: SetMemoryUsageTargetLevelFn = std::mem::transmute(
                        *vtbl.add(VTBL_ICOREWEBVIEW2_19_SET_MEMORY_USAGE_TARGET_LEVEL),
                    );
                    let _ = set_level(wv19, level);
                }
                release_interface(wv19);
            }
        }
    });
}

/// Asks WebView2 to lower its memory target and suspend its renderer process
/// (`ICoreWebView2_3::TrySuspend`) while the window is hidden in the system tray,
/// and trims the Rust host working set. Safe no-op if the window is still visible.
pub fn suspend_if_hidden(window: &tauri::WebviewWindow) {
    if window.is_visible().unwrap_or(true) {
        return;
    }
    set_memory_usage_target(window, true);
    crate::native::trim_working_set();
    let _ = window.with_webview(move |wv| {
        let Ok(core) = (unsafe { wv.controller().CoreWebView2() }) else {
            return;
        };
        if std::mem::size_of_val(&core) != std::mem::size_of::<*mut c_void>() {
            return;
        }
        let raw = unsafe { *(&raw const core).cast::<*mut c_void>() };
        unsafe {
            if let Some(wv3) = query_interface(raw, &IID_ICOREWEBVIEW2_3) {
                let vtbl = *(wv3 as *const *const usize);
                if !vtbl.is_null() {
                    let try_suspend: TrySuspendFn =
                        std::mem::transmute(*vtbl.add(VTBL_ICOREWEBVIEW2_3_TRY_SUSPEND));
                    let handler = (&raw const NOOP_SUSPEND_HANDLER) as *mut c_void;
                    let _ = try_suspend(wv3, handler);
                }
                release_interface(wv3);
            }
        }
    });
}

/// Resumes a previously suspended WebView2 renderer (`ICoreWebView2_3::Resume`).
/// Safe no-op if WebView2 is not suspended.
pub fn resume(window: &tauri::WebviewWindow) {
    let _ = window.with_webview(move |wv| {
        let Ok(core) = (unsafe { wv.controller().CoreWebView2() }) else {
            return;
        };
        if std::mem::size_of_val(&core) != std::mem::size_of::<*mut c_void>() {
            return;
        }
        let raw = unsafe { *(&raw const core).cast::<*mut c_void>() };
        unsafe {
            if let Some(wv3) = query_interface(raw, &IID_ICOREWEBVIEW2_3) {
                let vtbl = *(wv3 as *const *const usize);
                if !vtbl.is_null() {
                    let resume_fn: ResumeFn =
                        std::mem::transmute(*vtbl.add(VTBL_ICOREWEBVIEW2_3_RESUME));
                    let _ = resume_fn(wv3);
                }
                release_interface(wv3);
            }
        }
    });
}

/// Enables or disables WebView2 browser accelerator keys (`F5`, `F12`, `Ctrl+F`,
/// `Ctrl+P`, `Ctrl+R`, `Ctrl+/-`, etc.) via `ICoreWebView2Settings3::put_AreBrowserAcceleratorKeysEnabled`.
/// Silently ignores older WebView2 runtimes that do not expose `ICoreWebView2Settings3`.
pub fn set_browser_accelerator_keys_enabled(window: &tauri::WebviewWindow, enabled: bool) {
    let val = i32::from(enabled);
    let _ = window.with_webview(move |wv| {
        let Ok(core) = (unsafe { wv.controller().CoreWebView2() }) else {
            return;
        };
        let Ok(settings) = (unsafe { core.Settings() }) else {
            return;
        };
        if std::mem::size_of_val(&settings) != std::mem::size_of::<*mut c_void>() {
            return;
        }
        let raw = unsafe { *(&raw const settings).cast::<*mut c_void>() };
        unsafe {
            if let Some(settings3) = query_interface(raw, &IID_ICOREWEBVIEW2_SETTINGS3) {
                let vtbl = *(settings3 as *const *const usize);
                if !vtbl.is_null() {
                    let put_enabled: PutBoolFn = std::mem::transmute(
                        *vtbl.add(VTBL_ICOREWEBVIEW2_SETTINGS3_PUT_BROWSER_ACCEL_KEYS),
                    );
                    let _ = put_enabled(settings3, val);
                }
                release_interface(settings3);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_from_u128_matches_rfc_fields() {
        assert_eq!(IID_ICOREWEBVIEW2_19.data1, 0x6921_f954);
        assert_eq!(IID_ICOREWEBVIEW2_19.data2, 0x79b0);
        assert_eq!(IID_ICOREWEBVIEW2_19.data3, 0x437f);
        assert_eq!(
            IID_ICOREWEBVIEW2_19.data4,
            [0xa9, 0x97, 0xc8, 0x58, 0x11, 0x89, 0x7c, 0x68]
        );
        assert_eq!(IID_ICOREWEBVIEW2_3.data1, 0xa0d6_df20);
        assert_eq!(IID_ICOREWEBVIEW2_3.data2, 0x3b92);
        assert_eq!(IID_ICOREWEBVIEW2_3.data3, 0x416d);
        assert_eq!(
            IID_ICOREWEBVIEW2_3.data4,
            [0xaa, 0x0c, 0x43, 0x7a, 0x9c, 0x72, 0x78, 0x57]
        );
        assert_eq!(IID_ICOREWEBVIEW2_SETTINGS3.data1, 0xfdb5_ab74);
        assert_eq!(IID_ICOREWEBVIEW2_SETTINGS3.data2, 0xaf33);
        assert_eq!(IID_ICOREWEBVIEW2_SETTINGS3.data3, 0x4854);
        assert_eq!(
            IID_ICOREWEBVIEW2_SETTINGS3.data4,
            [0x84, 0xf0, 0x0a, 0x63, 0x1d, 0xeb, 0x5e, 0xba]
        );
    }

    #[test]
    fn noop_suspend_handler_answers_query_interface() {
        let mut out: *mut c_void = ptr::null_mut();
        let this = (&raw const NOOP_SUSPEND_HANDLER) as *mut c_void;
        let hr = unsafe { noop_qi(this, &IID_TRY_SUSPEND_COMPLETED_HANDLER, &mut out) };
        assert_eq!(hr, S_OK);
        assert_eq!(out, this);

        let hr_bad = unsafe { noop_qi(this, &IID_ICOREWEBVIEW2_19, &mut out) };
        assert_eq!(hr_bad, E_NOINTERFACE);
        assert!(out.is_null());
    }
}
