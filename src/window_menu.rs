use crate::preferences::WindowLockMode;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tauri::{Emitter, Manager, WebviewWindow};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetCursorPos, HTCAPTION, HTSYSMENU, PostMessageW, SC_KEYMENU, SC_MAXIMIZE, SC_MINIMIZE,
            SC_MOUSEMENU, SC_MOVE, SC_RESTORE, SC_SIZE, WM_NCDESTROY, WM_NCRBUTTONUP,
            WM_SYSCOMMAND,
        },
    },
};

fn eligible(label: &str) -> bool {
    label == "main" || crate::popouts::is_popout(label)
}

pub fn install(window: &WebviewWindow) -> tauri::Result<()> {
    let owned = window.clone();
    window.run_on_main_thread(move || {
        let Ok(handle) = owned.hwnd() else { return };
        let data = Box::into_raw(Box::new(owned));
        // The HWND owns this reference until WM_NCDESTROY.
        if unsafe { SetWindowSubclass(handle.0, Some(window_proc), 1, data as usize) } == 0 {
            unsafe { drop(Box::from_raw(data)) };
            eprintln!("CoreWatch could not install its window menu hook.");
        }
    })
}

#[derive(Clone, Copy, Serialize)]
pub struct MenuPoint {
    x: i32,
    y: i32,
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let data = data as *mut WebviewWindow;
    if message == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(hwnd, Some(window_proc), id);
            drop(Box::from_raw(data));
        }
    } else {
        let system_command = (wparam & 0xfff0) as u32;
        let mouse = (message == WM_SYSCOMMAND && system_command == SC_MOUSEMENU)
            || (message == WM_NCRBUTTONUP && matches!(wparam as u32, HTCAPTION | HTSYSMENU));
        if !mouse
            && message == WM_SYSCOMMAND
            && system_command == SC_KEYMENU
            && crate::input_lab::is_keyboard_hotkey_lock_active()
        {
            return 0;
        }
        let keyboard = message == WM_SYSCOMMAND && system_command == SC_KEYMENU && lparam == 32;
        if mouse || keyboard {
            let mut point = POINT::default();
            let location = if mouse
                && unsafe { GetCursorPos(&mut point) } != 0
                && unsafe { ScreenToClient(hwnd, &mut point) } != 0
            {
                Some(MenuPoint {
                    x: point.x,
                    y: point.y,
                })
            } else {
                None
            };
            let window = unsafe { (*data).clone() };
            if window
                .emit_to(window.label(), "corewatch-window-menu", location)
                .is_ok()
            {
                return 0;
            }
        }
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

#[derive(Serialize)]
pub struct MenuState {
    restore: bool,
    move_window: bool,
    size: bool,
    minimize: bool,
    maximize: bool,
}

#[tauri::command]
pub fn window_menu_state(window: WebviewWindow) -> Result<MenuState, String> {
    if !eligible(window.label()) {
        return Err("This window has no CoreWatch menu.".into());
    }
    let lock = if window.label() == "main" {
        *crate::lock_or_recover(&window.state::<Arc<crate::Dashboard>>().window_lock_mode)
    } else {
        WindowLockMode::None
    };
    let maximized = window.is_maximized().unwrap_or(false);
    let restored = !maximized && !window.is_minimized().unwrap_or(false);
    Ok(MenuState {
        restore: !restored && lock != WindowLockMode::All,
        move_window: restored && lock == WindowLockMode::None,
        size: restored && lock != WindowLockMode::All && window.is_resizable().unwrap_or(false),
        minimize: window.is_minimizable().unwrap_or(false),
        maximize: !maximized
            && lock != WindowLockMode::All
            && window.is_maximizable().unwrap_or(false),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowMenuAction {
    Show,
    Restore,
    MoveWindow,
    Size,
    Minimize,
    Maximize,
}

#[tauri::command]
pub fn window_menu_action(window: WebviewWindow, action: WindowMenuAction) -> Result<(), String> {
    let state = window_menu_state(window.clone())?;
    let (command, parameter) = match action {
        WindowMenuAction::Show => (SC_KEYMENU, 32),
        WindowMenuAction::Restore if state.restore => (SC_RESTORE, 0),
        WindowMenuAction::MoveWindow if state.move_window => (SC_MOVE, 0),
        WindowMenuAction::Size if state.size => (SC_SIZE, 0),
        WindowMenuAction::Minimize if state.minimize => (SC_MINIMIZE, 0),
        WindowMenuAction::Maximize if state.maximize => (SC_MAXIMIZE, 0),
        _ => return Err("This window command is unavailable.".into()),
    };
    let hwnd = window.hwnd().map_err(|error| error.to_string())?;
    if unsafe { PostMessageW(hwnd.0, WM_SYSCOMMAND, command as WPARAM, parameter) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

#[tauri::command]
pub fn window_is_fullscreen(window: WebviewWindow) -> Result<bool, String> {
    window.is_fullscreen().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn toggle_window_fullscreen(
    window: WebviewWindow,
    fullscreen: Option<bool>,
) -> Result<bool, String> {
    let target = fullscreen.unwrap_or_else(|| !window.is_fullscreen().unwrap_or(false));
    window
        .set_fullscreen(target)
        .map_err(|error| error.to_string())?;
    Ok(target)
}
