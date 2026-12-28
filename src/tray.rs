//! Kept in the notification area (the menu bar on a Mac). Closing the window leaves Kept running
//! there (no CPU while idle), so the browser extension and agents can still save; it can also
//! start when you sign in, hidden, so saving works from the moment you do.

use std::sync::Mutex;

use rune::login_item::{LoginItemOptions, LoginItemStatus};
use rune::{AppHandle, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

use crate::ui::State;

/// The flag the Windows startup entry launches Kept with: start in the tray, no window.
pub const HIDDEN_FLAG: &str = "--hidden";

const ICON: &[u8] = include_bytes!("../assets/tray.png");
/// The menu bar wants a template: black on transparent, tinted by macOS, 18 pt.
const MAC_ICON: &[u8] = include_bytes!("../assets/tray-macos.png");
const MAC_ICON_2X: &[u8] = include_bytes!("../assets/tray-macos@2x.png");

fn icon() -> Result<TrayIcon, rune::TrayError> {
    if crate::os::MAC {
        return Ok(TrayIcon::from_png(MAC_ICON)?.with_representation(TrayIcon::from_png(MAC_ICON_2X)?).point_size(18.0, 18.0).template(true));
    }
    TrayIcon::from_png(ICON)
}

/// The icon lives as long as the app; dropping it removes the icon.
static TRAY: Mutex<Option<Tray>> = Mutex::new(None);

fn login_options() -> LoginItemOptions {
    LoginItemOptions::new().app_id("Kept").arg(HIDDEN_FLAG)
}

/// Whether Kept starts with Windows. Reads the registry: call it off the UI thread.
pub fn starts_with_windows() -> bool {
    rune::login_item::status_with(&login_options()) == LoginItemStatus::Enabled
}

/// Turns starting with Windows on or off; the result is whether it is now on. An entry the
/// person switched off in Task Manager stays off until they switch it back on there.
pub fn set_starts_with_windows(on: bool) -> Result<bool, String> {
    match rune::login_item::set_enabled_with(on, &login_options()) {
        Ok(LoginItemStatus::Enabled) => Ok(true),
        Ok(LoginItemStatus::RequiresApproval) if on => Err(if crate::os::MAC {
            "macOS needs your OK: turn Kept on in System Settings › General › Login Items.".into()
        } else {
            "Windows has Kept turned off in Task Manager › Startup apps. Turn it on there.".into()
        }),
        Ok(_) => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

fn menu(login: bool) -> Vec<TrayItem> {
    vec![
        TrayItem::action("open", "Open Kept"),
        TrayItem::Separator,
        TrayItem::check("login", crate::os::start_at_login(), login),
        TrayItem::Separator,
        TrayItem::action("quit", "Quit Kept"),
    ]
}

fn with_tray(f: impl FnOnce(&Tray)) {
    if let Some(tray) = TRAY.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        f(tray);
    }
}

/// Shows the icon. A click opens the window; the menu opens it, toggles starting with Windows,
/// or quits.
pub fn start(app: AppHandle<State>) {
    let icon = match icon() {
        Ok(icon) => icon,
        Err(e) => {
            eprintln!("kept: tray icon: {e}");
            return;
        }
    };
    let spec = TraySpec::new("cool.kept.app", "Kept", icon).tooltip("Kept").menu(menu(false));
    let tray = Tray::new(spec, move |event| match event {
        TrayEvent::Activate { token } => match token {
            Some(token) => app.activate(token),
            None => app.open(),
        },
        // Read the startup entry each time the menu opens, so it shows a change made in Task
        // Manager or in Settings.
        TrayEvent::MenuOpened => {
            let login = starts_with_windows();
            with_tray(|t| t.set_menu(menu(login)));
        }
        TrayEvent::Menu(id) => match id.as_str() {
            "open" => app.open(),
            "login" => {
                let result = set_starts_with_windows(!starts_with_windows());
                let login = result.as_ref().copied().unwrap_or_else(|_| starts_with_windows());
                with_tray(|t| t.set_menu(menu(login)));
                app.update(move |s: &mut State, tx| {
                    s.login = Some(login);
                    if let Err(e) = result {
                        s.toast(e, tx);
                    }
                });
            }
            "quit" => app.quit(),
            _ => {}
        },
        _ => {}
    });
    match tray {
        Ok(tray) => *TRAY.lock().unwrap_or_else(|e| e.into_inner()) = Some(tray),
        Err(e) => eprintln!("kept: tray unavailable: {e}"),
    }
}

/// Updates the menu's check after Settings changed the startup entry.
pub fn refresh(login: bool) {
    with_tray(|t| t.set_menu(menu(login)));
}

/// Removes the icon (at the end of `run`).
pub fn stop() {
    drop(TRAY.lock().unwrap_or_else(|e| e.into_inner()).take());
}
