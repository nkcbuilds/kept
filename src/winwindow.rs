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
//! It has to happen before the animation starts. The window is made again each time it opens
//! from the tray, and Rune shows it at its restored size and then maximizes it within one turn
//! of its loop, so anything that waits for the loop (a WinEvent, the first frame) is too late.
//! A CBT hook on the UI thread runs inside the calls themselves: as the window is created, and
//! just before every maximize, minimize or restore, which also covers Rune turning the
//! transitions back on after hiding the window (`hide_now`).

use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, EnumWindows, GetClassNameW, GetWindowThreadProcessId, HCBT_ACTIVATE, HCBT_CREATEWND, HCBT_MINMAX, HHOOK, SetWindowsHookExW, WH_CBT,
};
use windows::core::BOOL;

/// The hook is in: the view's fallback has nothing to do.
static HOOKED: AtomicBool = AtomicBool::new(false);
/// The window the transitions were last turned off for, for the dev log.
static LAST: AtomicIsize = AtomicIsize::new(0);

/// Hooks the calling thread's window creation and min/max. Call on the UI thread, the one
/// that makes the windows.
pub fn install() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let hook = unsafe { SetWindowsHookExW(WH_CBT, Some(cbt), None, GetCurrentThreadId()) };
        HOOKED.store(hook.is_ok(), Ordering::Relaxed);
    });
}

unsafe extern "system" fn cbt(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // For all three, wparam is the window it's about to act on.
    if (code == HCBT_CREATEWND as i32 || code == HCBT_MINMAX as i32 || code == HCBT_ACTIVATE as i32) && wparam.0 != 0 {
        let hwnd = HWND(wparam.0 as *mut _);
        if is_kept_window(hwnd) {
            no_transitions(hwnd, code == HCBT_CREATEWND as i32);
        }
    }
    unsafe { CallNextHookEx(Some(HHOOK::default()), code, wparam, lparam) }
}

/// From the view: only when the hook couldn't go in, turn them off for the windows there are.
pub fn ensure() {
    if HOOKED.load(Ordering::Relaxed) {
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
        no_transitions(hwnd, false);
    }
    BOOL(1)
}

/// Rune's top-level windows (not its message-only helpers, which have other classes).
fn is_kept_window(hwnd: HWND) -> bool {
    let mut class = [0u16; 32];
    let n = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    String::from_utf16_lossy(&class[..n.min(class.len())]) == "RuneWindow"
}

/// Kept turned Rune's CPU-first opening off for this process (see `reopen_on_gpu`).
static GPU_REOPEN: AtomicBool = AtomicBool::new(false);

/// After the first window: windows made again (from the tray) open straight on the GPU.
///
/// A window normally shows its first frames drawn on the CPU and hands over to the GPU a moment
/// later. That's what makes Kept start fast, but the handover happens while Windows is still
/// showing and maximizing the window, and it's where both of the window's lasting glitches
/// came from: a see-through copy of the window left on screen, and a panel half drawn until
/// something in it changed. Reopening from the tray on the GPU takes ~50 ms longer
/// (≈ 120 ms instead of ≈ 65 ms) and has no handover; the first start keeps the fast path.
/// Rune reads `RUNE_CPU_FIRST` each time it makes a window. A value set from outside is left
/// alone.
pub fn reopen_on_gpu() {
    if GPU_REOPEN.load(Ordering::Relaxed) || std::env::var_os("RUNE_CPU_FIRST").is_some() {
        return;
    }
    // SAFETY: called on the UI thread as the window closes. On Windows the environment is the
    // OS's own, behind its lock, and Rust's std takes its env lock too.
    unsafe { std::env::set_var("RUNE_CPU_FIRST", "off") };
    GPU_REOPEN.store(true, Ordering::Relaxed);
}

/// Keeps Kept's own setting from `reopen_on_gpu` out of a Kept started from this one (after an
/// update), which should start the fast way.
pub fn clean_env(c: &mut std::process::Command) {
    if GPU_REOPEN.load(Ordering::Relaxed) {
        c.env_remove("RUNE_CPU_FIRST");
    }
}

fn no_transitions(hwnd: HWND, created: bool) {
    let on: BOOL = BOOL(1);
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const on).cast(), std::mem::size_of::<BOOL>() as u32);
    }
    if (created || LAST.swap(hwnd.0 as isize, Ordering::Relaxed) != hwnd.0 as isize) && std::env::var_os("KEPT_DEV").is_some() {
        LAST.store(hwnd.0 as isize, Ordering::Relaxed);
        eprintln!("kept: DWM transitions off for window {:?}{}", hwnd.0, if created { " as it was created" } else { "" });
    }
}
