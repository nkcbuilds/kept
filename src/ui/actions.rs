//! Commands: selection, keyboard shortcuts, context menus and the dialogs they open.

use std::path::PathBuf;

use rune::{
    ClipboardContent, ClipboardImage, FileDialogOptions, Key, KeyEvent, Mods, PointerPress, PopupAnchor, PopupItem, PopupMenu,
    TextEdit, Tx,
};

use super::{ConfirmAction, Modal, QuickLook, RuleDraft, State};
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
        lib.get(id).filter(|it| it.kind == Kind::Video).and_then(|it| lib.file_path(it)).map(|p| {
            let pl = rune::Player::new(rune::MediaSource::from(p));
            pl.set_looping(true);
            pl.play();
            if let Some(w) = s.waker.clone() {
                pl.set_waker(w);
            }
            pl
        })
    };
    s.quick = Some(QuickLook { id: id.to_string(), player });
    if !s.selection.iter().any(|x| x == id) {
        s.select_only(id);
    }
}

pub fn close_quick(s: &mut State) {
    if let Some(q) = s.quick.take()
        && let Some(p) = q.player
    {
        p.pause();
    }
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
                let (r, c) = *g.pos.get(&list[i])?;
                let nr = (r as isize + dy).clamp(0, g.rows.len() as isize - 1) as usize;
                let row = &g.rows[nr];
                // The cell in the next row nearest the same x.
                let x: f32 = g.rows[r].cells[..c].iter().map(|c| c.w + super::theme::GAP).sum::<f32>() + g.rows[r].cells[c].w / 2.0;
                let mut acc = 0.0;
                let mut best = row.cells.last()?.id.clone();
                for cell in &row.cells {
                    if x <= acc + cell.w + super::theme::GAP {
                        best = cell.id.clone();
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
            if s.quick.is_some() {
                close_quick(s);
            } else if s.modal.is_some() {
                s.modal = None;
            } else if s.popover.is_some() {
                s.popover = None;
            } else if !s.selection.is_empty() {
                s.selection.clear();
                s.load_inspector();
            } else {
                return false;
            }
            true
        }
        _ if s.modal.is_some() => false,
        Key::Left if s.quick.is_some() => {
            step_quick(s, -1);
            true
        }
        Key::Right if s.quick.is_some() => {
            step_quick(s, 1);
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
            '=' | '+' => {
                s.thumb = (s.thumb * 1.15).min(520.0);
                true
            }
            '-' => {
                s.thumb = (s.thumb / 1.15).max(90.0);
                true
            }
            ',' => {
                s.modal = Some(Modal::Settings { tab: 0 });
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
    let n = ids.len();
    s.store.edit(|lib| lib.trash(&ids));
    close_quick(s);
    s.load_inspector();
    s.toast(format!("Moved {n} item{} to the trash", if n == 1 { "" } else { "s" }), tx);
}

pub fn restore_selected(s: &mut State, tx: &mut Tx) {
    let ids = std::mem::take(&mut s.selection);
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
    let items = s.selected_items();
    for it in items.iter().take(8) {
        if let Some(p) = s.store.lock().file_path(it) {
            let _ = tx.open_path(p);
        } else if !it.url.is_empty() {
            let _ = tx.open_url(&it.url);
        }
    }
}

pub fn reveal_selected(s: &mut State, tx: &mut Tx) {
    if let Some(p) = selected_files(s).into_iter().next() {
        let _ = tx.reveal_path(p);
    }
}

pub fn copy_selected(s: &mut State, tx: &mut Tx) {
    let items = s.selected_items();
    let Some(first) = items.first() else { return };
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
    let mut c = ClipboardContent::new(files.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>().join("\n"))
        .with_files(files.clone());
    if first.kind == Kind::Image
        && let Some(png) = to_png(&files[0])
        && let Some(img) = ClipboardImage::from_png(png)
    {
        c = c.with_image(img);
    }
    tx.copy_rich(c);
    s.toast(if files.len() == 1 { "Copied".to_string() } else { format!("Copied {} files", files.len()) }, tx);
}

fn to_png(path: &std::path::Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    if crate::library::sniff_ext(&bytes) == "png" {
        return Some(bytes);
    }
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

pub fn item_menu(s: &mut State, p: PointerPress, tx: &mut Tx) {
    let items = s.selected_items();
    let Some(first) = items.first() else { return };
    let n = items.len();
    let trashed = first.deleted.is_some();
    let has_file = first.file.is_some();
    let mut rate = PopupMenu::new();
    for r in 0..=5u8 {
        let label = if r == 0 { "No rating".to_string() } else { "\u{2605}".repeat(r as usize) };
        rate = rate.item(PopupItem::new(format!("r:{r}"), label).checked(n == 1 && first.rating == r));
    }
    let mut menu = PopupMenu::new().item(PopupItem::new("quick", "Quick Look")).item(PopupItem::new("open", if has_file { "Open" } else { "Open link" }));
    if has_file {
        menu = menu.item(PopupItem::new("reveal", "Show in Explorer"));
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
        .item(PopupItem::new("tag", "Add tags…"));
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
            "reveal" => reveal_selected(s, tx),
            "copy" => copy_selected(s, tx),
            "copypath" => {
                let files = selected_files(s);
                tx.copy(files.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>().join("\n"));
            }
            "copyurl" => {
                if let Some(it) = s.selected_items().first() {
                    tx.copy(it.url.clone());
                }
            }
            "tag" => {
                s.show_inspector = true;
                tx.focus("ins-tag", true);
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
        .item(PopupItem::new("paste", "Paste from clipboard"))
        .separator()
        .item(PopupItem::new("link", "Add a link…"))
        .item(PopupItem::new("note", "New note…"))
        .separator()
        .item(PopupItem::new("newfolder", "New collection…"))
        .item(PopupItem::new("smart", "New smart folder…"));
    tx.popup_menu(menu, anchor, |s: &mut State, pick, tx| match pick {
        Some("files") => import_dialog(s, tx),
        Some("folder") => import_folder_dialog(s, tx),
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
            s.load_inspector();
            s.toast(format!("Deleted {n} item{}", if n == 1 { "" } else { "s" }), tx);
        }
        ConfirmAction::DeleteForever(ids) => {
            close_quick(s);
            s.store.edit(|lib| lib.delete_forever(&ids));
            s.selection.clear();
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
            s.ins.id = Some(String::new());
            s.load_inspector();
            s.set_view(View::All);
            s.handles.borrow_mut().clear();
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
