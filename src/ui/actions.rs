//! Commands: selection, keyboard shortcuts, context menus and the dialogs they open.

use std::path::PathBuf;

use rune::{
    ClipboardContent, ClipboardImage, FileDialogOptions, Key, KeyEvent, Mods, PointerPress, PopupAnchor, PopupItem, PopupMenu,
    TextEdit, Tx,
};

use super::{UpdateState, ConfirmAction, Modal, QuickLook, RuleDraft, State};
use crate::filter::View;
use crate::library::Patch;
use crate::model::{Kind, Rule, RuleField, RuleOp};
use crate::ops;

// Selection ------------------------------------------------------------------------------------

pub fn click_item(s: &mut State, id: &str, mods: Mods) {
    s.popover = None;
    if mods.ctrl || mods.cmd {
        if let Some(i) = s.selection.iter().position(|x| x == id) {
            s.selection.remove(i);
        } else {
            s.selection.push(id.to_string());
        }
        s.selection_changed();
        s.anchor = Some(id.to_string());
    } else if mods.shift
        && let Some(a) = s.anchor.clone()
    {
        let (list, _) = s.list();
        let (Some(i), Some(j)) = (list.iter().position(|x| *x == a), list.iter().position(|x| x == id)) else {
            s.select_only(id);
            return;
        };
        let (lo, hi) = if i <= j { (i, j) } else { (j, i) };
        s.selection = list[lo..=hi].to_vec();
        s.selection_changed();
    } else {
        s.select_only(id);
        return;
    }
    s.ins.id = Some(String::new()); // force a reload
    s.load_inspector();
}

pub fn open_quick(s: &mut State, id: &str) {
    let player = {
        let lib = s.store.lock();
        lib.get(id).filter(|it| matches!(it.kind, Kind::Video | Kind::Audio)).and_then(|it| lib.file_path(it).map(|p| (p, it.kind))).map(|(p, kind)| {
            let pl = rune::Player::new(rune::MediaSource::from(p));
            pl.set_looping(kind == Kind::Video);
            if kind == Kind::Video {
                pl.set_muted(!s.settings.video_sound);
            }
            pl.play();
            if let Some(w) = s.waker.clone() {
                pl.set_waker(w);
            }
            pl
        })
    };
    s.quick = Some(QuickLook::new(id.to_string(), player));
    if !s.selection.iter().any(|x| x == id) {
        s.select_only(id);
    }
    // Once a picture has been open a moment (not while flicking past with the arrows), start
    // loading its original, so the first zoom is sharp at once instead of decoding mid-gesture.
    if let Some(h) = s.handle.clone() {
        let id = id.to_string();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(350));
            h.update(move |s: &mut State, _| {
                if let Some(q) = s.quick.as_ref().filter(|q| q.id == id) {
                    q.sharp.set(true);
                }
            });
        });
    }
}

/// Quick Look is showing a picture that can zoom (not while pinning comments).
fn quick_zooms(s: &State) -> bool {
    let Some(q) = &s.quick else { return false };
    !q.comments && s.store.lock().get(&q.id).is_some_and(|it| it.kind == crate::model::Kind::Image)
}

/// Sound on or off for videos in Quick Look, remembered for the next.
pub fn toggle_sound(s: &mut State) {
    let Some(p) = s.quick.as_ref().and_then(|q| q.player.clone()) else { return };
    let muted = !p.muted();
    p.set_muted(muted);
    let video = s.quick.as_ref().is_some_and(|q| s.store.lock().get(&q.id).is_some_and(|it| it.kind == Kind::Video));
    if video {
        s.settings.video_sound = !muted;
        s.save_settings();
    }
}

fn quick_player(s: &State) -> Option<rune::Player> {
    s.quick.as_ref().and_then(|q| q.player.clone())
}

fn quick_model(s: &State) -> bool {
    let Some(q) = &s.quick else { return false };
    s.store.lock().get(&q.id).is_some_and(|it| it.kind == crate::model::Kind::File && crate::model3d::is_model(&it.ext))
}

pub fn close_quick(s: &mut State) {
    if let Some(q) = s.quick.take()
        && let Some(p) = q.player
    {
        p.pause();
    }
    s.evict_large_images();
}

fn step_quick(s: &mut State, delta: isize) {
    let Some(cur) = s.quick.as_ref().map(|q| q.id.clone()) else { return };
    let (list, _) = s.list();
    let Some(i) = list.iter().position(|x| *x == cur) else { return };
    let j = (i as isize + delta).clamp(0, list.len() as isize - 1) as usize;
    if j != i {
        let id = list[j].clone();
        close_quick(s);
        s.select_only(&id);
        open_quick(s, &id);
    }
}

fn move_selection(s: &mut State, dx: isize, dy: isize, tx: &mut Tx) {
    let (list, _) = s.list();
    if list.is_empty() {
        return;
    }
    let cur = s.anchor.clone().or_else(|| s.selection.last().cloned());
    let next = match cur.as_ref().and_then(|c| list.iter().position(|x| x == c)) {
        None => list[0].clone(),
        Some(i) if dy == 0 => list[(i as isize + dx).clamp(0, list.len() as isize - 1) as usize].clone(),
        Some(i) => {
            let grid = s.cache.borrow().grid.clone();
            match grid.and_then(|g| {
                let (r, c) = g.find_pos(&list, &list[i])?;
                let nr = (r as isize + dy).clamp(0, g.rows.len() as isize - 1) as usize;
                let row = &g.rows[nr];
                // The cell in the next row nearest the same x.
                let x: f32 = g.rows[r].cells[..c].iter().map(|c| c.w + super::theme::GAP).sum::<f32>() + g.rows[r].cells[c].w / 2.0;
                let mut acc = 0.0;
                let mut best = list.get(row.cells.last()?.list_pos)?.clone();
                for cell in &row.cells {
                    if x <= acc + cell.w + super::theme::GAP {
                        best = list.get(cell.list_pos)?.clone();
                        break;
                    }
                    acc += cell.w + super::theme::GAP;
                }
                Some(best)
            }) {
                Some(id) => id,
                None => return,
            }
        }
    };
    s.select_only(&next);
    tx.scroll_into_view(format!("tile-{next}"));
}

// Keyboard -------------------------------------------------------------------------------------

pub fn on_key(s: &mut State, k: &KeyEvent, tx: &mut Tx) -> bool {
    let m = k.mods;
    let plain = !m.cmd && !m.ctrl && !m.alt;
    match &k.key {
        Key::Escape => {
            if let Some(q) = s.quick.as_mut().filter(|q| q.draft.is_some()) {
                q.draft = None;
            } else if s.quick.is_some() {
                close_quick(s);
            } else if s.modal.is_some() {
                s.modal = None;
            } else if s.popover.is_some() {
                s.popover = None;
            } else if !s.selection.is_empty() {
                s.selection.clear();
                s.selection_changed();
                s.load_inspector();
            } else {
                return false;
            }
            true
        }
        _ if s.modal.is_some() => false,
        // A video or a sound in Quick Look: K plays and pauses, M mutes, comma and period step a
        // frame, Shift+arrows jump 5 seconds (plain arrows still go to the next item).
        Key::Text(t) if plain && quick_player(s).is_some() && matches!(t.as_str(), "k" | "K" | "m" | "M" | "," | "." | "<" | ">") => {
            let p = quick_player(s).expect("checked above");
            match t.as_str() {
                "k" | "K" => {
                    if p.is_playing() { p.pause() } else { p.play() }
                }
                "m" | "M" => toggle_sound(s),
                "," | "<" => p.step(if m.shift { -10 } else { -1 }),
                _ => p.step(if m.shift { 10 } else { 1 }),
            }
            if let Some(q) = s.quick.as_ref() {
                q.video.sync(&p);
            }
            true
        }
        Key::Left | Key::Right if m.shift && !m.ctrl && !m.alt && quick_player(s).is_some() => {
            let p = quick_player(s).expect("checked above");
            let back = matches!(k.key, Key::Left);
            let len = p.duration().unwrap_or(f64::MAX);
            p.seek((p.time() + if back { -5.0 } else { 5.0 }).clamp(0.0, len));
            true
        }
        // A 3D model in Quick Look: R back to the first view, W for the wireframe.
        Key::Text(t) if plain && quick_model(s) && matches!(t.as_str(), "r" | "R" | "w" | "W") => {
            if let Some(q) = s.quick.as_mut() {
                let m = q.model.get_mut();
                if t.eq_ignore_ascii_case("r") {
                    m.cam = m.home;
                } else {
                    m.wire = !m.wire;
                }
            }
            true
        }
        Key::Text(t) if plain && s.quick.is_some() && (t == "c" || t == "C") => {
            if let Some(q) = s.quick.as_mut() {
                q.comments = !q.comments;
                q.draft = None;
                q.fit(); // comments pin to the whole picture
            }
            true
        }
        // Zoom in Quick Look: + and - (with or without Ctrl), Ctrl+0 to fit, Ctrl+1 for actual pixels.
        Key::Text(t) if plain && quick_zooms(s) && matches!(t.as_str(), "+" | "=" | "-" | "_") => {
            if let Some(q) = s.quick.as_mut() {
                q.zoom_by(if t == "-" || t == "_" { 1.0 / 1.25 } else { 1.25 });
            }
            true
        }
        Key::Command(c) if quick_zooms(s) && matches!(c, '=' | '+' | '-' | '0' | '1') => {
            if let Some(q) = s.quick.as_mut() {
                match c {
                    '0' => q.fit(),
                    '1' => {
                        let [sw, sh, ..] = q.geom.get();
                        q.actual_at(sw / 2.0, sh / 2.0);
                    }
                    '-' => q.zoom_by(1.0 / 1.25),
                    _ => q.zoom_by(1.25),
                }
            }
            true
        }
        // The next picture replaces this one at once: a cross-fade ghosts the two together.
        Key::Left if s.quick.is_some() => {
            step_quick(s, -1);
            tx.instant();
            true
        }
        Key::Right if s.quick.is_some() => {
            step_quick(s, 1);
            tx.instant();
            true
        }
        Key::Text(t) if t == " " && plain => {
            if s.quick.is_some() {
                close_quick(s);
            } else if let Some(id) = s.selection.first().cloned() {
                open_quick(s, &id);
            }
            true
        }
        Key::Enter if plain && s.quick.is_none() => {
            if let Some(id) = s.selection.first().cloned() {
                open_quick(s, &id);
            }
            true
        }
        Key::Left if plain => {
            move_selection(s, -1, 0, tx);
            true
        }
        Key::Right if plain => {
            move_selection(s, 1, 0, tx);
            true
        }
        Key::Up if plain => {
            move_selection(s, 0, -1, tx);
            true
        }
        Key::Down if plain => {
            move_selection(s, 0, 1, tx);
            true
        }
        Key::Delete | Key::Backspace if !s.selection.is_empty() => {
            if s.view == View::Trash || m.shift {
                s.modal = Some(Modal::Confirm {
                    title: format!("Delete {} item{} forever?", s.selection.len(), if s.selection.len() == 1 { "" } else { "s" }),
                    body: "The files are removed from disk. This can't be undone.".into(),
                    action: ConfirmAction::DeleteForever(s.selection.clone()),
                });
            } else {
                trash_selected(s, tx);
            }
            true
        }
        Key::Command(c) => match c {
            'a' => {
                let (list, _) = s.list();
                s.selection = list.to_vec();
                s.selection_changed();
                s.ins.id = Some(String::new());
                s.load_inspector();
                true
            }
            'f' | 'k' => {
                s.search_open = true;
                tx.focus("search-field", true);
                true
            }
            '\\' => {
                s.show_sidebar = !s.show_sidebar;
                true
            }
            'o' => {
                import_dialog(s, tx);
                true
            }
            'l' => {
                open_add_link(s);
                true
            }
            'n' if m.shift => {
                open_folder_editor(s, None, s.current_folder());
                true
            }
            'n' => {
                open_note(s);
                true
            }
            'c' if !s.selection.is_empty() => {
                copy_selected(s, tx);
                true
            }
            'z' if !s.last_trashed.is_empty() => {
                undo_trash(s, tx);
                true
            }
            '=' | '+' => {
                s.thumb = (s.thumb * 1.15).min(520.0);
                true
            }
            '-' => {
                s.thumb = (s.thumb / 1.15).max(90.0);
                true
            }
            ',' => {
                s.modal = Some(Modal::Settings { tab: super::tab::GENERAL });
                true
            }
            'i' => {
                s.show_inspector = !s.show_inspector;
                true
            }
            _ => false,
        },
        Key::Text(t) if plain && t.len() == 1 => {
            let c = t.chars().next().unwrap_or(' ');
            match c {
                '0'..='5' if !s.selection.is_empty() => {
                    let v = c as u8 - b'0';
                    let ids = s.selection.clone();
                    let p = Patch { rating: Some(v), ..Default::default() };
                    s.store.edit(|lib| ids.iter().for_each(|id| {
                        lib.update(id, &p);
                    }));
                    s.toast(if v == 0 { "Rating cleared".to_string() } else { format!("Rated {}", "\u{2605}".repeat(v as usize)) }, tx);
                    true
                }
                'f' | 'F' => {
                    s.show_filter_bar = !s.show_filter_bar;
                    true
                }
                'l' | 'L' if !s.selection.is_empty() => {
                    toggle_like(s, tx);
                    true
                }
                'i' | 'I' => {
                    s.show_inspector = !s.show_inspector;
                    true
                }
                't' | 'T' if s.selection.len() == 1 => {
                    s.show_inspector = true;
                    tx.focus("ins-tag", true);
                    true
                }
                _ => false,
            }
        }
        _ => false,
    }
}

// Item commands --------------------------------------------------------------------------------

/// Like the selection, or unlike it when everything in it is already liked.
pub fn toggle_like(s: &mut State, tx: &mut Tx) {
    let ids = s.selection.clone();
    let all_liked = {
        let lib = s.store.lock();
        ids.iter().all(|id| lib.get(id).is_some_and(|it| it.liked))
    };
    set_liked(s, &ids, !all_liked);
    s.toast(if all_liked { "Removed from Likes" } else { "Added to Likes" }, tx);
}

pub fn set_liked(s: &mut State, ids: &[String], on: bool) {
    let p = Patch { liked: Some(on), ..Default::default() };
    s.store.edit(|lib| ids.iter().for_each(|id| {
        lib.update(id, &p);
    }));
}

pub fn trash_selected(s: &mut State, tx: &mut Tx) {
    let ids = std::mem::take(&mut s.selection);
    if ids.is_empty() {
        return;
    }
    s.selection_changed();
    let n = ids.len();
    s.last_trashed = ids.clone();
    s.store.edit(|lib| lib.trash(&ids));
    close_quick(s);
    s.load_inspector();
    s.toast(format!("Moved {n} item{} to the trash · {} to undo", if n == 1 { "" } else { "s" }, crate::os::keys("Ctrl+Z")), tx);
}

pub fn undo_trash(s: &mut State, tx: &mut Tx) {
    let ids = std::mem::take(&mut s.last_trashed);
    if ids.is_empty() {
        return;
    }
    let still_trashed: Vec<String> = {
        let lib = s.store.lock();
        ids.into_iter().filter(|id| lib.get(id).is_some_and(|it| !it.is_live())).collect()
    };
    if still_trashed.is_empty() {
        return;
    }
    let n = still_trashed.len();
    s.store.edit(|lib| lib.restore(&still_trashed));
    s.selection = still_trashed;
    s.selection_changed();
    s.load_inspector();
    s.toast(format!("Restored {n} item{}", if n == 1 { "" } else { "s" }), tx);
}

pub fn restore_selected(s: &mut State, tx: &mut Tx) {
    let ids = std::mem::take(&mut s.selection);
    s.selection_changed();
    let n = ids.len();
    s.store.edit(|lib| lib.restore(&ids));
    s.load_inspector();
    s.toast(format!("Restored {n} item{}", if n == 1 { "" } else { "s" }), tx);
}

fn selected_files(s: &State) -> Vec<PathBuf> {
    let lib = s.store.lock();
    s.selection.iter().filter_map(|id| lib.get(id).and_then(|it| lib.file_path(it))).collect()
}

pub fn open_selected(s: &mut State, tx: &mut Tx) {
    let targets: Vec<(Option<PathBuf>, String)> = {
        let lib = s.store.lock();
        s.selection
            .iter()
            .take(8)
            .filter_map(|id| lib.get(id).map(|it| (lib.file_path(it), it.url.clone())))
            .collect()
    };
    for (file, url) in targets {
        if let Some(p) = file {
            let _ = tx.open_path(p);
        } else if !url.is_empty() {
            let _ = tx.open_url(&url);
        }
    }
}

pub fn reveal_selected(s: &mut State, tx: &mut Tx) {
    if let Some(p) = selected_files(s).into_iter().next() {
        let _ = tx.reveal_path(p);
    }
}

pub fn copy_selected(s: &mut State, tx: &mut Tx) {
    let Some(first) = s.first_selected_item() else { return };
    let files = selected_files(s);
    if files.is_empty() {
        let text = match first.kind {
            Kind::Note => first.content.clone(),
            _ => first.url.clone(),
        };
        tx.copy(text);
        s.toast("Copied", tx);
        return;
    }
    let text = files.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>().join("\n");
    let msg = if files.len() == 1 { "Copied".to_string() } else { format!("Copied {} files", files.len()) };
    // Non-images and already-PNG files copy immediately; converting a large JPEG/WebP to PNG
    // runs off the UI thread so Ctrl+C never stalls the window.
    if first.kind != Kind::Image {
        tx.copy_rich(ClipboardContent::new(text).with_files(files));
        s.toast(msg, tx);
        return;
    }
    let Some(handle) = s.handle.clone() else {
        let mut c = ClipboardContent::new(text).with_files(files.clone());
        if let Some(png) = to_png(&files[0])
            && let Some(img) = ClipboardImage::from_png(png)
        {
            c = c.with_image(img);
        }
        tx.copy_rich(c);
        s.toast(msg, tx);
        return;
    };
    let first_path = files[0].clone();
    std::thread::spawn(move || {
        let png = to_png(&first_path);
        handle.update(move |s: &mut State, tx| {
            let mut c = ClipboardContent::new(text).with_files(files);
            if let Some(png) = png
                && let Some(img) = ClipboardImage::from_png(png)
            {
                c = c.with_image(img);
            }
            tx.copy_rich(c);
            s.toast(msg, tx);
        });
    });
}

fn to_png(path: &std::path::Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    if crate::library::sniff_ext(&bytes) == "png" {
        return Some(bytes);
    }
    #[cfg(windows)]
    let img = crate::wicimage::decode(crate::wicimage::Source::Bytes(&bytes), 4096)
        .map(|d| d.img)
        .or_else(|| image::load_from_memory(&bytes).ok())?;
    #[cfg(target_os = "macos")]
    let img = image::load_from_memory(&bytes).ok().or_else(|| crate::macos::decode(path, 4096).map(|(i, _)| i))?;
    #[cfg(not(any(windows, target_os = "macos")))]
    let img = image::load_from_memory(&bytes).ok()?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

fn add_selection_to_folder(s: &mut State, folder: &str, tx: &mut Tx) {
    let ids = s.selection.clone();
    let p = Patch { add_folders: vec![folder.to_string()], ..Default::default() };
    s.store.edit(|lib| ids.iter().for_each(|id| {
        lib.update(id, &p);
    }));
    let name = s.store.lock().folder_path_name(folder);
    s.toast(format!("Added to {name}"), tx);
}

fn folders_menu(s: &State) -> PopupMenu {
    let lib = s.store.lock();
    let mut entries: Vec<(String, String)> = lib.data.folders.iter().map(|f| (lib.folder_path_name(&f.id), f.id.clone())).collect();
    entries.sort();
    let mut m = PopupMenu::new();
    for (name, id) in entries {
        m = m.item(PopupItem::new(format!("f:{id}"), name));
    }
    m.separator().item(PopupItem::new("newfolder", "New collection…"))
}

pub fn folder_pick_menu(s: &mut State, anchor: &str, tx: &mut Tx) {
    let menu = folders_menu(s);
    tx.popup_menu(menu, anchor, |s: &mut State, pick, tx| match pick {
        Some("newfolder") => open_folder_editor(s, None, None),
        Some(p) if p.starts_with("f:") => add_selection_to_folder(s, &p[2..], tx),
        _ => {}
    });
}

pub fn pick_tag_menu(s: &mut State, anchor: &str, tx: &mut Tx) {
    let tags = s.store.lock().tag_counts();
    let mut menu = PopupMenu::new();
    if tags.is_empty() {
        menu = menu.item(PopupItem::new("none", "No tags yet: type one and press Enter").enabled(false));
    }
    for (t, n) in tags.iter().take(40) {
        menu = menu.item(PopupItem::new(format!("t:{t}"), format!("{t}  ({n})")));
    }
    tx.popup_menu(menu, anchor, |s: &mut State, pick, _| {
        if let Some(t) = pick.and_then(|p| p.strip_prefix("t:")) {
            let ids = s.selection.clone();
            let p = Patch { add_tags: vec![t.to_string()], ..Default::default() };
            s.store.edit(|lib| ids.iter().for_each(|id| {
                lib.update(id, &p);
            }));
        }
    });
}

/// Download the full-size version of a picture or video that was saved small, in place of it.
pub fn get_full_size(s: &mut State, id: &str, tx: &mut Tx) {
    let Some(h) = s.handle.clone() else { return };
    s.toast("Looking for the full-size version…", tx);
    let store = s.store.clone();
    let id = id.to_string();
    std::thread::spawn(move || {
        let r = crate::upgrade::upgrade(&store, &id);
        h.update(move |s: &mut State, tx| {
            // Drop decoded copies of the old file so the new one shows.
            s.handles.borrow_mut().retain(|(p, _), _| !p.to_string_lossy().contains(&id));
            match r {
                Ok(crate::upgrade::Upgraded::Bigger(Some((w, h)))) => s.toast(format!("Got the full-size version · {w} × {h}"), tx),
                Ok(crate::upgrade::Upgraded::Bigger(None)) => s.toast("Got the full-size version", tx),
                Ok(crate::upgrade::Upgraded::AlreadyBest) => s.toast("This is already the largest version the site has", tx),
                Err(e) => s.toast(e, tx),
            }
        });
    });
}

pub fn item_menu(s: &mut State, p: PointerPress, tx: &mut Tx) {
    let Some(first) = s.first_selected_item() else { return };
    let n = s.selection.len();
    let trashed = first.deleted.is_some();
    let has_file = first.file.is_some();
    let mut rate = PopupMenu::new();
    for r in 0..=5u8 {
        let label = if r == 0 { "No rating".to_string() } else { "\u{2605}".repeat(r as usize) };
        rate = rate.item(PopupItem::new(format!("r:{r}"), label).checked(n == 1 && first.rating == r));
    }
    let mut menu = PopupMenu::new().item(PopupItem::new("quick", "Quick Look")).item(PopupItem::new("open", if has_file { "Open" } else { "Open link" }));
    if has_file {
        menu = menu.item(PopupItem::new("reveal", format!("Show in {}", crate::os::file_manager())));
    }
    menu = menu.separator().item(PopupItem::new("copy", if n > 1 { "Copy files" } else { "Copy" }));
    if has_file {
        menu = menu.item(PopupItem::new("copypath", "Copy file path"));
    }
    if !first.url.is_empty() {
        menu = menu.item(PopupItem::new("copyurl", "Copy URL"));
    }
    menu = menu
        .separator()
        .submenu("Rate", rate)
        .submenu("Add to collection", folders_menu(s))
        .item(PopupItem::new("tag", "Add tags…"))
        .item(PopupItem::new("ai", if n > 1 { format!("Describe and tag {n} items with AI") } else { "Describe and tag with AI".to_string() }));
    if n > 1 {
        menu = menu.item(PopupItem::new("rename", format!("Rename {n} items…")));
    }
    if n == 1 && crate::media::dhash_distance(&first.dhash, &first.dhash).is_some() {
        menu = menu.item(PopupItem::new("similar", "Find similar"));
    }
    // Saved small from a site whose CDN keeps the original (X, Pinterest, a hover loop…).
    let upgradable = match first.kind {
        Kind::Image => !crate::upgrade::better_image_urls(&first.source_url).is_empty(),
        Kind::Video => !crate::upgrade::better_video_urls(&first.source_url).is_empty(),
        _ => false,
    };
    if n == 1 && upgradable {
        menu = menu.item(PopupItem::new("fullsize", "Get full-size version"));
    }
    if n == 1 && first.thumb.is_some() && first.kind != Kind::Note {
        menu = menu.item(PopupItem::new("comment", if first.annotations.is_empty() { "Add a comment…".to_string() } else { format!("Comments ({})", first.annotations.len()) }));
    }
    let item_plugins: Vec<_> = s.plugins.iter().filter(|p| p.scope == crate::plugins::Scope::Items).cloned().collect();
    if !item_plugins.is_empty() {
        let mut pm = PopupMenu::new();
        for p in &item_plugins {
            pm = pm.item(PopupItem::new(format!("plugin:{}", p.id), p.name.clone()));
        }
        menu = menu.submenu("Plugins", pm);
    }
    if let View::Folder(f) = &s.view {
        let fname = s.store.lock().folder(f).map(|f| f.name.clone()).unwrap_or_default();
        menu = menu.item(PopupItem::new("unfile", format!("Remove from \u{201c}{fname}\u{201d}")));
    }
    menu = menu.separator();
    if trashed {
        menu = menu.item(PopupItem::new("restore", "Restore")).item(PopupItem::new("forever", "Delete forever…").destructive(true));
    } else {
        menu = menu.item(PopupItem::new("trash", "Move to trash").destructive(true));
    }
    tx.popup_menu(menu, PopupAnchor::from(p), |s: &mut State, pick, tx| {
        let Some(pick) = pick else { return };
        match pick {
            "quick" => {
                if let Some(id) = s.selection.first().cloned() {
                    open_quick(s, &id);
                }
            }
            "open" => open_selected(s, tx),
            "ai" => {
                let ids = s.selection.clone();
                ai_describe(s, ids, tx);
            }
            "reveal" => reveal_selected(s, tx),
            "copy" => copy_selected(s, tx),
            "copypath" => {
                let files = selected_files(s);
                tx.copy(files.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>().join("\n"));
            }
            "copyurl" => {
                if let Some(it) = s.first_selected_item() {
                    tx.copy(it.url);
                }
            }
            "tag" => {
                s.show_inspector = true;
                tx.focus("ins-tag", true);
            }
            "rename" => s.modal = Some(Modal::BatchRename { pattern: TextEdit::new("{name}") }),
            "similar" => {
                if let Some(id) = s.selection.first().cloned() {
                    find_similar(s, &id);
                }
            }
            "fullsize" => {
                if let Some(id) = s.selection.first().cloned() {
                    get_full_size(s, &id, tx);
                }
            }
            "comment" => {
                if let Some(id) = s.selection.first().cloned() {
                    open_quick(s, &id);
                    if let Some(q) = s.quick.as_mut() {
                        q.comments = true;
                    }
                }
            }
            p if p.starts_with("plugin:") => {
                let id = p["plugin:".len()..].to_string();
                run_plugin(s, &id, tx);
            }
            "unfile" => {
                if let View::Folder(f) = s.view.clone() {
                    let ids = s.selection.clone();
                    let p = Patch { remove_folders: s.store.lock().descendants(&f), ..Default::default() };
                    s.store.edit(|lib| ids.iter().for_each(|id| {
                        lib.update(id, &p);
                    }));
                }
            }
            "trash" => trash_selected(s, tx),
            "restore" => restore_selected(s, tx),
            "forever" => {
                s.modal = Some(Modal::Confirm {
                    title: "Delete forever?".into(),
                    body: "The files are removed from disk. This can't be undone.".into(),
                    action: ConfirmAction::DeleteForever(s.selection.clone()),
                })
            }
            "newfolder" => open_folder_editor(s, None, None),
            p if p.starts_with("r:") => {
                let v: u8 = p[2..].parse().unwrap_or(0);
                let ids = s.selection.clone();
                let patch = Patch { rating: Some(v), ..Default::default() };
                s.store.edit(|lib| ids.iter().for_each(|id| {
                    lib.update(id, &patch);
                }));
            }
            p if p.starts_with("f:") => add_selection_to_folder(s, &p[2..], tx),
            _ => {}
        }
    });
}

pub fn tag_menu(s: &mut State, tag: &str, p: PointerPress, tx: &mut Tx) {
    let _ = s;
    let menu = PopupMenu::new()
        .item(PopupItem::new("show", "Show items"))
        .item(PopupItem::new("rename", "Rename…"))
        .separator()
        .item(PopupItem::new("delete", "Delete tag…").destructive(true));
    let tag = tag.to_string();
    tx.popup_menu(menu, PopupAnchor::from(p), move |s: &mut State, pick, _| match pick {
        Some("show") => s.set_view(View::Tag(tag.clone())),
        Some("rename") => s.modal = Some(Modal::RenameTag { from: tag.clone(), to: TextEdit::new(tag.clone()) }),
        Some("delete") => {
            s.modal = Some(Modal::Confirm {
                title: format!("Delete the tag \u{201c}{tag}\u{201d}?"),
                body: "It's removed from every item. The items stay.".into(),
                action: ConfirmAction::DeleteTag(tag.clone()),
            })
        }
        _ => {}
    });
}

// Adding things --------------------------------------------------------------------------------

pub fn add_menu(s: &mut State, anchor: &str, tx: &mut Tx) {
    let _ = s;
    let menu = PopupMenu::new()
        .item(PopupItem::new("files", "Import files…"))
        .item(PopupItem::new("folder", "Import a folder…"))
        .item(PopupItem::new("tree", "Import a folder as collections…"))
        .item(PopupItem::new("eagle", "Import an Eagle library…"))
        .item(PopupItem::new("paste", "Paste from clipboard"))
        .separator()
        .item(keys(PopupItem::new("snip", "Capture an area"), SHORTCUT_AREA))
        .item(keys(PopupItem::new("screen", "Capture the screen"), SHORTCUT_SCREEN))
        .separator()
        .item(PopupItem::new("link", "Add a link…"))
        .item(PopupItem::new("note", "New note…"))
        .separator()
        .item(PopupItem::new("newfolder", "New collection…"))
        .item(PopupItem::new("smart", "New smart folder…"));
    tx.popup_menu(menu, anchor, |s: &mut State, pick, tx| match pick {
        Some("files") => import_dialog(s, tx),
        Some("folder") => import_folder_dialog(s, tx),
        Some("tree") => import_tree_dialog(s, tx),
        Some("eagle") => import_eagle_dialog(s, tx),
        Some("snip") => capture_area(s, tx),
        Some("screen") => capture_screen(s, tx),
        Some("paste") => tx.read_clipboard(|s: &mut State, c, tx| s.paste(c, tx)),
        Some("link") => open_add_link(s),
        Some("note") => open_note(s),
        Some("newfolder") => open_folder_editor(s, None, s.current_folder()),
        Some("smart") => open_smart_editor(s, None),
        _ => {}
    });
}

pub fn import_dialog(_s: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Import into Kept".into(),
        filters: vec![
            (
                "Images & videos".into(),
                ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "avif", "tif", "tiff", "mp4", "mov", "webm", "m4v"]
                    .iter()
                    .map(|e| e.to_string())
                    .collect(),
            ),
            ("All files".into(), vec!["*".into()]),
        ],
        ..Default::default()
    };
    tx.open_files(options, |s: &mut State, r, tx| {
        if let Ok(Some(files)) = r {
            let opts = s.add_opts("import");
            s.import(files, opts, tx);
        }
    });
}

pub fn import_folder_dialog(_s: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Import a folder".into(), allow_directories: true, ..Default::default() };
    tx.open_files(options, |s: &mut State, r, tx| {
        if let Ok(Some(files)) = r {
            let opts = s.add_opts("import");
            s.import(files, opts, tx);
        }
    });
}

pub fn open_add_link(s: &mut State) {
    s.modal = Some(Modal::AddLink { url: TextEdit::default(), name: TextEdit::default(), desc: TextEdit::default() });
}

pub fn open_note(s: &mut State) {
    s.modal = Some(Modal::NewNote { name: TextEdit::default(), body: TextEdit::default() });
}

pub fn open_folder_editor(s: &mut State, id: Option<String>, parent: Option<String>) {
    let (name, tags, desc) = id
        .as_deref()
        .and_then(|i| s.store.lock().folder(i).map(|f| (f.name.clone(), f.auto_tags.join(", "), f.description.clone())))
        .unwrap_or_default();
    s.modal = Some(Modal::Folder { id, parent, name: TextEdit::new(name), tags: TextEdit::new(tags), desc: TextEdit::new(desc) });
}

pub fn open_smart_editor(s: &mut State, id: Option<String>) {
    let existing = id.as_deref().and_then(|i| s.store.lock().data.smart_folders.iter().find(|f| f.id == i).cloned());
    let (name, match_all, rules) = match existing {
        Some(f) => (f.name, f.match_all, f.rules),
        None => (String::new(), true, vec![Rule { field: RuleField::Tags, op: RuleOp::Contains, value: String::new() }]),
    };
    s.modal = Some(Modal::Smart {
        id,
        name: TextEdit::new(name),
        match_all,
        rules: rules.into_iter().map(|r| RuleDraft { field: r.field, op: r.op, value: TextEdit::new(r.value) }).collect(),
    });
}

/// Run a confirmed destructive action.
pub fn confirm(s: &mut State, action: ConfirmAction, tx: &mut Tx) {
    match action {
        ConfirmAction::EmptyTrash => {
            let n = s.store.edit(|lib| lib.empty_trash());
            s.selection.clear();
            s.selection_changed();
            s.last_trashed.clear();
            s.load_inspector();
            s.toast(format!("Deleted {n} item{}", if n == 1 { "" } else { "s" }), tx);
        }
        ConfirmAction::DeleteForever(ids) => {
            close_quick(s);
            s.store.edit(|lib| lib.delete_forever(&ids));
            s.selection.clear();
            s.selection_changed();
            s.last_trashed.clear();
            s.load_inspector();
        }
        ConfirmAction::DeleteFolder(id) => {
            s.store.edit(|lib| lib.delete_folder(&id));
            if s.view == View::Folder(id) {
                s.set_view(View::All);
            }
        }
        ConfirmAction::DeleteSmart(id) => {
            s.store.edit(|lib| lib.data.smart_folders.retain(|f| f.id != id));
            if s.view == View::Smart(id) {
                s.set_view(View::All);
            }
        }
        ConfirmAction::DeleteTag(t) => {
            s.store.edit(|lib| lib.delete_tag(&t));
            if s.view == View::Tag(t) {
                s.set_view(View::AllTags);
            }
        }
    }
}

/// Save whatever dialog is open. Returns false to keep it open (missing input).
pub fn submit_modal(s: &mut State, tx: &mut Tx) {
    let Some(modal) = s.modal.take() else { return };
    match modal {
        Modal::BatchRename { pattern } => {
            let pat = pattern.text.trim().to_string();
            if pat.is_empty() {
                s.modal = Some(Modal::BatchRename { pattern });
                return;
            }
            let ids = s.selection.clone();
            let n = ids.len();
            s.store.edit(|lib| {
                for (i, id) in ids.iter().enumerate() {
                    let old = lib.get(id).map(|it| it.name.clone()).unwrap_or_default();
                    let name = rename_pattern(&pat, &old, i + 1, n);
                    lib.update(id, &Patch { name: Some(name), ..Default::default() });
                }
            });
            s.ins.id = Some(String::new());
            s.load_inspector();
            s.toast(if n == 1 { "Renamed 1 item".to_string() } else { format!("Renamed {n} items") }, tx);
        }
        Modal::AddLink { url, name, desc } => {
            let mut u = url.text.trim().to_string();
            if u.is_empty() {
                s.modal = Some(Modal::AddLink { url, name, desc });
                return;
            }
            if !u.starts_with("http://") && !u.starts_with("https://") {
                u = format!("https://{u}");
            }
            let mut opts = s.add_opts("manual");
            opts.name = Some(name.text.trim().to_string()).filter(|n| !n.is_empty());
            opts.description = desc.text.trim().to_string();
            let id = s.store.edit(|lib| lib.add_link(&u, &opts));
            ops::enrich_link(&s.store, &id, None);
            s.select_only(&id);
            s.toast("Saved link", tx);
        }
        Modal::NewNote { name, body } => {
            if body.text.trim().is_empty() && name.text.trim().is_empty() {
                return;
            }
            let mut opts = s.add_opts("manual");
            opts.name = Some(name.text.trim().to_string()).filter(|n| !n.is_empty());
            let id = s.store.edit(|lib| lib.add_note(&body.text, &opts));
            s.select_only(&id);
        }
        Modal::Folder { id, parent, name, tags, desc } => {
            let n = name.text.trim().to_string();
            if n.is_empty() {
                s.modal = Some(Modal::Folder { id, parent, name, tags, desc });
                return;
            }
            let auto = crate::library::clean_tags(tags.text.split(','));
            let d = desc.text.trim().to_string();
            let fid = s.store.edit(|lib| {
                let fid = match &id {
                    Some(i) => i.clone(),
                    None => lib.create_folder(&n, parent.as_deref()),
                };
                if let Some(f) = lib.folder_mut(&fid) {
                    f.name = n.clone();
                    f.auto_tags = auto.clone();
                    f.description = d.clone();
                }
                fid
            });
            if id.is_none() {
                s.set_view(View::Folder(fid));
            }
        }
        Modal::Smart { id, name, match_all, rules } => {
            let n = name.text.trim().to_string();
            let rules: Vec<Rule> = rules.iter().map(|r| Rule { field: r.field, op: r.op, value: r.value.text.trim().to_string() }).collect();
            let n = if n.is_empty() { "Smart folder".to_string() } else { n };
            let sid = s.store.edit(|lib| match &id {
                Some(i) => {
                    if let Some(f) = lib.data.smart_folders.iter_mut().find(|f| &f.id == i) {
                        f.name = n.clone();
                        f.match_all = match_all;
                        f.rules = rules.clone();
                    }
                    i.clone()
                }
                None => {
                    let i = crate::library::new_id();
                    lib.data.smart_folders.push(crate::model::SmartFolder { id: i.clone(), name: n.clone(), match_all, rules: rules.clone() });
                    i
                }
            });
            s.set_view(View::Smart(sid));
        }
        Modal::RenameTag { from, to } => {
            let t = to.text.trim().to_string();
            if !t.is_empty() {
                s.store.edit(|lib| lib.rename_tag(&from, &t));
                if s.view == View::Tag(from) {
                    s.set_view(View::Tag(crate::library::clean_tag(&t)));
                }
            }
        }
        Modal::Confirm { action, .. } => confirm(s, action, tx),
        Modal::Settings { .. } => {}
    }
}

/// Open another library folder (creating it if needed) without restarting.
pub fn switch_library(s: &mut State, path: PathBuf, tx: &mut Tx) {
    s.store.save_now();
    match crate::library::Library::open(&path) {
        Ok(lib) => {
            *s.store.lock() = lib;
            s.settings.library = Some(path.clone());
            if !s.settings.recent_libraries.contains(&path) {
                s.settings.recent_libraries.insert(0, path.clone());
                s.settings.recent_libraries.truncate(8);
            }
            s.settings.save();
            s.selection.clear();
            s.selection_changed();
            s.last_trashed.clear();
            s.ins.id = Some(String::new());
            s.load_inspector();
            s.set_view(View::All);
            s.clear_caches();
            s.store.changed();
            crate::media::start(&s.store);
            s.toast(format!("Opened {}", path.display()), tx);
        }
        Err(e) => s.toast(format!("Couldn't open that folder: {e}"), tx),
    }
}


/// Pick a folder to open as a library, or to create one in.
pub fn choose_library(_s: &mut State, tx: &mut Tx) {
    let o = rune::FileDialogOptions { title: "Choose a library folder".into(), allow_directories: true, ..Default::default() };
    tx.open_files(o, |s: &mut State, r, tx| {
        if let Ok(Some(mut f)) = r
            && let Some(p) = f.pop()
        {
            let dir = if p.is_dir() { p } else { p.parent().map(|d| d.to_path_buf()).unwrap_or(p) };
            switch_library(s, dir, tx);
        }
    });
}

// Eagle-style extras -----------------------------------------------------------------------------

pub const SHORTCUT_AREA: &str = "ctrl+alt+a";
pub const SHORTCUT_SCREEN: &str = "ctrl+alt+s";
pub const SHORTCUT_CLIPBOARD: &str = "ctrl+alt+v";
pub const SHORTCUT_SHOW: &str = "ctrl+alt+k";

fn keys(item: PopupItem, accel: &str) -> PopupItem {
    match accel.parse::<rune::Shortcut>() {
        Ok(k) => item.key_equivalent(k),
        Err(_) => item,
    }
}

/// `{name}` the old name, `{n}` the position (padded to the count's width), `{date}` today.
pub fn rename_pattern(pat: &str, old: &str, i: usize, n: usize) -> String {
    let width = n.to_string().len();
    let out = pat
        .replace("{name}", old)
        .replace("{n}", &format!("{i:0width$}"))
        .replace("{date}", &crate::library::short_date(crate::library::now_ms()));
    // A pattern without a number would give every item the same name.
    if n > 1 && !pat.contains("{n}") && !pat.contains("{name}") { format!("{out} {i:0width$}") } else { out }
}

pub fn find_similar(s: &mut State, id: &str) {
    s.set_view(View::Similar(id.to_string()));
    s.select_only(id);
}

pub fn run_plugin(s: &mut State, plugin_id: &str, tx: &mut Tx) {
    let Some(p) = s.plugins.iter().find(|p| p.id == plugin_id).cloned() else { return };
    let ids = if p.scope == crate::plugins::Scope::Items { s.selection.clone() } else { Vec::new() };
    let store = s.store.clone();
    let handle = s.handle.clone();
    s.toast(format!("Running \u{201c}{}\u{201d}…", p.name), tx);
    std::thread::spawn(move || {
        let r = crate::plugins::run(&p, &store, &ids);
        if let Some(h) = handle {
            h.update(move |s: &mut State, tx| match r {
                Ok(Some(msg)) => s.toast(msg, tx),
                Ok(None) => s.toast(format!("\u{201c}{}\u{201d} finished", p.name), tx),
                Err(e) => s.toast(e, tx),
            });
        }
    });
}

fn background_import(s: &mut State, label: &str, job: impl FnOnce(&crate::library::Store, &dyn Fn(String)) -> String + Send + 'static) {
    let store = s.store.clone();
    let Some(h) = s.handle.clone() else { return };
    let label = label.to_string();
    let h2 = h.clone();
    h.update(move |s: &mut State, tx| s.toast(label, tx));
    std::thread::spawn(move || {
        let h3 = h2.clone();
        let progress = move |msg: String| h3.update(move |s: &mut State, tx| s.toast(msg, tx));
        let done = job(&store, &progress);
        store.save_now();
        h2.update(move |s: &mut State, tx| s.toast(done, tx));
    });
}

pub fn import_tree_dialog(_s: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Import a folder as collections".into(), allow_directories: true, ..Default::default() };
    tx.open_files(options, |s: &mut State, r, _| {
        let Ok(Some(mut dirs)) = r else { return };
        let Some(dir) = dirs.pop().filter(|d| d.is_dir()) else { return };
        let base = s.add_opts("import");
        background_import(s, "Importing the folder and its subfolders…", move |store, progress| {
            let mut last = std::time::Instant::now();
            let r = crate::import::import_folder_tree(store, &dir, &base, |n, t| {
                if last.elapsed().as_secs() >= 3 && n < t {
                    last = std::time::Instant::now();
                    progress(format!("Importing… {n} of {t}"));
                }
            });
            r.summary()
        });
    });
}

pub fn import_eagle_dialog(_s: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Choose an Eagle library (the .library folder)".into(), allow_directories: true, ..Default::default() };
    tx.open_files(options, |s: &mut State, r, tx| {
        let Ok(Some(mut dirs)) = r else { return };
        let Some(dir) = dirs.pop() else { return };
        let dir = if dir.is_file() { dir.parent().map(|p| p.to_path_buf()).unwrap_or(dir) } else { dir };
        if !crate::import::is_eagle_library(&dir) {
            s.toast("That folder isn't an Eagle library. Pick the folder ending in .library.", tx);
            return;
        }
        background_import(s, "Importing your Eagle library…", move |store, progress| {
            let mut last = std::time::Instant::now();
            match crate::import::import_eagle(store, &dir, |n, t| {
                if last.elapsed().as_secs() >= 3 && n < t {
                    last = std::time::Instant::now();
                    progress(format!("Importing from Eagle… {n} of {t}"));
                }
            }) {
                Ok(r) => r.summary(),
                Err(e) => e,
            }
        });
    });
}

/// Encode and store a captured or pasted picture on a background thread so a 4K PNG encode
/// never stalls the UI thread.
fn save_png_bytes_bg(store: &crate::library::Store, png: Vec<u8>, name: &str, mut opts: crate::library::AddOpts) -> Option<String> {
    opts.allow_duplicate = true;
    let fname = format!("{name} {}.png", crate::library::short_date(crate::library::now_ms()));
    let id = store.add_bytes(&png, Some(&fname), Some("image/png"), &opts).ok()?;
    store.process(&id);
    Some(id)
}

fn encode_rgba_png(img: image::RgbaImage) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some(png)
}

pub fn capture_screen(s: &mut State, tx: &mut Tx) {
    if std::env::var_os("KEPT_DEBUG").is_some() {
        eprintln!("kept: capture the screen");
    }
    #[cfg(any(windows, target_os = "macos"))]
    {
        // Let a menu or the window get out of the way first; capture, encode PNG and store off
        // the UI thread.
        let Some(h) = s.handle.clone() else { return };
        let store = s.store.clone();
        let opts = s.add_opts("capture");
        let _ = tx;
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(350));
            let saved = crate::capture::capture_screen()
                .and_then(encode_rgba_png)
                .and_then(|png| save_png_bytes_bg(&store, png, "Screenshot", opts));
            h.update(move |s: &mut State, tx| match saved {
                Some(id) => {
                    s.select_only(&id);
                    s.toast("Saved screenshot", tx);
                }
                None => s.toast("Couldn't capture the screen", tx),
            });
        });
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    s.toast("Screen capture needs Windows or macOS", tx);
}

/// The system's own area capture (Windows' snipping overlay, macOS's selection); whatever is
/// captured in the next two minutes is saved.
pub fn capture_area(s: &mut State, tx: &mut Tx) {
    #[cfg(any(windows, target_os = "macos"))]
    {
        let Some(h) = s.handle.clone() else { return };
        let store = s.store.clone();
        let opts = s.add_opts("capture");
        let before = crate::capture::clipboard_sequence();
        if !crate::capture::start_area_snip() {
            s.toast("Couldn't open the snipping overlay", tx);
            return;
        }
        std::thread::spawn(move || {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(120);
            while std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(250));
                if crate::capture::clipboard_sequence() != before {
                    // Give the snipping tool a moment to finish writing every format.
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    let png = crate::capture::clipboard_pic().and_then(|pic| match pic {
                        crate::capture::ClipboardPic::Png(b) => Some(b),
                        crate::capture::ClipboardPic::Rgba(img) => encode_rgba_png(img),
                    });
                    if let Some(png) = png
                        && let Some(id) = save_png_bytes_bg(&store, png, "Capture", opts.clone())
                    {
                        h.update(move |s: &mut State, tx| {
                            s.select_only(&id);
                            s.toast("Saved capture", tx);
                        });
                        return;
                    }
                }
            }
        });
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    s.toast("Area capture needs Windows or macOS", tx);
}

pub fn save_clipboard(s: &mut State, tx: &mut Tx) {
    #[cfg(any(windows, target_os = "macos"))]
    if let Some(pic) = crate::capture::clipboard_pic() {
        let Some(h) = s.handle.clone() else { return };
        let store = s.store.clone();
        let opts = s.add_opts("paste");
        std::thread::spawn(move || {
            let png = match pic {
                crate::capture::ClipboardPic::Png(b) => Some(b),
                crate::capture::ClipboardPic::Rgba(img) => encode_rgba_png(img),
            };
            if let Some(png) = png
                && let Some(id) = save_png_bytes_bg(&store, png, "Clipboard image", opts)
            {
                h.update(move |s: &mut State, tx| {
                    s.select_only(&id);
                    s.toast("Saved clipboard image", tx);
                });
            }
        });
        return;
    }
    tx.read_clipboard(|s: &mut State, c, tx| s.paste(c, tx));
}

/// Register Kept's system-wide shortcuts. They work while the window is closed to the tray.
pub fn register_shortcuts(s: &mut State, h: &rune::AppHandle<State>) {
    unregister_shortcuts(s, h);
    let mut failed = Vec::new();
    let mut reg = |accel: &str, f: fn(&mut State, &mut Tx)| match accel.parse::<rune::Shortcut>() {
        Ok(k) => match h.register_shortcut(k, f) {
            Ok(id) => s.shortcut_ids.push(id),
            Err(_) => failed.push(accel.to_string()),
        },
        Err(_) => failed.push(accel.to_string()),
    };
    reg(SHORTCUT_AREA, capture_area);
    reg(SHORTCUT_SCREEN, capture_screen);
    reg(SHORTCUT_CLIPBOARD, save_clipboard);
    reg(SHORTCUT_SHOW, |s, tx| {
        if let Some(h) = s.handle.clone() {
            match tx.activation_token() {
                Some(t) => h.activate(t),
                None => h.open(),
            }
        }
    });
    if !failed.is_empty() {
        eprintln!("kept: shortcuts already taken by another app: {}", failed.join(", "));
    }
    if std::env::var_os("KEPT_DEBUG").is_some() {
        eprintln!("kept: {} global shortcuts registered", s.shortcut_ids.len());
    }
}

pub fn unregister_shortcuts(s: &mut State, h: &rune::AppHandle<State>) {
    for id in s.shortcut_ids.drain(..) {
        let _ = h.unregister_shortcut(id);
    }
}

/// Look for a new release at start and every few hours, at most once an hour, unless one has
/// already been found.
pub fn maybe_check_updates(s: &mut State) {
    let hour = 3600 * 1000;
    let busy = matches!(s.update, UpdateState::Checking | UpdateState::Available(_) | UpdateState::Installing | UpdateState::Ready(_));
    if !s.settings.check_updates || busy || crate::install::is_dev_build() || crate::library::now_ms() - s.settings.last_update_check < hour {
        return;
    }
    check_updates(s, false);
}

/// The update card's Later and ×: this release won't pop up again, but the dot on the
/// settings button stays until it's installed.
pub fn later_update(s: &mut State) {
    s.update_card = false;
    if let UpdateState::Available(rel) = &s.update {
        s.settings.skipped_update = rel.version.clone();
        s.save_settings();
    }
}

pub fn check_updates(s: &mut State, tell: bool) {
    let Some(h) = s.handle.clone() else { return };
    s.update = UpdateState::Checking;
    s.settings.last_update_check = crate::library::now_ms();
    s.save_settings();
    std::thread::spawn(move || {
        let r = crate::install::check();
        h.update(move |s: &mut State, tx| {
            s.update = match r {
                Ok(Some(rel)) => {
                    // A background check pops the card up, unless this release was put off. When
                    // the user asked, the About tab they're looking at shows it already.
                    if !tell && rel.version != s.settings.skipped_update {
                        s.update_card = true;
                    }
                    UpdateState::Available(rel)
                }
                Ok(None) => {
                    if tell {
                        s.toast("Kept is up to date", tx);
                    }
                    UpdateState::UpToDate
                }
                Err(e) => UpdateState::Failed(e),
            };
        });
    });
}

pub fn install_update(s: &mut State) {
    let UpdateState::Available(rel) = s.update.clone() else { return };
    let Some(h) = s.handle.clone() else { return };
    s.update = UpdateState::Installing;
    s.update_progress = 0.0;
    std::thread::spawn(move || {
        let hp = h.clone();
        let r = crate::install::apply_with_progress(&rel, move |p| {
            hp.update(move |s: &mut State, _| s.update_progress = p);
        });
        h.update(move |s: &mut State, tx| {
            match r {
                // Installed: restart into it straight away (the library is saved on the way out).
                Ok(()) => {
                    s.update = UpdateState::Ready(rel.version.clone());
                    s.store.save_now();
                    crate::install::relaunch();
                    tx.quit();
                }
                Err(e) => {
                    s.update = UpdateState::Failed(e);
                    s.update_card = true;
                }
            }
        });
    });
}

pub fn add_comment(s: &mut State, tx: &mut Tx) {
    let Some(id) = s.quick.as_ref().map(|q| q.id.clone()) else { return };
    // On a video, the comment is about the moment it's at.
    let is_video = s.store.lock().get(&id).is_some_and(|it| it.kind == crate::model::Kind::Video);
    let Some(q) = s.quick.as_mut() else { return };
    let body = q.note.text.trim().to_string();
    if body.is_empty() {
        return;
    }
    let area = q.draft.take().unwrap_or([0.0; 4]);
    let time = q.player.as_ref().filter(|_| is_video).map(|p| p.time());
    q.note.clear();
    let a = crate::model::Annotation {
        id: crate::library::new_id(),
        x: area[0],
        y: area[1],
        w: area[2],
        h: area[3],
        text: body,
        added: crate::library::now_ms(),
        time,
    };
    s.store.edit(|lib| {
        if let Some(it) = lib.get_mut(&id) {
            it.annotations.push(a);
            it.modified = crate::library::now_ms();
        }
    });
    let _ = tx;
}

pub fn delete_comment(s: &mut State, comment: &str) {
    let Some(id) = s.quick.as_ref().map(|q| q.id.clone()) else { return };
    s.store.edit(|lib| {
        if let Some(it) = lib.get_mut(&id) {
            it.annotations.retain(|a| a.id != comment);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::rename_pattern;

    #[test]
    fn rename_patterns() {
        // Numbers count from 1 and are padded to the widest.
        assert_eq!(rename_pattern("Moodboard {n}", "a", 1, 3), "Moodboard 1");
        assert_eq!(rename_pattern("{name} {n}", "shot", 9, 12), "shot 09");
        assert_eq!(rename_pattern("{name}-final", "logo", 1, 1), "logo-final");
        // A fixed name for many items still gets numbered.
        assert_eq!(rename_pattern("Ref", "x", 2, 5), "Ref 2");
    }
}

// AI: describing and tagging -----------------------------------------------------------------

use crate::ai::Provider;

/// The provider Settings › AI shows: the chosen one, else the first.
pub fn ai_shown(s: &State) -> Provider {
    Provider::from_id(&s.settings.ai.provider).unwrap_or(Provider::ClaudeCode)
}

/// Fill the server field from the settings.
pub fn ai_load_fields(s: &mut State) {
    s.ai.url = TextEdit::new(s.settings.ai.local_url.clone());
    s.ai.key = TextEdit::default();
}

/// Keep what's in the server field.
pub fn ai_commit(s: &mut State) {
    let url = s.ai.url.text.trim().to_string();
    if s.settings.ai.local_url != url {
        s.settings.ai.local_url = url;
        s.save_settings();
    }
}

pub fn ai_pick(s: &mut State, p: Provider) {
    ai_commit(s);
    if s.settings.ai.provider != p.id() {
        s.settings.ai.provider = p.id().to_string();
        s.save_settings();
        s.ai.trial = super::Trial::None;
        s.ai.all_models = false;
        ai_load_fields(s);
    }
    ai_load_models(s);
}

/// Ask the chosen provider for its models, off the UI thread; the list it had stays on show
/// until the new one arrives.
pub fn ai_load_models(s: &mut State) {
    let Some(p) = Provider::from_id(&s.settings.ai.provider) else { return };
    let Some(h) = s.handle.clone() else { return };
    if !s.ai.loading.insert(p.id().to_string()) {
        return;
    }
    let local = s.settings.ai.local_url.clone();
    std::thread::spawn(move || {
        let r = crate::ai::list_models(p, &local);
        h.update(move |s: &mut State, _| {
            s.ai.loading.remove(p.id());
            s.ai.models.insert(p.id().to_string(), r);
        });
    });
}

/// The models Settings lists for a provider, once it has answered.
pub fn ai_models(s: &State, p: Provider) -> Option<&Vec<crate::ai::ModelInfo>> {
    s.ai.models.get(p.id()).and_then(|r| r.as_ref().ok())
}

/// The model Settings shows as chosen: the saved one, else the one the provider uses by itself.
pub fn ai_current_model(s: &State, p: Provider) -> String {
    let m = s.settings.ai.model(p);
    if !m.is_empty() {
        return m;
    }
    match ai_models(s, p) {
        Some(list) => list.iter().find(|m| m.default).or(list.first()).map(|m| m.id.clone()).unwrap_or_default(),
        None => p.default_model().to_string(),
    }
}

/// The effort levels the chosen model takes.
pub fn ai_efforts(s: &State, p: Provider) -> Vec<String> {
    let id = ai_current_model(s, p);
    ai_models(s, p).and_then(|l| l.iter().find(|m| m.id == id)).map(|m| m.efforts.clone()).unwrap_or_default()
}

pub fn ai_set_model(s: &mut State, p: Provider, id: String) {
    let a = &mut s.settings.ai;
    if id.is_empty() {
        a.models.remove(p.id());
    } else {
        a.models.insert(p.id().to_string(), id);
    }
    // Keep the effort if the new model takes it; else low, else what it takes.
    let efforts = ai_efforts(s, p);
    let a = &mut s.settings.ai;
    if !efforts.contains(&a.effort(p)) {
        let e = if efforts.iter().any(|e| e == "low") { "low".to_string() } else { efforts.first().cloned().unwrap_or_default() };
        a.efforts.insert(p.id().to_string(), e);
    }
    s.ai.trial = super::Trial::None;
    s.save_settings();
}

pub fn ai_set_effort(s: &mut State, p: Provider, effort: String) {
    s.settings.ai.efforts.insert(p.id().to_string(), effort);
    s.ai.trial = super::Trial::None;
    s.save_settings();
}

/// Ask every provider whether it's ready, off the UI thread.
pub fn ai_check(s: &mut State) {
    ai_load_models(s);
    if s.ai.checking {
        return;
    }
    let Some(h) = s.handle.clone() else { return };
    s.ai.checking = true;
    let local = s.settings.ai.local_url.clone();
    // A saved key is a quick look in Credential Manager: show it at once, not "Checking…".
    for p in crate::ai::PROVIDERS.into_iter().filter(|p| p.uses_key()) {
        s.ai.status.insert(p.id().to_string(), crate::ai::status(p, &local));
    }
    std::thread::spawn(move || {
        // In parallel: the CLIs take a moment each to answer.
        let checks: Vec<_> = crate::ai::PROVIDERS
            .into_iter()
            .map(|p| {
                let local = local.clone();
                std::thread::spawn(move || (p.id().to_string(), crate::ai::status(p, &local)))
            })
            .collect();
        let results: Vec<_> = checks.into_iter().filter_map(|t| t.join().ok()).collect();
        h.update(move |s: &mut State, _| {
            s.ai.checking = false;
            s.ai.status = results.into_iter().collect();
        });
    });
}

pub fn ai_save_key(s: &mut State, tx: &mut Tx) {
    let p = ai_shown(s);
    let key = s.ai.key.text.trim().to_string();
    if key.is_empty() {
        return;
    }
    match crate::secret::set(&crate::ai::key_name(p), &key) {
        Ok(()) => {
            s.ai.key = TextEdit::default();
            s.toast(format!("Saved your {} key in {}", p.name(), crate::os::key_store()), tx);
            ai_check(s);
        }
        Err(e) => s.toast(format!("Couldn't save the key: {e}"), tx),
    }
}

pub fn ai_remove_key(s: &mut State, tx: &mut Tx) {
    let p = ai_shown(s);
    crate::secret::remove(&crate::ai::key_name(p));
    s.toast(format!("Removed your {} key", p.name()), tx);
    ai_check(s);
}

/// Sign in to Codex with ChatGPT: in the browser, or with a code typed on OpenAI's page.
pub fn ai_codex_login(s: &mut State, with_code: bool) {
    use super::Login;
    let Some(h) = s.handle.clone() else { return };
    let id = crate::ai::codex_login(with_code, move |id, step| {
        h.update(move |s: &mut State, tx: &mut Tx| {
            if s.ai.login.id() != Some(id) {
                return;
            }
            match step {
                crate::ai::LoginStep::Browser(url) => {
                    let _ = tx.open_url(&url);
                    s.ai.login = Login::Browser(id, url);
                }
                crate::ai::LoginStep::Code { url, code } => {
                    let _ = tx.open_url(&url);
                    s.ai.login = Login::Code { id, url, code };
                }
                crate::ai::LoginStep::Done(Ok(())) => {
                    s.ai.login = Login::None;
                    s.ai.trial = super::Trial::None;
                    s.toast("Signed in to Codex", tx);
                    crate::ai::resume();
                    ai_check(s);
                }
                crate::ai::LoginStep::Done(Err(e)) => {
                    s.ai.login = if e.is_empty() { Login::None } else { Login::Failed(e) };
                }
            }
        });
    });
    s.ai.login = Login::Starting(id);
}

pub fn ai_codex_login_cancel(s: &mut State) {
    crate::ai::codex_login_cancel();
    s.ai.login = super::Login::None;
}

/// Try the shown provider on the selected item (or the newest picture) without changing it.
pub fn ai_try(s: &mut State, tx: &mut Tx) {
    ai_commit(s);
    let Some(cfg) = crate::ai::Config::from_settings(&s.settings.ai) else { return };
    let id = s.selection.first().cloned().or_else(|| {
        let lib = s.store.lock();
        lib.data.items.iter().filter(|it| it.is_live() && it.thumb.is_some() && it.kind != Kind::Note).max_by_key(|it| it.added).map(|it| it.id.clone())
    });
    let Some(id) = id else { return s.toast("Save a picture first, then try again", tx) };
    let name = s.store.lock().get(&id).map(|it| it.name.clone()).unwrap_or_default();
    let Some(h) = s.handle.clone() else { return };
    let store = s.store.clone();
    s.ai.trial = super::Trial::Running(name.clone());
    std::thread::spawn(move || {
        let start = std::time::Instant::now();
        let r = crate::ai::input_for(&store, &id).ok_or_else(|| "That item has nothing to look at".to_string()).and_then(|input| crate::ai::suggest(&cfg, &input).map_err(|e| e.to_string()));
        let secs = start.elapsed().as_secs_f32();
        h.update(move |s: &mut State, _| {
            s.ai.trial = match r {
                Ok(sug) => super::Trial::Done { name, s: sug, secs },
                Err(e) => super::Trial::Failed(e),
            };
        });
    });
}

/// Describe and tag the selected items (from the item menu or the inspector).
pub fn ai_describe(s: &mut State, ids: Vec<String>, tx: &mut Tx) {
    ai_commit(s);
    if crate::ai::Config::from_settings(&s.settings.ai).is_none() {
        s.modal = Some(Modal::Settings { tab: super::tab::AI });
        ai_check(s);
        return s.toast("Choose who describes your items first", tx);
    }
    crate::ai::enqueue(&s.store, ids);
}

/// Live items with no tags yet, for the batch button.
pub fn ai_untagged(s: &State) -> Vec<String> {
    let lib = s.store.lock();
    lib.data.items.iter().filter(|it| it.is_live() && it.tags.is_empty() && it.ai_at == 0 && (it.thumb.is_some() || it.kind == Kind::Note)).map(|it| it.id.clone()).collect()
}
