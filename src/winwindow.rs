//! Kept's window and DWM's transition animations.
//!
//! When Windows animates a window (showing it, maximizing or restoring it), DWM crossfades a
//! snapshot of the old frame into the new one. Rune draws through a swap chain DWM composes on
//! its own, and that crossfade sometimes never finishes: the old frame stays on screen,
//! see-through, at the window's old size and place, over everything Kept draws after it (a
//! 1400 × 900 Kept on top of the maximized one, until the window is closed). Rune turns the
//! transitions off around its own full-screen changes for the same reason ("a transition ghost,
//! or a stale-size swap chain"); Kept turns them off for its window altogether. Maximizing and
//! minimizing then happen at once, without the animation.
//!
//! The window is made again each time it opens from the tray, so this runs on every new window:
//! from a WinEvent hook as Windows creates or shows it (before its first frame, while Rune keeps
//! it cloaked), and from the view as a fallback.

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Once;

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsWindow, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT,
};
use windows::core::BOOL;

/// The window the transitions were last turned off for.
static DONE: AtomicIsize = AtomicIsize::new(0);

/// Watch for Kept's windows as Windows makes them. Call on the UI thread (its message loop
/// delivers the events).
pub fn install() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        SetWinEventHook(EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, None, Some(on_event), std::process::id(), 0, WINEVENT_OUTOFCONTEXT);
    });
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, _event: u32, hwnd: HWND, object: i32, _child: i32, _thread: u32, _time: u32) {
    if object == OBJID_WINDOW.0 && is_kept_window(hwnd) {
        no_transitions(hwnd);
    }
}

/// From the view: make sure the window on screen now has them off (a cheap check once it has).
pub fn ensure() {
    let done = HWND(DONE.load(Ordering::Relaxed) as *mut _);
    if !done.0.is_null() && unsafe { IsWindow(Some(done)).as_bool() } {
        return;
    }
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(0));
    }
}

unsafe extern "system" fn each(hwnd: HWND, _: LPARAM) -> BOOL {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == std::process::id() && is_kept_window(hwnd) {
        no_transitions(hwnd);
    }
    BOOL(1)
}

/// Rune's top-level windows (not its message-only helpers, which have other classes).
fn is_kept_window(hwnd: HWND) -> bool {
    let mut class = [0u16; 32];
    let n = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    String::from_utf16_lossy(&class[..n.min(class.len())]) == "RuneWindow"
}

fn no_transitions(hwnd: HWND) {
    let on: BOOL = BOOL(1);
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const on).cast(), std::mem::size_of::<BOOL>() as u32);
    }
    if DONE.swap(hwnd.0 as isize, Ordering::Relaxed) != hwnd.0 as isize && std::env::var_os("KEPT_DEV").is_some() {
        eprintln!("kept: DWM transitions off for window {:?}", hwnd.0);
    }
}
