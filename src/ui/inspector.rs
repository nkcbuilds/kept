//! The right pane: the selected item's preview, palette, name, notes, the description agents
//! read, URL, tags, folders, rating and file properties.

use rune::{Color, Cursor, Cx, El, ScrollSpec, SurfaceFit, Tx, col, el, icon, row, text, text_input};

use super::icons as ic;
use super::theme as th;
use super::widgets::{area, button, chip, divider, field, icon_btn, prop, section_label, stars};
use super::{Field, State, actions};
use crate::library::{Patch, human_size, long_date};
use crate::model::{Item, Kind};

fn focus_track(e: El, f: Field) -> El {
    e.on_focus_change(move |s: &mut State, on, _| {
        if on {
            s.focused = Some(f);
        } else if s.focused == Some(f) {
            s.focused = None;
        }
    })
}

fn save_field(s: &mut State, f: Field) {
    let Some(id) = s.ins.id.clone() else { return };
    let mut p = Patch::default();
    match f {
        Field::Name => p.name = Some(s.ins.name.text.clone()),
        Field::Note => p.note = Some(s.ins.note.text.clone()),
        Field::Desc => p.description = Some(s.ins.desc.text.clone()),
        Field::Url => p.url = Some(s.ins.url.text.trim().to_string()),
        Field::Content => p.content = Some(s.ins.content.text.clone()),
        _ => return,
    }
    s.store.edit(|lib| lib.update(&id, &p));
}

fn block(label: &str, body: El) -> El {
    col().w_full().gap(8.0).child(section_label(label)).child(body)
}

pub fn inspector(s: &State, cx: &mut Cx<State>) -> El {
    let _ = cx;
    let is_empty = s.selection.is_empty();
    let body = match s.selection.len() {
        0 => empty(s),
        1 => match s.first_selected_item() {
            Some(it) => single(s, &it),
            None => empty(s),
        },
        _ => {
            let summary = s.multi_summary();
            if summary.count == 0 {
                empty(s)
            } else {
                multi(s, &summary)
            }
        }
    };
    col()
        .key("inspector")
        .w(th::INSPECTOR_W)
        .h_full()
        .fill(th::bg())
        .border_sides([0.0, 0.0, 0.0, 1.0], th::line())
        .child(row().key("ins-top").w_full().h(if is_empty { th::TITLEBAR_H - 18.0 } else { th::TITLEBAR_H }).window_drag())
        .child(col().key("ins-scroll").w_full().grow(1.0).min_h(0.0).child(body).scroll(ScrollSpec::default()))
}

/// A label over a value, as the library stats in the reference.
fn stat(label: &str, value: String) -> El {
    col().grow(1.0).gap(3.0).child(section_label(label)).child(text(value).font(th::STAT.features("'tnum' 1")).color(th::text()))
}

/// A label with its value at the far end.
fn line_stat(label: &str, value: String) -> El {
    row()
        .w_full()
        .h(21.0)
        .items_center()
        .justify_between()
        .child(section_label(label))
        .child(text(value).font(th::SMALL_M.features("'tnum' 1")).color(th::text()))
}

fn date_only(ms: i64) -> String {
    let d = long_date(ms);
    d.split(' ').take(3).collect::<Vec<_>>().join(" ")
}

fn empty(s: &State) -> El {
    let (_, counts) = s.list();
    let lib = s.store.lock();
    let name = lib.data.name.clone();
    let created = if lib.data.created > 0 { lib.data.created } else { lib.data.items.iter().map(|i| i.added).min().unwrap_or(0) };
    let collections = lib.data.folders.len();
    drop(lib);
    let mut kinds = col().w_full().gap(2.0);
    for (i, k) in Kind::ALL.iter().enumerate() {
        let n = counts.kinds[i];
        if n > 0 || matches!(k, Kind::Image | Kind::Video) {
            let label = match k {
                Kind::Image => "Images",
                Kind::Video => "Videos",
                Kind::Link => "Links",
                Kind::Note => "Notes",
                Kind::File => "Files",
                Kind::Audio => "Audio",
            };
            kinds = kinds.child(line_stat(label, n.to_string()));
        }
    }
    col()
        .key("ins-empty")
        .w_full()
        .px(18.0)
        .pb(24.0)
        .gap(18.0)
        .child(col().gap(4.0).child(section_label("Library")).child(text(name).font(th::HEAD).color(th::text()).wrap()))
        .child(divider())
        .child(
            col()
                .w_full()
                .gap(16.0)
                .child(row().w_full().child(stat("Items", counts.all.to_string())).child(stat("Size", human_size(counts.size))))
                .child(row().w_full().child(stat("Collections", collections.to_string())).child(stat("Tags", counts.tags.to_string()))),
        )
        .child(divider())
        .child(kinds)
        .child(divider())
        .children((created > 0).then(|| {
            col().gap(4.0).child(section_label("Created")).child(text(date_only(created).to_uppercase()).font(th::SMALL_M.tracking(0.3)).color(th::muted()))
        }))
}

fn kind_glyph(k: Kind) -> &'static rune::Icon {
    match k {
        Kind::Link => &ic::LINK,
        Kind::Video => &ic::FILM,
        Kind::Image => &ic::IMAGE,
        Kind::Note => &ic::NOTE,
        Kind::File => &ic::FILE,
        Kind::Audio => &ic::AUDIO,
    }
}

fn preview(s: &State, it: &Item) -> El {
    let lib = s.store.lock();
    let path = lib
        .thumb_path(it)
        .filter(|p| !p.to_string_lossy().contains(".src."))
        .or_else(|| if it.kind == Kind::Image && it.ext == "svg" { lib.file_path(it) } else { None });
    drop(lib);
    let a = it.aspect();
    let w = th::INSPECTOR_W - 36.0;
    let h = (w / a).clamp(110.0, 320.0);
    let mut p = el()
        .key("ins-preview")
        .w(w)
        .h(h)
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(Color::srgb(0x232323))
        .center()
        .cursor(Cursor::Pointer)
        .hover_group()
        .help("Quick Look (Space)");
    match path.and_then(|p| s.image(&p, 400)) {
        Some(img) => p = p.child(el().w_full().h_full().pixels_fit(img.pixels(), SurfaceFit::Fit)),
        None if it.kind == Kind::Note => {
            let lines = ((h - 28.0) / 17.0).floor().max(1.0) as usize;
            p = p.fill(th::card()).items_start().justify_start().child(
                col().w(w).h(h).padding(14.0).child(
                    text(it.content.chars().take(600).collect::<String>())
                        .font(th::SMALL.lh(17.0))
                        .color(Color::srgb(0x2a2a2a))
                        .w(w - 28.0)
                        .max_lines(lines),
                ),
            )
        }
        None => p = p.fill(if it.kind == Kind::Link { th::card() } else { th::tile_bg() }).child(icon(kind_glyph(it.kind), 28.0).color(if it.kind == Kind::Link { Color::srgb(0x8a8a8a) } else { th::faint() })),
    }
    p = p.child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(10.0).border(1.0, th::tile_line()).inert());
    p = p.child(
        row()
            .absolute(w - 34.0, h - 34.0)
            .size(26.0, 26.0)
            .radius(7.0)
            .center()
            .fill(Color::srgba(0x161616c7))
            .group_opacity(0.0, 1.0)
            .inert()
            .child(icon(&ic::EYE, 13.0).color(th::white())),
    );
    let id = it.id.clone();
    p.on_press(move |s: &mut State| actions::open_quick(s, &id))
}

fn palette(it: &Item) -> El {
    let mut r = row().key("palette").w_full().gap(6.0).items_center();
    for sw in it.palette.iter().take(8) {
        let hex = sw.hex.clone();
        r = r.child(
            el().key(format!("pal-{}", sw.hex))
                .size(22.0, 22.0)
                .radius(11.0)
                .fill(th::hex_color(&sw.hex))
                .border(1.0, Color::srgba(0xffffff1a))
                .cursor(Cursor::Pointer)
                .hover_scale(1.15)
                .press_scale(0.92)
                .help(format!("{}: find similar colours", sw.hex.to_uppercase()))
                .on_press(move |s: &mut State| {
                    s.filters.color = Some(hex.clone());
                    s.show_filter_bar = true;
                }),
        );
    }
    r
}

fn summary(it: &Item) -> String {
    [
        Some(if it.ext.is_empty() { it.kind.label().to_string() } else { it.ext.to_uppercase() }),
        (it.width > 0).then(|| format!("{} \u{d7} {}", it.width, it.height)),
        (it.size > 0).then(|| human_size(it.size)),
        // Rounded, as the tile's badge and Quick Look's timeline show it.
        (it.duration > 0.0).then(|| super::clock(it.duration.round())),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("  \u{b7}  ")
}

fn single(s: &State, it: &Item) -> El {
    let id = it.id.clone();
    let mut c = col().key(format!("ins-{}", it.id)).w_full().px(18.0).pb(28.0).gap(18.0);
    c = c.child(preview(s, it));
    if !it.palette.is_empty() {
        c = c.child(palette(it));
    }
    let (rid, lid, liked) = (id.clone(), id.clone(), it.liked);
    c = c.child(
        col()
            .w_full()
            .gap(6.0)
            .child(focus_track(
                text_input(&s.ins.name, th::TITLE.lh(20.0))
                    .key("ins-name")
                    .label("Name")
                    .w_full()
                    .mx(-8.0)
                    .px(8.0)
                    .py(5.0)
                    .radius(7.0)
                    .border(1.0, Color::TRANSPARENT)
                    .hover_fill(th::field())
                    .focus_border(th::accent())
                    .color(th::text())
                    .placeholder("Untitled", th::faint())
                    .on_edit(|s: &mut State| &mut s.ins.name)
                    .on_input_change(|s: &mut State, _| save_field(s, Field::Name)),
                Field::Name,
            ))
            .child(text(summary(it)).font(th::SMALL).color(th::muted()))
            .child(
                row()
                    .w_full()
                    .mt(4.0)
                    .justify_between()
                    .items_center()
                    .child(stars("ins-rating", it.rating, 14.0, move |s: &mut State, v, _| {
                        let p = Patch { rating: Some(v), ..Default::default() };
                        s.store.edit(|lib| lib.update(&rid, &p));
                    }))
                    .child(
                        el().key("ins-like")
                            .size(30.0, 30.0)
                            .radius(8.0)
                            .center()
                            .role("button")
                            .label(if liked { "Unlike (L)" } else { "Like (L)" })
                            .help(if liked { "Unlike (L)" } else { "Like (L)" })
                            .cursor(Cursor::Pointer)
                            .fill(th::field())
                            .hover_brightness(1.2)
                            .press_scale(0.9)
                            .child(icon(if liked { &ic::HEART_FILLED } else { &ic::HEART }, 15.0).color(if liked { th::like() } else { th::muted() }))
                            .on_press(move |s: &mut State| actions::set_liked(s, std::slice::from_ref(&lid), !liked)),
                    ),
            ),
    );
    c = c.child(divider());
    if it.kind == Kind::Note {
        c = c.child(block(
            "Note",
            focus_track(
                area("ins-content", &s.ins.content, "Write in Markdown…", 140.0, |s: &mut State| &mut s.ins.content)
                    .on_input_change(|s: &mut State, _| save_field(s, Field::Content)),
                Field::Content,
            ),
        ));
    }
    c = c.child(
        col()
            .w_full()
            .gap(8.0)
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_center()
                    .child(icon(&ic::BOT, 12.0).color(th::label()))
                    .child(section_label("Description for agents"))
                    .child(el().grow(1.0))
                    .child(icon_btn("ins-ai", &ic::SPARKLE, "Describe and tag with AI", false, move |s: &mut State, tx: &mut Tx| {
                        let ids = s.selection.clone();
                        actions::ai_describe(s, ids, tx)
                    })),
            )
            .child(focus_track(
                area("ins-desc", &s.ins.desc, "What this is and why you kept it. Agents read this.", 60.0, |s: &mut State| &mut s.ins.desc)
                    .on_input_change(|s: &mut State, _| save_field(s, Field::Desc)),
                Field::Desc,
            ))
            .children((!it.ai_by.is_empty()).then(|| text(format!("Tagged by {}", it.ai_by)).font(th::TINY).color(th::faint()))),
    );
    c = c.child(block(
        "Notes",
        focus_track(
            area("ins-note", &s.ins.note, "Add notes…", 44.0, |s: &mut State| &mut s.ins.note).on_input_change(|s: &mut State, _| save_field(s, Field::Note)),
            Field::Note,
        ),
    ));
    // The text Windows read in the picture: searchable, and here to read and copy.
    if let Some(text_) = it.ocr.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        let copy = text_.to_string();
        c = c.child(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .child(section_label("Text in picture"))
                        .child(el().grow(1.0))
                        .child(icon_btn("ocr-copy", &ic::COPY, "Copy the text", false, move |s: &mut State, tx: &mut Tx| {
                            tx.copy(copy.clone());
                            s.toast("Copied the text", tx);
                        })),
                )
                .child(
                    col()
                        .key("ocr-text")
                        .w_full()
                        .max_h(150.0)
                        .padding(10.0)
                        .radius(8.0)
                        .fill(th::field())
                        .child(text(text_.to_string()).font(th::SMALL.lh(18.0)).color(th::text()).wrap().selectable(true))
                        .scroll(rune::ScrollSpec::default()),
                ),
        );
    }
    let has_url = !it.url.is_empty();
    let open_url = it.url.clone();
    c = c.child(block(
        "URL",
        row()
            .w_full()
            .gap(6.0)
            .items_center()
            .child(focus_track(
                field("ins-url", &s.ins.url, "https://…", |s: &mut State| &mut s.ins.url)
                    .grow(1.0)
                    .shrink()
                    .on_input_change(|s: &mut State, _| save_field(s, Field::Url)),
                Field::Url,
            ))
            .children(has_url.then(|| {
                icon_btn("open-url", &ic::EXTERNAL, "Open in browser", false, move |_: &mut State, tx: &mut Tx| {
                    let _ = tx.open_url(&open_url);
                })
            })),
    ));
    c = c.child(block("Tags", tags_editor(s, it)));
    c = c.child(block("Collections", folders_editor(s, it)));
    c = c.child(divider());
    let mut props = col().w_full().gap(2.0);
    if it.width > 0 {
        props = props.child(line_stat("Dimensions", format!("{} \u{d7} {}", it.width, it.height)));
    }
    if it.size > 0 {
        props = props.child(line_stat("Size", human_size(it.size)));
    }
    if !it.ext.is_empty() {
        props = props.child(line_stat("Format", it.ext.to_uppercase()));
    }
    props = props
        .child(line_stat("Added", date_only(it.added)))
        .child(line_stat("Modified", date_only(it.modified)))
        .child(line_stat("Saved from", if it.origin.is_empty() { "—".into() } else { it.origin.clone() }));
    c = c.child(props);
    if !it.source_url.is_empty() && it.source_url != it.url {
        c = c.child(prop("Source", it.source_url.clone()));
    }
    let trashed = it.deleted.is_some();
    let mut actions_row = row().w_full().gap(6.0).flex_wrap();
    if it.file.is_some() {
        actions_row = actions_row
            .child(button("ins-open", "Open", false, |s: &mut State, tx: &mut Tx| actions::open_selected(s, tx)))
            .child(button("ins-reveal", "Show in folder", false, |s: &mut State, tx: &mut Tx| actions::reveal_selected(s, tx)));
    }
    actions_row = actions_row.child(if trashed {
        button("ins-restore", "Restore", false, |s: &mut State, tx: &mut Tx| actions::restore_selected(s, tx))
    } else {
        icon_btn("ins-trash", &ic::TRASH, "Move to trash (Delete)", false, |s: &mut State, tx: &mut Tx| actions::trash_selected(s, tx))
    });
    c.child(actions_row)
}

fn tags_editor(s: &State, it: &Item) -> El {
    let mut wrap = row().key("ins-tags").w_full().flex_wrap().gap(6.0);
    for t in &it.tags {
        let (id, tag) = (it.id.clone(), t.clone());
        wrap = wrap.child(chip(
            &format!("tag-{t}"),
            t,
            Some(Box::new(move |s: &mut State, _: &mut Tx| {
                let p = Patch { remove_tags: vec![tag.clone()], ..Default::default() };
                s.store.edit(|lib| lib.update(&id, &p));
            })),
        ));
    }
    col()
        .w_full()
        .gap(8.0)
        .children((!it.tags.is_empty()).then_some(wrap))
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(focus_track(
                    field("ins-tag", &s.ins.tag, "Add tags, comma-separated…", |s: &mut State| &mut s.ins.tag)
                        .grow(1.0)
                        .shrink()
                        .on_submit(|s: &mut State, _| add_tags_from_field(s)),
                    Field::Tag,
                ))
                .child(icon_btn("tag-pick", &ic::HASH, "Pick an existing tag", false, |s: &mut State, tx: &mut Tx| {
                    actions::pick_tag_menu(s, "tag-pick", tx)
                })),
        )
}

pub fn add_tags_from_field(s: &mut State) {
    let raw = s.ins.tag.text.clone();
    let tags: Vec<String> = raw.split([',', ';']).map(str::to_string).collect();
    s.ins.tag.clear();
    let ids = s.selection.clone();
    let p = Patch { add_tags: tags, ..Default::default() };
    s.store.edit(|lib| {
        for id in &ids {
            lib.update(id, &p);
        }
    });
}

fn folders_editor(s: &State, it: &Item) -> El {
    let lib = s.store.lock();
    let mut wrap = row().key("ins-folders").w_full().flex_wrap().gap(6.0);
    for f in &it.folders {
        let name = lib.folder_path_name(f);
        if name.is_empty() {
            continue;
        }
        let (id, fid) = (it.id.clone(), f.clone());
        wrap = wrap.child(chip(
            &format!("fold-{f}"),
            &name,
            Some(Box::new(move |s: &mut State, _: &mut Tx| {
                let p = Patch { remove_folders: vec![fid.clone()], ..Default::default() };
                s.store.edit(|lib| lib.update(&id, &p));
            })),
        ));
    }
    drop(lib);
    wrap.child(
        row()
            .key("add-to-folder")
            .h(26.0)
            .px(10.0)
            .gap(5.0)
            .radius(13.0)
            .items_center()
            .border(1.0, th::line_strong())
            .border_dash(3.0, 3.0)
            .cursor(Cursor::Pointer)
            .hover_fill(th::field())
            .child(icon(&ic::PLUS, 10.0).color(th::muted()))
            .child(text("Add to collection").font(th::SMALL).color(th::muted()))
            .on_press(|s: &mut State, tx: &mut Tx| actions::folder_pick_menu(s, "add-to-folder", tx)),
    )
}

fn multi(s: &State, m: &super::MultiSummary) -> El {
    let n = m.count;
    let total = m.total_size;
    let mut thumbs = row().key("multi-thumbs").gap(6.0);
    for (kind, path) in &m.previews {
        let mut t = el().size(58.0, 58.0).radius(8.0).clip_rounded(8.0).fill(th::tile_bg());
        if let Some(img) = path.as_deref().and_then(|p| s.image(p, 96)) {
            t = t.child(el().w_full().h_full().pixels_fit(img.pixels(), SurfaceFit::Fill));
        } else {
            let (bg, i) = match kind {
                Kind::Note => (th::card(), &ic::NOTE),
                Kind::Link => (th::tile_bg(), &ic::LINK),
                Kind::Video => (th::tile_bg(), &ic::FILM),
                _ => (th::tile_bg(), &ic::FILE),
            };
            t = t.fill(bg).center().child(icon(i, 20.0).color(if *kind == Kind::Note { Color::srgb(0x6a6a6a) } else { th::faint() }));
        }
        thumbs = thumbs.child(t);
    }
    let mut tags = row().w_full().flex_wrap().gap(6.0);
    for t in &m.common_tags {
        let tag = t.clone();
        tags = tags.child(chip(
            &format!("mtag-{t}"),
            t,
            Some(Box::new(move |s: &mut State, _: &mut Tx| {
                let ids = s.selection.clone();
                let p = Patch { remove_tags: vec![tag.clone()], ..Default::default() };
                s.store.edit(|lib| {
                    for id in &ids {
                        lib.update(id, &p);
                    }
                });
            })),
        ));
    }
    let all_trashed = m.all_trashed;
    col()
        .key("ins-multi")
        .w_full()
        .px(18.0)
        .pb(24.0)
        .gap(18.0)
        .child(col().gap(4.0).child(section_label("Selection")).child(text(format!("{n} items")).font(th::HEAD).color(th::text())))
        .child(thumbs)
        .children((total > 0).then(|| text(human_size(total)).font(th::SMALL).color(th::muted())))
        .child(divider())
        .child(block(
            "Rating",
            stars("multi-rating", 0, 15.0, |s: &mut State, v, _| {
                let ids = s.selection.clone();
                let p = Patch { rating: Some(v), ..Default::default() };
                s.store.edit(|lib| {
                    for id in &ids {
                        lib.update(id, &p);
                    }
                });
            }),
        ))
        .child(block(
            "Tags in common",
            col()
                .w_full()
                .gap(8.0)
                .children((!m.common_tags.is_empty()).then_some(tags))
                .child(
                    field("ins-tag", &s.ins.tag, "Add tags to all…", |s: &mut State| &mut s.ins.tag)
                        .on_submit(|s: &mut State, _| add_tags_from_field(s)),
                ),
        ))
        .child(button("multi-like", "Like all", false, |s: &mut State, _| {
            let ids = s.selection.clone();
            actions::set_liked(s, &ids, true);
        }))
        .child(button("multi-folder", "Add all to a collection…", false, |s: &mut State, tx: &mut Tx| {
            actions::folder_pick_menu(s, "multi-folder", tx)
        }))
        .child(if all_trashed {
            button("multi-restore", "Restore all", false, |s: &mut State, tx: &mut Tx| actions::restore_selected(s, tx))
        } else {
            button("multi-trash", "Move all to trash", false, |s: &mut State, tx: &mut Tx| actions::trash_selected(s, tx))
        })
}
