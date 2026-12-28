//! The left pane: library views, collections, smart folders and the library switcher.

use rune::{Color, Cursor, Cx, El, Icon, PointerPress, PopupItem, PopupMenu, ScrollSpec, Tx, col, el, icon, row, text};

use super::icons as ic;
use super::theme as th;
use super::widgets::{collection_icon, collection_look, count, icon_btn, mini_btn};
use super::{ConfirmAction, Modal, State, actions};
use crate::filter::{Counts, View};
use crate::model::Folder;

/// A sidebar row: glyph, name, count, the way every row in the reference is built.
fn nav_row(s: &State, key: &str, lead: El, label: &str, n: Option<usize>, v: View) -> El {
    let active = s.view == v;
    let target = v.clone();
    row()
        .key(key.to_string())
        .w_full()
        .h(32.0)
        .pl(9.0)
        .pr(9.0)
        .gap(10.0)
        .radius(8.0)
        .items_center()
        .role("button")
        .label(label.to_string())
        .cursor(Cursor::Pointer)
        .fill(if active { th::active() } else { Color::TRANSPARENT })
        .hover_fill(if active { th::active() } else { th::hover() })
        .child(el().size(20.0, 20.0).center().child(lead))
        .child(text(label.to_string()).font(if active { th::NAV_M } else { th::NAV }).color(th::text()).grow(1.0).shrink().truncate())
        .children(n.map(|n| count(n, active)))
        .on_press(move |s: &mut State| s.set_view(target.clone()))
}

fn glyph(g: &'static Icon, c: Color) -> El {
    icon(g, 17.0).color(c)
}

fn header(key: &str, label: &str, add: El) -> El {
    row()
        .key(key.to_string())
        .w_full()
        .h(30.0)
        .pl(10.0)
        .pr(5.0)
        .mt(14.0)
        .mb(2.0)
        .items_center()
        .justify_between()
        .child(text(label.to_string()).font(th::BODY_M).color(th::label()))
        .child(add)
}

pub fn sidebar(s: &State, cx: &mut Cx<State>, counts: &Counts) -> El {
    let lib = s.store.lock();
    let lead = cx.chrome_insets().leading;
    let top = row()
        .key("side-top")
        .w_full()
        .h(th::TITLEBAR_H)
        .pl(10.0 + lead)
        .pr(10.0)
        .items_center()
        .justify_between()
        .window_drag()
        .child(icon_btn("collapse-sidebar", &ic::SIDEBAR, &crate::os::keys("Hide sidebar (Ctrl+\\)"), false, |s: &mut State, _| s.show_sidebar = false))
        .child(icon_btn("side-add", &ic::PLUS, "Add", false, |s: &mut State, tx: &mut Tx| actions::add_menu(s, "side-add", tx)));

    let tags_active = matches!(s.view, View::AllTags | View::Tag(_));
    let mut list = col().key("side-list").w_full().px(10.0).pb(16.0).gap(0.0);
    list = list
        .child(nav_row(s, "nav-all", glyph(&ic::ALL, th::text()), "All", Some(counts.all), View::All))
        .child(nav_row(s, "nav-inbox", glyph(&ic::INBOX, th::muted()), "Inbox", Some(counts.uncategorized), View::Uncategorized))
        .child(nav_row(s, "nav-likes", glyph(&ic::HEART_FILLED, th::like()), "Likes", Some(counts.liked), View::Likes))
        .child(nav_row(s, "nav-trash", glyph(&ic::TRASH, th::muted()), "Trash", Some(counts.trash), View::Trash))
        .child(
            row()
                .key("nav-tags")
                .w_full()
                .h(32.0)
                .pl(9.0)
                .pr(6.0)
                .gap(10.0)
                .radius(8.0)
                .items_center()
                .role("button")
                .label("Tags")
                .cursor(Cursor::Pointer)
                .fill(if tags_active { th::active() } else { Color::TRANSPARENT })
                .hover_fill(if tags_active { th::active() } else { th::hover() })
                .child(el().size(20.0, 20.0).center().child(glyph(&ic::TAG, th::muted())))
                .child(text("Tags").font(if tags_active { th::NAV_M } else { th::NAV }).color(th::text()).grow(1.0))
                .child(count(counts.tags, false))
                .child(icon(&ic::CHEVRON_RIGHT, 11.0).color(th::faint()))
                .on_press(|s: &mut State| s.set_view(View::AllTags)),
        );

    list = list.child(header(
        "folder-head",
        "Collections",
        mini_btn("add-folder", &ic::PLUS, &crate::os::keys("New collection (Ctrl+Shift+N)"), |s: &mut State, _| actions::open_folder_editor(s, None, None)),
    ));
    // Depth-first, hiding what sits under a collapsed collection.
    let tree = lib.folder_tree();
    let mut hidden_below: Option<usize> = None;
    for (i, (f, depth)) in tree.iter().enumerate() {
        if let Some(d) = hidden_below {
            if *depth > d {
                continue;
            }
            hidden_below = None;
        }
        let has_kids = tree.get(i + 1).is_some_and(|(_, d)| *d > *depth);
        list = list.child(folder_row(s, f, *depth, i, has_kids, counts));
        if has_kids && !f.expanded {
            hidden_below = Some(*depth);
        }
    }
    if lib.data.folders.is_empty() {
        list = list.child(
            text("Collections group what you keep. Drop files on one to add them.").font(th::SMALL.lh(17.0)).color(th::faint()).wrap().px(10.0).py(4.0),
        );
    }

    list = list.child(header(
        "smart-head",
        "Smart Folders",
        mini_btn("add-smart", &ic::PLUS, "New smart folder", |s: &mut State, _| actions::open_smart_editor(s, None)),
    ));
    let lens = || glyph(&ic::SEARCH_SMART, th::muted());
    list = list
        .child(nav_row(s, "smart-untagged", lens(), "Untagged", Some(counts.untagged), View::Untagged))
        .child(nav_row(s, "smart-recent", lens(), "Added This Week", Some(counts.recent), View::Recent));
    if counts.duplicates > 0 || s.view == View::Duplicates {
        list = list.child(nav_row(s, "smart-dupes", glyph(&ic::DUPLICATE, th::muted()), "Duplicates", Some(counts.duplicates), View::Duplicates));
    }
    if let View::Similar(id) = &s.view {
        let name = lib.get(id).map(|it| it.name.clone()).unwrap_or_default();
        list = list.child(nav_row(s, "smart-similar", glyph(&ic::SIMILAR, th::muted()), &format!("Like \u{201c}{name}\u{201d}"), None, s.view.clone()));
    }
    for sf in &lib.data.smart_folders {
        let id = sf.id.clone();
        let menu_id = sf.id.clone();
        list = list.child(
            nav_row(s, &format!("smart-{}", sf.id), lens(), &sf.name, counts.smart.get(&sf.id).copied(), View::Smart(id))
                .on_secondary_press(move |s: &mut State, p: PointerPress, tx: &mut Tx| smart_menu(s, &menu_id, p, tx)),
        );
    }
    let lib_name = lib.data.name.clone();
    drop(lib);

    let port = crate::server::port();
    let footer = row()
        .key("side-foot")
        .w_full()
        .h(48.0)
        .px(10.0)
        .gap(4.0)
        .items_center()
        .child(
            row()
                .key("lib-switch")
                .h(32.0)
                .pl(10.0)
                .pr(8.0)
                .gap(6.0)
                .radius(8.0)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .items_center()
                .role("button")
                .label("Libraries")
                .cursor(Cursor::Pointer)
                .hover_fill(th::hover())
                .child(text(lib_name).font(th::BODY_M).color(th::text()).shrink().truncate())
                .child(icon(&ic::CHEVRON_UPDOWN, 11.0).color(th::muted()))
                .on_press(|s: &mut State, tx: &mut Tx| library_menu(s, tx)),
        )
        .child(
            el().key("api-status")
                .size(28.0, 28.0)
                .radius(7.0)
                .center()
                .cursor(Cursor::Pointer)
                .hover_fill(th::field())
                .help(if port > 0 { format!("Extension and agents connect on port {port}") } else { "The local API is off".into() })
                .child(el().size(7.0, 7.0).radius(4.0).fill(if port > 0 { th::ok() } else { th::faint() }))
                .on_press(|s: &mut State| s.modal = Some(Modal::Settings { tab: super::tab::EXTENSION })),
        )
        .child({
            // A dot on the gear while an update waits; it opens straight to About then.
            let pending = s.update_pending();
            let b = icon_btn("open-settings", &ic::SETTINGS, if pending { "Settings · an update is ready" } else { "Settings, extension & agents" }, false, move |s: &mut State, _| {
                s.modal = Some(Modal::Settings { tab: if s.update_pending() { super::tab::ABOUT } else { super::tab::GENERAL } })
            });
            if pending {
                b.child(el().absolute(18.0, 4.0).size(8.0, 8.0).radius(4.0).fill(th::accent()).border(1.5, th::bg()).inert())
            } else {
                b
            }
        });

    col()
        .key("sidebar")
        .w(th::SIDEBAR_W)
        .h_full()
        .fill(th::bg())
        .border_sides([0.0, 1.0, 0.0, 0.0], th::line())
        .child(top)
        .child(col().key("side-scroll").w_full().grow(1.0).min_h(0.0).child(list).scroll(ScrollSpec::default()))
        .child(footer)
}

fn library_menu(s: &mut State, tx: &mut Tx) {
    let current = s.store.root().to_path_buf();
    let recent: Vec<_> = s.settings.recent_libraries.iter().filter(|p| **p != current).take(6).cloned().collect();
    let mut menu = PopupMenu::new().item(PopupItem::new("current", s.store.lock().data.name.clone()).checked(true));
    for (i, p) in recent.iter().enumerate() {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string_lossy().to_string());
        menu = menu.item(PopupItem::new(format!("lib-{i}"), name));
    }
    menu = menu
        .separator()
        .item(PopupItem::new("open", "Open or create library…"))
        .item(PopupItem::new("reveal", "Show library folder"))
        .separator()
        .item(PopupItem::new("settings", "Settings…"))
        .item(PopupItem::new("ext", "Browser extension…"))
        .item(PopupItem::new("agents", "Agents…"));
    tx.popup_menu(menu, "lib-switch", move |s: &mut State, pick, tx| match pick {
        Some("open") => actions::choose_library(s, tx),
        Some("reveal") => {
            let _ = tx.open_path(s.store.root());
        }
        Some("settings") => s.modal = Some(Modal::Settings { tab: super::tab::GENERAL }),
        Some("ext") => s.modal = Some(Modal::Settings { tab: super::tab::EXTENSION }),
        Some("agents") => s.modal = Some(Modal::Settings { tab: super::tab::AGENTS }),
        Some(p) if p.starts_with("lib-") => {
            if let Some(path) = p[4..].parse::<usize>().ok().and_then(|i| recent.get(i)) {
                actions::switch_library(s, path.clone(), tx);
            }
        }
        _ => {}
    });
}

fn folder_row(s: &State, f: &Folder, depth: usize, order: usize, has_kids: bool, counts: &Counts) -> El {
    let active = s.view == View::Folder(f.id.clone());
    let dropping = s.drop_folder.as_deref() == Some(f.id.as_str());
    let id = f.id.clone();
    let (id_a, id_b, id_c, id_d, id_e) = (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
    let (rgb, g) = collection_look(f, order);
    let n = counts.folders.get(&f.id).copied().unwrap_or(0);
    let disclosure = has_kids.then(|| {
        el().key("chev")
            .size(18.0, 18.0)
            .center()
            .radius(5.0)
            .cursor(Cursor::Pointer)
            .hover_fill(th::field())
            .child(icon(if f.expanded { &ic::CHEVRON_DOWN } else { &ic::CHEVRON_RIGHT }, 10.0).color(th::muted()))
            .on_press(move |s: &mut State| {
                s.store.edit(|lib| {
                    if let Some(f) = lib.folder_mut(&id_a) {
                        f.expanded = !f.expanded;
                    }
                });
            })
    });
    row()
            .key(format!("folder-{}", f.id))
            .w_full()
            .h(32.0)
            .pl(9.0 + depth as f32 * 16.0)
            .pr(9.0)
            .gap(10.0)
            .radius(8.0)
            .items_center()
            .role("button")
            .label(f.name.clone())
            .cursor(Cursor::Pointer)
            .fill(if dropping {
                th::accent().alpha(0.22)
            } else if active {
                th::active()
            } else {
                Color::TRANSPARENT
            })
            .border(if dropping { 1.0 } else { 0.0 }, th::accent())
            .hover_fill(if active { th::active() } else { th::hover() })
            .child(collection_icon(rgb, g, 20.0))
            .child(text(f.name.clone()).font(if active { th::NAV_M } else { th::NAV }).color(th::text()).grow(1.0).shrink().truncate())
            .children(disclosure)
            .child(count(n, active))
            .on_press(move |s: &mut State| s.set_view(View::Folder(id_b.clone())))
            .on_secondary_press(move |s: &mut State, p: PointerPress, tx: &mut Tx| folder_menu(s, &id_c, p, tx))
            .on_drop_hover(move |s: &mut State, over, _| {
                if over {
                    s.drop_folder = Some(id_d.clone());
                } else if s.drop_folder.as_deref() == Some(id_d.as_str()) {
                    s.drop_folder = None;
                }
            })
            .on_drop_files(move |s: &mut State, files, tx| {
                s.drop_folder = None;
                s.drop_hover = false;
                let mut opts = s.add_opts("drop");
                opts.folders = vec![id_e.clone()];
                s.import(files.to_vec(), opts, tx);
            })
}

const COLOR_NAMES: [&str; 9] = ["Yellow", "Blue", "Purple", "Orange", "Cyan", "Indigo", "Red", "Green", "Pink"];

fn folder_menu(s: &mut State, id: &str, p: PointerPress, tx: &mut Tx) {
    let (name, color, glyph) = s.store.lock().folder(id).map(|f| (f.name.clone(), f.color.clone(), f.icon.clone())).unwrap_or_default();
    let mut colors = PopupMenu::new();
    for (i, c) in th::COLLECTION_COLORS.iter().enumerate() {
        let hex = format!("#{c:06x}");
        colors = colors.item(PopupItem::new(format!("color:{hex}"), COLOR_NAMES[i]).checked(color.eq_ignore_ascii_case(&hex)));
    }
    colors = colors.separator().item(PopupItem::new("color:", "Automatic").checked(color.is_empty()));
    let mut glyphs = PopupMenu::new();
    for (k, _) in super::icons::COLLECTION_GLYPHS.iter() {
        let mut label = k.to_string();
        label[..1].make_ascii_uppercase();
        glyphs = glyphs.item(PopupItem::new(format!("icon:{k}"), label).checked(glyph == *k));
    }
    glyphs = glyphs.separator().item(PopupItem::new("icon:", "Automatic").checked(glyph.is_empty()));
    let menu = PopupMenu::new()
        .item(PopupItem::new("open", "Open"))
        .item(PopupItem::new("edit", "Rename & auto-tags…"))
        .item(PopupItem::new("sub", "New collection inside…"))
        .submenu("Colour", colors)
        .submenu("Icon", glyphs)
        .separator()
        .item(PopupItem::new("top", "Move to top level"))
        .separator()
        .item(PopupItem::new("delete", "Delete collection").destructive(true));
    let id = id.to_string();
    tx.popup_menu(menu, p, move |s: &mut State, pick, _| match pick {
        Some("open") => s.set_view(View::Folder(id.clone())),
        Some("sub") => actions::open_folder_editor(s, None, Some(id.clone())),
        Some("edit") => actions::open_folder_editor(s, Some(id.clone()), None),
        Some("top") => s.store.edit(|lib| lib.move_folder(&id, None)),
        Some(p) if p.starts_with("color:") || p.starts_with("icon:") => {
            let (field, value) = p.split_once(':').unwrap_or_default();
            let (field, value) = (field.to_string(), value.to_string());
            s.store.edit(|lib| {
                if let Some(f) = lib.folder_mut(&id) {
                    if field == "color" {
                        f.color = value;
                    } else {
                        f.icon = value;
                    }
                }
            });
        }
        Some("delete") => {
            s.modal = Some(Modal::Confirm {
                title: format!("Delete \u{201c}{name}\u{201d}?"),
                body: "The collection and the collections inside it go away. Their items stay in your library.".into(),
                action: ConfirmAction::DeleteFolder(id.clone()),
            })
        }
        _ => {}
    });
}

fn smart_menu(s: &mut State, id: &str, p: PointerPress, tx: &mut Tx) {
    let _ = s;
    let menu = PopupMenu::new()
        .item(PopupItem::new("edit", "Edit rules…"))
        .separator()
        .item(PopupItem::new("delete", "Delete smart folder").destructive(true));
    let id = id.to_string();
    tx.popup_menu(menu, p, move |s: &mut State, pick, _| match pick {
        Some("edit") => actions::open_smart_editor(s, Some(id.clone())),
        Some("delete") => {
            s.modal = Some(Modal::Confirm {
                title: "Delete this smart folder?".into(),
                body: "Only the rules are removed; no items are deleted.".into(),
                action: ConfirmAction::DeleteSmart(id.clone()),
            })
        }
        _ => {}
    });
}
