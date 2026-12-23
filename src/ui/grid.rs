//! The item grid: justified rows (as Eagle and the reference) or a square grid, virtualised so
//! large libraries scroll smoothly.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use rune::{Color, Cursor, Cx, DragItem, El, GrowthSpec, PointerPress, ScrollSpec, SurfaceFit, Tx, col, el, icon, row, text};

use super::icons as ic;
use super::theme as th;
use super::widgets::button;
use super::{Layout, State, actions};
use crate::filter::View;
use crate::model::Kind;

pub struct Cell {
    pub id: String,
    pub w: f32,
    pub kind: Kind,
    pub name: String,
    pub image: Option<PathBuf>,
    pub file: Option<PathBuf>,
    pub ext: String,
    pub duration: f64,
    pub site: String,
    pub url: String,
    pub excerpt: String,
    pub liked: bool,
}

pub struct GridRow {
    pub h: f32,
    pub cells: Vec<Cell>,
}

pub struct GridModel {
    pub rows: Vec<GridRow>,
    pub keys: Vec<String>,
    /// Item id -> (row, column), for keyboard navigation.
    pub pos: HashMap<String, (usize, usize)>,
    pub layout: Layout,
}

const PAD: f32 = 16.0;
const LABEL_H: f32 = 24.0;
/// Room on the right kept for the overlay scroll bar.
const SCROLLBAR: f32 = 0.0;

fn build(s: &State, list: &[String], width: f32) -> GridModel {
    let lib = s.store.lock();
    let gap = th::GAP;
    let target = s.thumb;
    let w = width.max(120.0);
    let cell_of = |id: &str, cw: f32| -> Option<Cell> {
        let it = lib.get(id)?;
        let image = lib
            .thumb_path(it)
            .filter(|p| !p.to_string_lossy().contains(".src."))
            .or_else(|| if it.kind == Kind::Image && it.ext == "svg" { lib.file_path(it) } else { None });
        let excerpt: String = it
            .content
            .lines()
            .map(|l| l.trim().trim_start_matches('#').trim())
            .filter(|l| !l.is_empty())
            .skip(1)
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(400)
            .collect();
        Some(Cell {
            id: it.id.clone(),
            w: cw,
            kind: it.kind,
            name: it.name.clone(),
            image,
            file: lib.file_path(it),
            ext: it.ext.clone(),
            duration: it.duration,
            site: it.site.clone(),
            url: it.url.clone(),
            excerpt,
            liked: it.liked,
        })
    };
    let mut rows = Vec::new();
    match s.layout {
        Layout::Justified => {
            let mut cur: Vec<(String, f32)> = Vec::new();
            let mut sum = 0.0f32;
            let flush = |cur: &mut Vec<(String, f32)>, sum: &mut f32, last: bool, rows: &mut Vec<GridRow>| {
                if cur.is_empty() {
                    return;
                }
                let gaps = gap * (cur.len() as f32 - 1.0);
                let mut h = (w - gaps) / *sum;
                if last {
                    h = h.min(target);
                }
                let mut cells: Vec<Cell> = cur.iter().filter_map(|(id, a)| cell_of(id, (a * h).floor())).collect();
                // Give the pixels flooring dropped to the last tile, so full rows end flush.
                if !last {
                    let extra = (w - cells_w(&cells) - gaps).max(0.0);
                    if let Some(lc) = cells.last_mut() {
                        lc.w += extra;
                    }
                }
                rows.push(GridRow { h: h.floor(), cells });
                cur.clear();
                *sum = 0.0;
            };
            for id in list {
                let Some(it) = lib.get(id) else { continue };
                let a = it.aspect().clamp(0.3, 3.5);
                cur.push((id.clone(), a));
                sum += a;
                if sum * target + gap * (cur.len() as f32 - 1.0) >= w {
                    flush(&mut cur, &mut sum, false, &mut rows);
                }
            }
            flush(&mut cur, &mut sum, true, &mut rows);
        }
        Layout::Grid => {
            let cols = (((w + gap) / (target + gap)).floor() as usize).max(1);
            let size = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor();
            for chunk in list.chunks(cols) {
                let cells = chunk.iter().filter_map(|id| cell_of(id, size)).collect();
                rows.push(GridRow { h: size, cells });
            }
        }
    }
    let mut pos = HashMap::new();
    let mut keys = Vec::with_capacity(rows.len());
    for (r, gr) in rows.iter().enumerate() {
        for (c, cell) in gr.cells.iter().enumerate() {
            pos.insert(cell.id.clone(), (r, c));
        }
        keys.push(format!("row-{}-{}", gr.cells.first().map(|c| c.id.as_str()).unwrap_or(""), gr.cells.len()));
    }
    GridModel { rows, keys, pos, layout: s.layout }
}

fn cells_w(cells: &[Cell]) -> f32 {
    cells.iter().map(|c| c.w).sum()
}

pub fn model(s: &State, list: &Rc<Vec<String>>, width: f32) -> Rc<GridModel> {
    let rev = s.store.lock().rev;
    let key = (rev, width.round() as u32, s.thumb.round() as u32, s.layout, Rc::as_ptr(list) as usize);
    let c = s.cache.borrow_mut();
    if c.grid_key != Some(key) || c.grid.is_none() {
        drop(c);
        let m = Rc::new(build(s, list, width));
        let mut c = s.cache.borrow_mut();
        c.grid = Some(m.clone());
        c.grid_key = Some(key);
        return m;
    }
    c.grid.clone().unwrap_or_else(|| Rc::new(GridModel { rows: vec![], keys: vec![], pos: HashMap::new(), layout: s.layout }))
}

pub fn grid(s: &State, cx: &mut Cx<State>, list: &Rc<Vec<String>>) -> El {
    let area_w = cx.layout_size("grid-area").map(|sz| sz[0]).unwrap_or_else(|| {
        let (ww, _) = cx.window_size();
        ww - if s.show_sidebar { th::SIDEBAR_W } else { 0.0 } - if s.show_inspector { th::INSPECTOR_W } else { 0.0 }
    });
    let content_w = (area_w - PAD * 2.0 - SCROLLBAR).max(100.0);
    let mut area = col().key("grid-area").w_full().grow(1.0).min_h(0.0).fill(th::bg());
    if s.view == View::Trash && !list.is_empty() {
        area = area.child(trash_banner(list.len()));
    }
    if s.view == View::AllTags {
        return area.child(tag_cloud(s));
    }
    if list.is_empty() {
        return area.child(empty_state(s)).on_press(|s: &mut State| {
            s.selection.clear();
            s.load_inspector();
        });
    }
    let m = model(s, list, content_w);
    let labels = s.settings.show_names;
    let est = m.rows.first().map(|r| r.h).unwrap_or(s.thumb) + th::GAP + if labels { LABEL_H } else { 0.0 };
    let km = m.clone();
    let bm = m.clone();
    let rows = col()
        .key("grid-rows")
        .w_full()
        .pl(PAD)
        .pr(PAD + SCROLLBAR)
        .pt(4.0)
        .pb(72.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            m.rows.len(),
            est,
            move |_: &State, i| Cow::Owned(km.keys.get(i).cloned().unwrap_or_default()),
            move |s: &State, i| match bm.rows.get(i) {
                Some(r) => grid_row(s, r, bm.layout, labels),
                None => el(),
            },
        );
    area.child(
        col()
            .key("grid-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .focusable(true)
            .child(rows)
            .scroll(ScrollSpec::default())
            .on_press(|s: &mut State| {
                s.selection.clear();
                s.load_inspector();
                s.popover = None;
            })
            .on_wheel(|s: &mut State, w, _| {
                if w.mods.cmd || w.mods.ctrl {
                    s.thumb = (s.thumb * (1.0 + w.dy * 0.004)).clamp(70.0, 520.0);
                    true
                } else {
                    false
                }
            }),
    )
    .child(super::toolbar::float_controls(s))
}

fn grid_row(s: &State, r: &GridRow, layout: Layout, labels: bool) -> El {
    let mut out = row().w_full().gap(th::GAP).pb(th::GAP);
    for c in &r.cells {
        out = out.child(tile(s, c, r.h, layout, labels));
    }
    out
}

fn fmt_duration(d: f64) -> String {
    let t = d.round() as u64;
    if t >= 3600 { format!("{}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) }
}

/// The thumbnail size to decode for a tile: the next bucket up from its longest side, so a
/// zoom gesture reuses decodes instead of asking for a new size every frame.
fn bucket(longest: f32) -> u32 {
    const B: [u32; 7] = [96, 144, 208, 288, 400, 560, 800];
    B.into_iter().find(|&b| b as f32 >= longest).unwrap_or(1024)
}

/// A dark translucent badge over media.
fn badge(e: El) -> El {
    e.h(20.0).px(7.0).gap(4.0).radius(6.0).items_center().fill(Color::srgba(0x161616d9))
}

/// The dark pill on white link and note cards, with the item's glyph and name.
fn card_pill(glyph: &'static rune::Icon, tint: Color, label: &str, max_w: f32) -> El {
    row()
        .h(30.0)
        .pl(10.0)
        .pr(12.0)
        .gap(6.0)
        .radius(15.0)
        .max_w(max_w)
        .items_center()
        .fill(th::bg())
        .child(icon(glyph, 13.0).color(tint))
        .child(text(label.to_string()).font(th::SMALL_M).color(th::white()).single_line().shrink().truncate())
}

fn tile(s: &State, c: &Cell, h: f32, layout: Layout, labels: bool) -> El {
    let selected = s.selection.iter().any(|x| x == &c.id);
    let fit = if layout == Layout::Grid { SurfaceFit::Fit } else { SurfaceFit::Fill };
    let r = th::TILE_R;
    let mut body = el().key("media").w(c.w).h(h).radius(r).clip_rounded(r).fill(th::tile_bg());
    let size = bucket(c.w.max(h));
    let img = c.image.as_ref().and_then(|p| s.image(p, size));
    let white_card = matches!((c.kind, &img), (Kind::Note, _) | (Kind::Link, None));
    match (c.kind, img) {
        (Kind::Note, _) => body = body.fill(th::card()).child(note_card(c, h)),
        (Kind::Link, None) => body = body.fill(th::card()).child(link_card(c, h)),
        (_, Some(img)) => {
            if layout == Layout::Grid {
                body = body.fill(Color::srgb(0x242424)).padding(8.0);
            }
            body = body.child(el().w_full().h_full().pixels_fit(img.pixels(), fit))
        }
        (k, None) => {
            let g = match k {
                Kind::Video => &ic::FILM,
                Kind::Image => &ic::IMAGE,
                _ => &ic::FILE,
            };
            body = body.center().child(
                col()
                    .gap(6.0)
                    .items_center()
                    .child(icon(g, 24.0).color(th::faint()))
                    .child(text(if c.ext.is_empty() { k.label().to_string() } else { c.ext.to_uppercase() }).font(th::TINY).color(th::faint())),
            );
        }
    }
    if !white_card {
        body = body.child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(r).border(1.0, th::tile_line()).inert());
    }
    let small = h < 84.0 || c.w < 84.0;
    if c.kind == Kind::Video && !small {
        body = body.child(
            badge(row().absolute(8.0, h - 28.0))
                .child(icon(&ic::PLAY, 8.0).color(th::white()))
                .children((c.duration > 0.0).then(|| text(fmt_duration(c.duration)).font(th::TINY.features("'tnum' 1")).color(th::white()))),
        );
    }
    if c.kind == Kind::Image && (c.ext == "gif" || c.ext == "svg") && !small {
        body = body.child(badge(row().absolute(8.0, h - 28.0)).child(text(c.ext.to_uppercase()).font(th::TINY).color(th::white())));
    }
    if c.kind == Kind::Link && c.image.is_some() && !small {
        let label = if c.site.is_empty() { "Link".to_string() } else { c.site.clone() };
        body = body.child(
            badge(row().absolute(8.0, h - 28.0).max_w(c.w - 16.0))
                .child(icon(&ic::LINK, 10.0).color(th::white()))
                .child(text(label).font(th::TINY).color(th::white()).single_line().shrink().truncate()),
        );
    }
    // A liked item wears a small white heart, as in the reference.
    if c.liked {
        body = body.child(
            el().absolute(8.0, 8.0)
                .inert()
                .child(icon(&ic::HEART_FILLED, 14.0).color(if white_card { th::like() } else { th::white() })),
        );
    }
    // The like button shows while the pointer is over the tile.
    if !small {
        let lid = c.id.clone();
        let liked = c.liked;
        body = body.child(
            el().key("like")
                .absolute(c.w - 34.0, 6.0)
                .size(28.0, 28.0)
                .radius(8.0)
                .center()
                .role("button")
                .label(if liked { "Unlike" } else { "Like" })
                .cursor(Cursor::Pointer)
                .fill(Color::srgba(0x161616c7))
                .hover_fill(Color::srgba(0x161616e6))
                .press_scale(0.88)
                .group_opacity(0.0, 1.0)
                .child(icon(if liked { &ic::HEART_FILLED } else { &ic::HEART }, 14.0).color(if liked { th::like() } else { th::white() }))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    actions::set_liked(s, std::slice::from_ref(&lid), !liked);
                    s.toast(if liked { "Removed from Likes" } else { "Added to Likes" }, tx);
                }),
        );
    }
    if selected {
        body = body
            .child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(r).border(3.0, th::accent()).inert())
            .child(el().pin(Some(3.0), Some(3.0), Some(3.0), Some(3.0)).radius((r - 3.0).max(1.0)).border(1.0, Color::srgba(0x00000066)).inert());
    }
    let id = c.id.clone();
    let (id1, id2, id3) = (id.clone(), id.clone(), id.clone());
    let mut t = col()
        .key(format!("tile-{}", c.id))
        .w(c.w)
        .gap(5.0)
        .role("button")
        .label(c.name.clone())
        .cursor(Cursor::Pointer)
        .hover_group()
        .child(body.hover_brightness(1.07))
        .on_press(move |s: &mut State, tx: &mut Tx| actions::click_item(s, &id1, tx.mods()))
        .on_double_press(move |s: &mut State| actions::open_quick(s, &id2))
        .on_secondary_press(move |s: &mut State, p: PointerPress, tx: &mut Tx| {
            if !s.selection.contains(&id3) {
                s.select_only(&id3);
            }
            actions::item_menu(s, p, tx);
        });
    if labels {
        t = t.child(
            text(c.name.clone())
                .font(th::SMALL)
                .color(if selected { th::text() } else { th::muted() })
                .w(c.w)
                .h(LABEL_H - 5.0)
                .single_line()
                .truncate_middle(),
        );
    }
    // Drag items out to other apps (or onto a collection in the sidebar).
    let file = c.file.clone();
    let url = c.url.clone();
    let name = c.name.clone();
    let kind = c.kind;
    let drag_id = c.id.clone();
    t.drag_out(move |s: &State| {
        let mut d = DragItem::new();
        let ids: Vec<String> = if s.selection.contains(&drag_id) { s.selection.clone() } else { vec![drag_id.clone()] };
        if ids.len() > 1 {
            let lib = s.store.lock();
            let mut any = false;
            for id in &ids {
                if let Some(p) = lib.get(id).and_then(|it| lib.file_path(it)) {
                    d = d.file(p);
                    any = true;
                }
            }
            return any.then_some(d);
        }
        match (kind, &file) {
            (_, Some(p)) => Some(d.file(p.clone())),
            (Kind::Link, None) if !url.is_empty() => Some(d.url_with_title(&url, &name)),
            (Kind::Note, None) => {
                let text = s.store.lock().get(&drag_id).map(|it| it.content.clone()).unwrap_or_default();
                Some(d.text(text))
            }
            _ => None,
        }
    })
}

/// A dark round glyph for cards too narrow to hold a named pill.
fn card_dot(glyph: &'static rune::Icon, tint: Color) -> El {
    el().size(24.0, 24.0).radius(12.0).center().fill(th::bg()).child(icon(glyph, 12.0).color(tint))
}

fn note_card(c: &Cell, h: f32) -> El {
    let ink = Color::srgb(0x161616);
    let lines = (((h - 20.0 - 18.0 - 34.0) / 15.0).floor().max(0.0)) as usize;
    let mut card = col().w_full().h_full().padding(10.0).gap(3.0).items_start().clip_y();
    card = card.child(text(c.name.clone()).font(th::SMALL_M).color(ink).max_lines(if h >= 150.0 { 2 } else { 1 }));
    if lines > 0 && !c.excerpt.is_empty() {
        card = card.child(text(c.excerpt.clone()).font(th::TINY.lh(15.0)).color(Color::srgb(0x6a6a6a)).max_lines(lines));
    }
    card = card.child(el().grow(1.0));
    if c.w >= 170.0 {
        card.child(card_pill(&ic::NOTE, th::accent(), "Note", (c.w - 20.0).max(40.0)))
    } else {
        card.child(card_dot(&ic::NOTE, th::accent()))
    }
}

fn link_card(c: &Cell, h: f32) -> El {
    let label = if c.name.is_empty() { "Link".to_string() } else { c.name.clone() };
    let mut card = col().w_full().h_full().padding(12.0).gap(4.0).items_start().clip_y();
    if h >= 150.0 && !c.site.is_empty() {
        card = card.child(text(c.site.clone()).font(th::SMALL_M).color(Color::srgb(0x8a8a8a)).single_line().truncate()).child(el().grow(1.0));
    } else if c.w < 130.0 {
        card = card.child(text(label.clone()).font(th::SMALL_M).color(Color::srgb(0x161616)).max_lines(2)).child(el().grow(1.0));
        return card.child(card_dot(&ic::LINK, th::white()));
    } else {
        card = card.justify_end();
    }
    card.child(card_pill(&ic::LINK, th::white(), &label, (c.w - 24.0).max(40.0)))
}

fn trash_banner(n: usize) -> El {
    row()
        .key("trash-banner")
        .w_full()
        .h(44.0)
        .mx(PAD)
        .mb(10.0)
        .pl(14.0)
        .pr(6.0)
        .gap(10.0)
        .radius(10.0)
        .items_center()
        .fill(th::field())
        .child(icon(&ic::TRASH, 14.0).color(th::muted()))
        .child(text(format!("{n} item{} in the trash", if n == 1 { "" } else { "s" })).font(th::SMALL).color(th::muted()).grow(1.0))
        .child(button("empty-trash", "Empty trash", false, |s: &mut State, _| {
            s.modal = Some(super::Modal::Confirm {
                title: "Empty the trash?".into(),
                body: "Everything in the trash is deleted from disk. This can't be undone.".into(),
                action: super::ConfirmAction::EmptyTrash,
            })
        }))
}

fn empty_state(s: &State) -> El {
    let (title, body) = match &s.view {
        View::Trash => ("The trash is empty", "Deleted items wait here until you empty the trash."),
        View::Likes => ("Nothing liked yet", "Hover a tile and press the heart, or select items and press L."),
        _ if !s.filters.query.is_empty() || s.filters.active() > 0 => ("Nothing matches", "Try other words or clear some filters."),
        View::Folder(_) => ("This collection is empty", "Drop files here, or drag items from the grid onto the collection in the sidebar."),
        View::Smart(_) => ("No matches yet", "Items that fit this smart folder's rules show up here."),
        _ => ("Start your library", "Drop images, videos or folders here, paste with Ctrl+V, or save from the browser extension."),
    };
    col()
        .key("empty")
        .w_full()
        .grow(1.0)
        .center()
        .gap(10.0)
        .child(
            el().size(72.0, 72.0)
                .radius(20.0)
                .center()
                .mb(6.0)
                .gradient(Color::srgb(0x343434), Color::srgb(0x262626))
                .border(1.0, if s.drop_hover { th::accent() } else { Color::srgba(0xffffff14) })
                .shadow(10.0, 30.0, Color::srgba(0x00000080))
                .child(icon(if s.view == View::Trash { &ic::TRASH } else if s.view == View::Likes { &ic::HEART_FILLED } else { &ic::UPLOAD }, 28.0).color(if s.view == View::Likes { th::like() } else { th::text() })),
        )
        .child(text(title).font(th::TITLE).color(th::text()))
        .child(text(body).font(th::BODY.lh(19.0)).color(th::muted()).max_w(360.0).wrap().align(rune::Align::Center))
        .children((!matches!(s.view, View::Trash | View::Likes)).then(|| {
            row()
                .gap(8.0)
                .mt(6.0)
                .child(button("empty-import", "Import files…", true, |s: &mut State, tx: &mut Tx| actions::import_dialog(s, tx)))
                .child(button("empty-link", "Add a link", false, |s: &mut State, _| actions::open_add_link(s)))
        }))
}

fn tag_cloud(s: &State) -> El {
    let tags = s.store.lock().tag_counts();
    let mut wrap = row().key("tag-cloud").w_full().flex_wrap().gap(8.0).px(PAD).pt(4.0).pb(40.0);
    if tags.is_empty() {
        return col()
            .w_full()
            .grow(1.0)
            .center()
            .gap(8.0)
            .child(text("No tags yet").font(th::TITLE).color(th::text()))
            .child(text("Add tags in the inspector, from the extension or through agents.").font(th::BODY).color(th::muted()));
    }
    let q = s.filters.query.to_lowercase();
    for (t, n) in tags.into_iter().filter(|(t, _)| q.is_empty() || t.contains(&q)) {
        let (t1, t2) = (t.clone(), t.clone());
        wrap = wrap.child(
            row()
                .key(format!("tag-{t}"))
                .h(34.0)
                .pl(12.0)
                .pr(12.0)
                .gap(8.0)
                .radius(10.0)
                .items_center()
                .role("button")
                .label(t.clone())
                .cursor(Cursor::Pointer)
                .fill(th::field())
                .hover_brightness(1.2)
                .press_scale(0.97)
                .child(icon(&ic::TAG, 13.0).color(th::muted()))
                .child(text(t.clone()).font(th::BODY_M).color(th::text()))
                .child(text(n.to_string()).font(th::SMALL).color(th::muted()))
                .on_press(move |s: &mut State| s.set_view(View::Tag(t1.clone())))
                .on_secondary_press(move |s: &mut State, p: PointerPress, tx: &mut Tx| actions::tag_menu(s, &t2, p, tx)),
        );
    }
    col().key("tags-scroll").w_full().grow(1.0).min_h(0.0).child(wrap).scroll(ScrollSpec::default())
}
