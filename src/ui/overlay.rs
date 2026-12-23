//! Layers over the window: the drop target, Quick Look, dialogs, popovers and toasts.

use rune::{Color, Cursor, Cx, El, PopupItem, PopupMenu, ScrollSpec, SurfaceFit, TextStyle, Tx, col, el, icon, row, text};

use super::icons as ic;
use super::theme as th;
use super::widgets::{area, button, danger_button, field, icon_btn, section_label};
use super::{Modal, Popover, State, actions, toolbar};
use crate::filter::{self, View};
use crate::model::{Kind, RuleField, RuleOp};

pub fn layers(s: &State, cx: &mut Cx<State>) -> Vec<El> {
    let mut out = Vec::new();
    if s.drop_hover && s.drop_folder.is_none() && s.modal.is_none() {
        out.push(drop_target(s));
    }
    if s.popover == Some(Popover::Color) && s.show_filter_bar {
        out.push(toolbar::color_popover(s));
    }
    if s.popover == Some(Popover::Zoom) {
        out.push(toolbar::zoom_popover(s));
    }
    if s.quick.is_some() {
        out.push(quick_look(s, cx));
    }
    if let Some(m) = &s.modal {
        out.push(modal(s, m));
    }
    if !s.toasts.is_empty() {
        out.push(toasts(s));
    }
    out
}

fn full() -> El {
    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}

fn drop_target(s: &State) -> El {
    let into = match &s.view {
        View::Folder(id) => s.store.lock().folder(id).map(|f| format!("Drop to add to \u{201c}{}\u{201d}", f.name)),
        _ => None,
    }
    .unwrap_or_else(|| "Drop to add to your library".into());
    full()
        .key("drop-target")
        .padding(12.0)
        .inert()
        .child(
            col()
                .w_full()
                .h_full()
                .radius(14.0)
                .center()
                .gap(10.0)
                .fill(th::accent().alpha(0.10))
                .border(2.0, th::accent())
                .border_dash(8.0, 6.0)
                .child(icon(&ic::UPLOAD, 34.0).color(th::white()))
                .child(text(into).font(th::TITLE).color(th::white())),
        )
}

// Quick Look -----------------------------------------------------------------------------------

fn quick_look(s: &State, cx: &mut Cx<State>) -> El {
    let Some(q) = &s.quick else { return el() };
    let lib = s.store.lock();
    let Some(it) = lib.get(&q.id).cloned() else { return el() };
    let file = lib.file_path(&it);
    let thumb = lib.thumb_path(&it).filter(|p| !p.to_string_lossy().contains(".src."));
    drop(lib);
    let (ww, wh) = cx.window_size();
    let max_pt = (ww.max(wh) * 2.0).min(4096.0) as u32;
    let stage = match it.kind {
        Kind::Image => {
            let path = if it.ext == "svg" { file.clone() } else { file.clone().or(thumb.clone()) };
            match path.and_then(|p| s.image(&p, if it.ext == "svg" || it.ext == "gif" { 0 } else { max_pt })) {
                Some(img) => {
                    // Fit to the stage, but never blow a small image past its own size.
                    let stage_w = (ww - 160.0).max(100.0);
                    let stage_h = (wh - th::TITLEBAR_H - 48.0).max(100.0);
                    let e = el().key(format!("ql-img-{}", it.id)).radius(4.0).clip_rounded(4.0);
                    if it.width > 0 && it.height > 0 && it.ext != "svg" {
                        let (iw, ih) = (it.width as f32, it.height as f32);
                        let k = (stage_w / iw).min(stage_h / ih).min(1.0);
                        e.size((iw * k).floor(), (ih * k).floor()).pixels_fit(img.pixels(), SurfaceFit::Stretch)
                    } else {
                        e.w_full().h_full().pixels_fit(img.pixels(), SurfaceFit::Fit)
                    }
                }
                None => el(),
            }
        }
        Kind::Video => match &q.player {
            Some(p) => {
                let playing = p.is_playing();
                let pl = p.clone();
                el().key(format!("ql-video-{}", it.id))
                    .w_full()
                    .h_full()
                    .video(p, SurfaceFit::Fit)
                    .cursor(Cursor::Pointer)
                    .on_press(move |_: &mut State| if pl.is_playing() { pl.pause() } else { pl.play() })
                    .children((!playing).then(|| {
                        el().absolute_frac(0.5, 0.5)
                            .size(64.0, 64.0)
                            .ml(-32.0)
                            .mt(-32.0)
                            .radius(32.0)
                            .center()
                            .fill(Color::srgba(0x000000a0))
                            .inert()
                            .child(icon(&ic::PLAY, 28.0).color(th::white()))
                    }))
            }
            None => el(),
        },
        Kind::Note => col()
            .key("ql-note")
            .w(720.0_f32.min(ww - 120.0))
            .max_h_full()
            .radius(12.0)
            .fill(th::card())
            .padding(36.0)
            .gap(14.0)
            .child(text(it.name.clone()).font(th::HEAD).color(Color::srgb(0x141414)))
            .child(text(it.content.clone()).font(th::BODY.lh(21.0)).color(Color::srgb(0x2b2b2b)).wrap().selectable(true))
            .scroll(ScrollSpec::default()),
        Kind::Link => {
            let url = it.url.clone();
            let img = thumb.and_then(|p| s.image(&p, 0));
            col()
                .key("ql-link")
                .max_w(980.0)
                .w_full()
                .gap(16.0)
                .items_center()
                .children(img.map(|img| {
                    el().w_full()
                        .h((wh - 260.0).max(200.0))
                        .radius(10.0)
                        .clip_rounded(10.0)
                        .pixels_fit(img.pixels(), SurfaceFit::Fit)
                }))
                .child(text(it.name.clone()).font(th::HEAD).color(th::white()))
                .child(text(it.url.clone()).font(th::SMALL).color(th::muted()))
                .child(button("ql-open-link", "Open in browser", true, move |_: &mut State, tx: &mut Tx| {
                    let _ = tx.open_url(&url);
                }))
        }
        Kind::File => col()
            .gap(14.0)
            .items_center()
            .child(icon(&ic::FILE, 56.0).color(th::muted()))
            .child(text(it.name.clone()).font(th::TITLE).color(th::white()))
            .child(button("ql-open-file", "Open with default app", true, |s: &mut State, tx: &mut Tx| actions::open_selected(s, tx))),
    };
    let meta = [
        (it.width > 0).then(|| format!("{} × {}", it.width, it.height)),
        (!it.ext.is_empty()).then(|| it.ext.to_uppercase()),
        (it.size > 0).then(|| crate::library::human_size(it.size)),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("  ·  ");
    let nav = |key: &str, ic: &'static rune::Icon, d: isize, x: Option<f32>| {
        let mut b = el().key(key.to_string())
            .size(44.0, 44.0)
            .radius(22.0)
            .center()
            .fill(Color::srgba(0x2a2a2ae6))
            .border(1.0, Color::srgba(0xffffff14))
            .hover_brightness(1.25)
            .press_scale(0.92)
            .cursor(Cursor::Pointer)
            .child(icon(ic, 18.0).color(th::white()))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                let k = if d < 0 { rune::Key::Left } else { rune::Key::Right };
                actions::on_key(s, &rune::KeyEvent { key: k, mods: rune::Mods::default() }, tx);
            });
        b = match x {
            Some(l) => b.pin(Some(l), Some(wh / 2.0 - 22.0), None, None),
            None => b.pin(None, Some(wh / 2.0 - 22.0), Some(18.0), None),
        };
        b
    };
    full()
        .key("quicklook")
        .fill(Color::srgb(0x141414))
        .modal(true, |s: &mut State| actions::close_quick(s))
        .child(
            col()
                .w_full()
                .h_full()
                .child(
                    row()
                        .key("ql-bar")
                        .w_full()
                        .h(th::TITLEBAR_H)
                        .pl(18.0)
                        .pr(18.0 + cx.chrome_insets().trailing)
                        .gap(10.0)
                        .items_center()
                        .window_drag()
                        .child(text(it.name.clone()).font(th::BODY_M).color(th::white()).truncate().shrink())
                        .child(text(meta).font(th::SMALL).color(th::muted()))
                        .child(el().grow(1.0))
                        .child(icon_btn("ql-close", &ic::CLOSE, "Close (Esc)", false, |s: &mut State, _| actions::close_quick(s))),
                )
                .child(col().key("ql-stage").w_full().grow(1.0).min_h(0.0).padding(24.0).px(80.0).center().child(stage)),
        )
        .child(nav("ql-prev", &ic::CHEVRON_LEFT, -1, Some(18.0)))
        .child(nav("ql-next", &ic::CHEVRON_RIGHT, 1, None))
}

// Dialogs --------------------------------------------------------------------------------------

fn dialog(key: &str, title: &str, width: f32, body: El, footer: El) -> El {
    full().key(format!("{key}-scrim")).fill(Color::srgba(0x000000e0)).center().child(
        col()
            .key(key.to_string())
            .w(width)
            .max_h_frac(0.9)
            .radius(16.0)
            .fill(Color::srgb(0x222222))
            .border(1.0, Color::srgba(0xffffff14))
            .shadow(24.0, 64.0, Color::srgba(0x000000b3))
            .modal(true, |s: &mut State| s.modal = None)
            .child(
                row()
                    .w_full()
                    .h(56.0)
                    .pl(22.0)
                    .pr(14.0)
                    .items_center()
                    .justify_between()
                    .child(text(title.to_string()).font(TextStyle::new(16.0, 650.0)).color(th::text()))
                    .child(icon_btn(&format!("{key}-x"), &ic::CLOSE, "Close", false, |s: &mut State, _| s.modal = None)),
            )
            .child(col().key(format!("{key}-body")).w_full().shrink().min_h(0.0).px(22.0).pb(8.0).gap(14.0).child(body).scroll(ScrollSpec::default()))
            .child(row().w_full().px(22.0).pt(14.0).pb(18.0).gap(8.0).justify_end().child(footer)),
    )
}

fn labeled(label: &str, e: El) -> El {
    col().w_full().gap(7.0).child(text(label.to_string()).font(th::SMALL_M).color(th::muted())).child(e)
}

fn ok_cancel(ok: &str) -> El {
    row()
        .gap(8.0)
        .child(button("dlg-cancel", "Cancel", false, |s: &mut State, _| s.modal = None))
        .child(button("dlg-ok", ok, true, |s: &mut State, tx: &mut Tx| actions::submit_modal(s, tx)))
}

macro_rules! lens {
    ($variant:ident, $f:ident) => {
        |s: &mut State| match &mut s.modal {
            Some(Modal::$variant { $f, .. }) => $f,
            _ => unreachable_edit(),
        }
    };
}

/// Fields are only drawn while their dialog is open; this satisfies the lens type otherwise.
fn unreachable_edit() -> &'static mut rune::TextEdit {
    Box::leak(Box::default())
}

fn modal(s: &State, m: &Modal) -> El {
    match m {
        Modal::AddLink { url, name, desc } => dialog(
            "dlg-link",
            "Add a link",
            480.0,
            col()
                .w_full()
                .gap(14.0)
                .child(labeled("URL", field("link-url", url, "https://…", lens!(AddLink, url)).on_submit(|s: &mut State, tx: &mut Tx| actions::submit_modal(s, tx))))
                .child(labeled("Name (optional; Kept reads the page title)", field("link-name", name, "", lens!(AddLink, name))))
                .child(labeled("Description for agents", area("link-desc", desc, "What it is and why it's worth keeping", 70.0, lens!(AddLink, desc)))),
            ok_cancel("Save link"),
        ),
        Modal::NewNote { name, body } => dialog(
            "dlg-note",
            "New note",
            560.0,
            col()
                .w_full()
                .gap(14.0)
                .child(labeled("Title", field("note-name", name, "Untitled", lens!(NewNote, name))))
                .child(labeled("Note (Markdown)", area("note-body", body, "Write something…", 220.0, lens!(NewNote, body)))),
            ok_cancel("Save note"),
        ),
        Modal::Folder { id, name, tags, desc, parent } => {
            let parent_name = parent.as_deref().map(|p| s.store.lock().folder_path_name(p));
            dialog(
                "dlg-folder",
                if id.is_some() { "Folder settings" } else { "New folder" },
                460.0,
                col()
                    .w_full()
                    .gap(14.0)
                    .children(parent_name.map(|p| text(format!("Inside {p}")).font(th::SMALL).color(th::muted())))
                    .child(labeled("Name", field("folder-name", name, "Folder name", lens!(Folder, name)).on_submit(|s: &mut State, tx: &mut Tx| actions::submit_modal(s, tx))))
                    .child(labeled("Auto-tags: added to everything put in this folder", field("folder-tags", tags, "e.g. landing, hero", lens!(Folder, tags))))
                    .child(labeled("Description (agents see it in list_folders)", area("folder-desc", desc, "What goes in here", 60.0, lens!(Folder, desc)))),
                ok_cancel(if id.is_some() { "Save" } else { "Create folder" }),
            )
        }
        Modal::Smart { name, match_all, rules, .. } => smart_dialog(s, name, *match_all, rules),
        Modal::RenameTag { from, to } => dialog(
            "dlg-tag",
            &format!("Rename \u{201c}{from}\u{201d}"),
            420.0,
            labeled("New name", field("tag-to", to, "", lens!(RenameTag, to)).on_submit(|s: &mut State, tx: &mut Tx| actions::submit_modal(s, tx))),
            ok_cancel("Rename"),
        ),
        Modal::Confirm { title, body, .. } => dialog(
            "dlg-confirm",
            title,
            420.0,
            text(body.clone()).font(th::BODY).color(th::muted()).wrap(),
            row()
                .gap(8.0)
                .child(button("dlg-cancel", "Cancel", false, |s: &mut State, _| s.modal = None))
                .child(danger_button("dlg-danger", "Delete", |s: &mut State, tx: &mut Tx| actions::submit_modal(s, tx))),
        ),
        Modal::Settings { tab } => settings_dialog(s, *tab),
    }
}

fn smart_dialog(s: &State, name: &rune::TextEdit, match_all: bool, rules: &[super::RuleDraft]) -> El {
    // Live count of what the rules match.
    let matched = {
        let lib = s.store.lock();
        let sf = crate::model::SmartFolder {
            id: String::new(),
            name: String::new(),
            match_all,
            rules: rules.iter().map(|r| crate::model::Rule { field: r.field, op: r.op, value: r.value.text.clone() }).collect(),
        };
        lib.data.items.iter().filter(|it| it.is_live() && filter::matches_smart(&lib, it, &sf)).count()
    };
    let seg = |label: &str, on: bool, v: bool| {
        el().key(format!("match-{label}"))
            .h(26.0)
            .px(12.0)
            .radius(6.0)
            .center()
            .cursor(Cursor::Pointer)
            .fill(if on { th::white() } else { Color::TRANSPARENT })
            .child(text(label.to_string()).font(th::SMALL_M).color(if on { th::black() } else { th::muted() }))
            .on_press(move |s: &mut State| {
                if let Some(Modal::Smart { match_all, .. }) = &mut s.modal {
                    *match_all = v;
                }
            })
    };
    let mut list = col().w_full().gap(8.0);
    for (i, r) in rules.iter().enumerate() {
        let picker = |key: String, label: &str| {
            row()
                .key(key)
                .h(30.0)
                .px(10.0)
                .gap(6.0)
                .radius(7.0)
                .items_center()
                .cursor(Cursor::Pointer)
                .fill(th::field())
                .border(1.0, th::line())
                .child(text(label.to_string()).font(th::SMALL).color(th::text()))
                .child(icon(&ic::CHEVRON_DOWN, 11.0).color(th::faint()))
        };
        let fkey = format!("rule-field-{i}");
        let okey = format!("rule-op-{i}");
        let (fk, ok) = (fkey.clone(), okey.clone());
        let field_el = picker(fkey, r.field.label()).on_press(move |_: &mut State, tx: &mut Tx| {
            let mut m = PopupMenu::new();
            for f in RuleField::ALL {
                m = m.item(PopupItem::new(f.key(), f.label()));
            }
            tx.popup_menu(m, fk.as_str(), move |s: &mut State, pick, _| {
                if let (Some(p), Some(Modal::Smart { rules, .. })) = (pick, &mut s.modal)
                    && let (Some(f), Some(r)) = (RuleField::from_key(p), rules.get_mut(i))
                {
                    r.field = f;
                    if !f.ops().contains(&r.op) {
                        r.op = f.ops()[0];
                    }
                }
            });
        });
        let field_kind = r.field;
        let op_el = picker(okey, r.op.label()).on_press(move |_: &mut State, tx: &mut Tx| {
            let mut m = PopupMenu::new();
            for o in field_kind.ops() {
                m = m.item(PopupItem::new(o.key(), o.label()));
            }
            tx.popup_menu(m, ok.as_str(), move |s: &mut State, pick, _| {
                if let (Some(p), Some(Modal::Smart { rules, .. })) = (pick, &mut s.modal)
                    && let (Some(o), Some(r)) = (RuleOp::from_key(p), rules.get_mut(i))
                {
                    r.op = o;
                }
            });
        });
        let hint = match r.field {
            RuleField::Color => "#hex",
            RuleField::Kind => "image, video, link, note, file",
            RuleField::Rating => "0–5",
            RuleField::AddedDays => "days",
            RuleField::Size => "KB",
            _ => "value",
        };
        let value = if r.op.takes_value() {
            field(&format!("rule-val-{i}"), &r.value, hint, move |s: &mut State| match &mut s.modal {
                Some(Modal::Smart { rules, .. }) if i < rules.len() => &mut rules[i].value,
                _ => unreachable_edit(),
            })
            .grow(1.0)
            .shrink()
            .w(0.0)
        } else {
            el().grow(1.0)
        };
        list = list.child(
            row()
                .key(format!("rule-{i}"))
                .w_full()
                .gap(6.0)
                .items_center()
                .child(field_el)
                .child(op_el)
                .child(value)
                .child(icon_btn(&format!("rule-rm-{i}"), &ic::CLOSE, "Remove rule", false, move |s: &mut State, _| {
                    if let Some(Modal::Smart { rules, .. }) = &mut s.modal
                        && i < rules.len()
                    {
                        rules.remove(i);
                    }
                })),
        );
    }
    let body = col()
        .w_full()
        .gap(14.0)
        .child(labeled("Name", field("smart-name", name, "Smart folder", |s: &mut State| match &mut s.modal {
            Some(Modal::Smart { name, .. }) => name,
            _ => unreachable_edit(),
        })))
        .child(
            row()
                .gap(10.0)
                .items_center()
                .child(text("Match").font(th::SMALL).color(th::muted()))
                .child(row().h(32.0).px(3.0).gap(2.0).radius(8.0).items_center().fill(th::field()).child(seg("all", match_all, true)).child(seg("any", !match_all, false)))
                .child(text("of these rules").font(th::SMALL).color(th::muted())),
        )
        .child(list)
        .child(
            row()
                .key("rule-add")
                .gap(6.0)
                .items_center()
                .cursor(Cursor::Pointer)
                .child(icon(&ic::PLUS, 13.0).color(th::accent()))
                .child(text("Add rule").font(th::SMALL_M).color(th::accent()))
                .on_press(|s: &mut State| {
                    if let Some(Modal::Smart { rules, .. }) = &mut s.modal {
                        rules.push(super::RuleDraft { field: RuleField::Name, op: RuleOp::Contains, value: rune::TextEdit::default() });
                    }
                }),
        )
        .child(text(if matched == 1 { "1 item matches".to_string() } else { format!("{matched} items match") }).font(th::SMALL).color(th::muted()));
    dialog("dlg-smart", "Smart folder", 620.0, body, ok_cancel("Save"))
}

fn exe_dir() -> std::path::PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default()
}

pub fn extension_dir() -> std::path::PathBuf {
    let packaged = exe_dir().join("extension");
    if packaged.join("manifest.json").exists() {
        return packaged;
    }
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("extension")
}

fn code_block(key: &str, code: String) -> El {
    let copy = code.clone();
    row()
        .key(key.to_string())
        .w_full()
        .padding(10.0)
        .gap(8.0)
        .radius(10.0)
        .fill(Color::srgb(0x1a1a1a))
        .border(1.0, Color::srgba(0xffffff0f))
        .child(text(code).font(th::SMALL.mono()).color(th::text()).wrap_anywhere().grow(1.0).shrink().w(0.0).selectable(true))
        .child(icon_btn(&format!("{key}-copy"), &ic::COPY, "Copy", false, move |s: &mut State, tx: &mut Tx| {
            tx.copy(copy.clone());
            s.toast("Copied", tx);
        }))
}

/// A setting that is on or off: a title, a line under it, and a switch.
fn switch_row(key: &str, title: &str, sub: &str, on: bool, enabled: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let knob = el().size(16.0, 16.0).radius(8.0).fill(th::white()).shadow(1.0, 3.0, Color::srgba(0x00000059));
    let gap = el().grow(1.0);
    let track = row()
        .w(34.0)
        .h(20.0)
        .padding(2.0)
        .radius(10.0)
        .items_center()
        .fill(if on { th::accent() } else { th::line_strong() });
    let track = if on { track.child(gap).child(knob) } else { track.child(knob).child(gap) };
    let mut r = row()
        .key(key.to_string())
        .w_full()
        .gap(16.0)
        .px(14.0)
        .py(12.0)
        .radius(10.0)
        .items_center()
        .fill(th::field())
        .role("switch")
        .label(title.to_string())
        .checked(on)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(3.0)
                .child(text(title.to_string()).font(th::BODY_M).color(th::text()))
                .child(text(sub.to_string()).font(th::SMALL.lh(17.0)).color(th::muted()).wrap()),
        )
        .child(track);
    if enabled {
        r = r.cursor(Cursor::Pointer).hover_fill(th::hover()).on_press(f);
    } else {
        r = r.opacity(0.55);
    }
    r
}

fn settings_dialog(s: &State, tab: u8) -> El {
    let tabs = ["General", "Browser extension", "Agents & API"];
    let mut tabbar = row().key("set-tabs").gap(2.0).px(3.0).h(36.0).radius(10.0).items_center().fill(th::field());
    for (i, t) in tabs.iter().enumerate() {
        let on = tab as usize == i;
        tabbar = tabbar.child(
            el().key(format!("set-tab-{i}"))
                .h(30.0)
                .px(14.0)
                .radius(8.0)
                .center()
                .cursor(Cursor::Pointer)
                .fill(if on { th::white() } else { Color::TRANSPARENT })
                .hover_fill(if on { th::white() } else { th::hover() })
                .child(text(t.to_string()).font(th::SMALL_M).color(if on { th::black() } else { th::text() }))
                .on_press(move |s: &mut State| s.modal = Some(Modal::Settings { tab: i as u8 })),
        );
    }
    let port = crate::server::port();
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| "kept.exe".into());
    let body = match tab {
        0 => {
            let lib = s.store.lock();
            let path = lib.root.to_string_lossy().to_string();
            let name = lib.data.name.clone();
            drop(lib);
            let mut c = col()
                .w_full()
                .gap(14.0)
                .child(labeled("Current library", code_block("lib-path", path.clone())))
                .child(text(format!("\u{201c}{name}\u{201d} keeps originals in files\\, previews in thumbs\\ and everything else in library.json, which agents can read directly.")).font(th::SMALL).color(th::muted()).wrap())
                .child(
                    row()
                        .gap(8.0)
                        .child(button("lib-reveal", "Open library folder", false, move |s: &mut State, tx: &mut Tx| {
                            let _ = tx.open_path(s.store.root());
                        }))
                        .child(button("lib-switch", "Open or create another library…", false, |_: &mut State, tx: &mut Tx| {
                            let o = rune::FileDialogOptions { title: "Choose a library folder".into(), allow_directories: true, ..Default::default() };
                            tx.open_files(o, |s: &mut State, r, tx| {
                                if let Ok(Some(mut f)) = r
                                    && let Some(p) = f.pop()
                                {
                                    let dir = if p.is_dir() { p } else { p.parent().map(|d| d.to_path_buf()).unwrap_or(p) };
                                    actions::switch_library(s, dir, tx);
                                }
                            });
                        })),
                );
            let recent: Vec<_> = s.settings.recent_libraries.iter().filter(|p| p.to_string_lossy() != path).cloned().collect();
            if !recent.is_empty() {
                let mut r = col().w_full().gap(4.0).child(section_label("Recent libraries"));
                for p in recent {
                    let p2 = p.clone();
                    r = r.child(
                        text(p.to_string_lossy().to_string())
                            .font(th::SMALL)
                            .color(th::accent())
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut State, tx: &mut Tx| actions::switch_library(s, p2.clone(), tx)),
                    );
                }
                c = c.child(r);
            }
            let login = s.login.unwrap_or(false);
            c = c
                .child(section_label("Background"))
                .child(switch_row(
                    "set-tray",
                    "Keep Kept in the tray when closed",
                    "Closing the window leaves Kept in the notification area, so the browser extension and agents can still save. It uses no CPU while it waits.",
                    s.settings.close_to_tray,
                    true,
                    |s: &mut State, _| {
                        s.settings.close_to_tray = !s.settings.close_to_tray;
                        s.save_settings();
                    },
                ))
                .child(switch_row(
                    "set-login",
                    "Start with Windows",
                    "Kept starts in the tray when you sign in, without opening a window.",
                    login,
                    s.login.is_some(),
                    move |s: &mut State, _| {
                        let Some(h) = s.handle.clone() else { return };
                        s.login = None; // until the registry answers
                        std::thread::spawn(move || {
                            let result = crate::tray::set_starts_with_windows(!login);
                            let on = result.as_ref().copied().unwrap_or_else(|_| crate::tray::starts_with_windows());
                            crate::tray::refresh(on);
                            h.update(move |s: &mut State, tx| {
                                s.login = Some(on);
                                if let Err(e) = result {
                                    s.toast(e, tx);
                                }
                            });
                        });
                    },
                ));
            c.child(section_label("Shortcuts")).child(
                text("Space  Quick Look  ·  Ctrl+F  Search  ·  F  Filters  ·  I  Inspector  ·  0–5  Rate  ·  T  Tag  ·  Delete  Trash  ·  Ctrl+V  Paste  ·  Ctrl+L  Add link  ·  Ctrl+N  New note  ·  Ctrl+Shift+N  New collection  ·  L  Like  ·  Ctrl+\\  Sidebar  ·  Ctrl+wheel  Thumbnail size")
                    .font(th::SMALL.lh(19.0))
                    .color(th::muted())
                    .wrap(),
            )
        }
        1 => {
            let dir = extension_dir();
            let d2 = dir.clone();
            col()
                .w_full()
                .gap(14.0)
                .child(text("The Kept extension saves from Chrome, Edge, Brave and Arc straight into this library: hover an image and press Save, drag images onto a folder, Alt+right-click, pick images on a page to save in one go, or capture an area, the visible page or the full page.").font(th::BODY.lh(20.0)).color(th::text()).wrap())
                .child(section_label("Install"))
                .child(text("1. Open chrome://extensions (or edge://extensions).\n2. Turn on Developer mode.\n3. Choose \u{201c}Load unpacked\u{201d} and pick this folder:").font(th::BODY.lh(21.0)).color(th::muted()).wrap())
                .child(code_block("ext-path", dir.to_string_lossy().to_string()))
                .child(button("ext-open", "Open extension folder", true, move |_: &mut State, tx: &mut Tx| {
                    let _ = tx.open_path(&d2);
                }))
                .child(section_label("In the browser"))
                .child(text("Alt+Shift+K  Popup  ·  Alt+Shift+S  Save page  ·  Alt+Shift+A  Capture area  ·  Alt+Shift+F  Full page\nAlt+right-click an image  Save it at once  ·  Drag an image  Drop it on a folder\nChange shortcuts at chrome://extensions/shortcuts")
                    .font(th::SMALL.lh(19.0))
                    .color(th::muted())
                    .wrap())
                .child(
                    row()
                        .gap(8.0)
                        .items_center()
                        .child(el().size(8.0, 8.0).radius(4.0).fill(if port > 0 { th::ok() } else { th::danger() }))
                        .child(text(if port > 0 { format!("Listening on 127.0.0.1:{port}") } else { "The local API isn't running".into() }).font(th::SMALL).color(th::muted())),
                )
        }
        _ => {
            let mcp_json = format!(
                "{{\n  \"mcpServers\": {{\n    \"kept\": {{\n      \"command\": \"{}\",\n      \"args\": [\"mcp\"]\n    }}\n  }}\n}}",
                exe.replace('\\', "\\\\")
            );
            col()
                .w_full()
                .gap(14.0)
                .child(text("Agents can search your library, read the descriptions you write for them, look at previews and save new finds.").font(th::BODY.lh(20.0)).color(th::text()).wrap())
                .child(section_label("Claude Code"))
                .child(code_block("mcp-cc", format!("claude mcp add kept -- \"{exe}\" mcp")))
                .child(section_label("Claude Desktop, Cursor and other MCP clients"))
                .child(code_block("mcp-json", mcp_json))
                .child(text("Tools: search_library, get_item (with image), list_folders, list_tags, list_smart_folders, save_link, save_image, save_note, update_item, create_folder, trash_item.").font(th::SMALL.lh(18.0)).color(th::muted()).wrap())
                .child(section_label("Local HTTP API"))
                .child(code_block("api-url", format!("http://127.0.0.1:{}/api", if port > 0 { port } else { crate::server::DEFAULT_PORT })))
                .child(text("GET /items?q=&type=&tag=&folder=&rating=&color=  ·  GET /items/:id  ·  GET /items/:id/thumbnail  ·  PATCH /items/:id  ·  POST /save  ·  POST /import  ·  GET /folders, /tags, /smart-folders. Only local tools and browser extensions are allowed; web pages are refused.").font(th::SMALL.lh(18.0)).color(th::muted()).wrap())
        }
    };
    dialog(
        "dlg-settings",
        "Settings",
        620.0,
        col().w_full().gap(16.0).child(tabbar).child(body),
        button("dlg-done", "Done", true, |s: &mut State, _| s.modal = None),
    )
}

fn toasts(s: &State) -> El {
    let mut c = col().key("toasts").gap(8.0).items_center();
    for t in &s.toasts {
        c = c.child(
            row()
                .key(format!("toast-{}", t.seq))
                .h(38.0)
                .px(18.0)
                .radius(19.0)
                .items_center()
                .fill(th::white())
                .shadow(8.0, 28.0, Color::srgba(0x00000099))
                .child(text(t.text.clone()).font(th::SMALL_M).color(th::black())),
        );
    }
    el().pin(Some(0.0), None, Some(0.0), Some(26.0)).center().inert().child(c)
}

#[allow(dead_code)]
fn _kind_icon(k: Kind) -> &'static rune::Icon {
    match k {
        Kind::Image => &ic::IMAGE,
        Kind::Video => &ic::FILM,
        Kind::Link => &ic::LINK,
        Kind::Note => &ic::NOTE,
        Kind::File => &ic::FILE,
    }
}
