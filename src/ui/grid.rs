//! The item grid: justified rows (as Eagle and the reference) or a square grid, virtualised so
//! large libraries scroll smoothly.

use std::borrow::Cow;
use std::path::PathBuf;
use std::rc::Rc;

use rune::{Color, Cursor, Cx, DragItem, El, GrowthSpec, PointerPress, ScrollSpec, SurfaceFit, Tx, col, el, icon, row, text};

use super::icons as ic;
use super::theme as th;
use super::widgets::button;
use super::{Layout, State, actions};
use crate::filter::View;
use crate::model::Kind;

/// The empty library's hint, with this platform's paste shortcut.
static PASTE_HINT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| crate::os::keys("Drop images, videos or folders here, paste with Ctrl+V, or save from the browser extension."));

pub struct Cell {
    pub id: String,
    pub w: f32,
    /// The tile's own height, for masonry columns (other layouts use the row's).
    pub h: f32,
    pub rating: u8,
    pub tags: Vec<String>,
    pub size: u64,
    pub dims: (u32, u32),
    pub added: i64,
    pub comments: usize,
    pub kind: Kind,
    pub name: String,
    pub image: Option<PathBuf>,
    /// The 2048 px preview, for tiles bigger than the thumbnail.
    pub preview: Option<PathBuf>,
    /// A video's filmstrip, for scrubbing by hovering.
    pub strip: Option<PathBuf>,
    pub file: Option<PathBuf>,
    pub ext: String,
    pub duration: f64,
    pub site: String,
    pub url: String,
    pub excerpt: String,
    pub liked: bool,
}

/// A tile's place in the layout. Copy-sized (no String allocations per item); the rest of what
/// it draws is read directly by index when its row comes on screen.
#[derive(Clone, Copy)]
pub struct Slot {
    pub list_pos: usize,
    pub item_idx: usize,
    pub w: f32,
    /// The tile's own height, for masonry columns (other layouts use the row's).
    pub h: f32,
}

pub struct GridRow {
    pub h: f32,
    pub cells: Vec<Slot>,
    /// Masonry: how many of `cells` (in order) fall in each column.
    pub columns: Vec<usize>,
    /// Masonry: extra space between the tiles of each column, so columns end together.
    pub pads: Vec<f32>,
}

pub struct GridModel {
    pub rows: Vec<GridRow>,
    pub layout: Layout,
}

impl GridModel {
    /// Locate an item's `(row, column)` on demand for Up/Down keyboard navigation.
    pub fn find_pos(&self, list: &[String], id: &str) -> Option<(usize, usize)> {
        let want_pos = list.iter().position(|x| x == id)?;
        for (r, gr) in self.rows.iter().enumerate() {
            if let Some(c) = gr.cells.iter().position(|sl| sl.list_pos == want_pos) {
                return Some((r, c));
            }
        }
        None
    }
}

const PAD: f32 = 16.0;
const LIST_ROW_H: f32 = 56.0;
const LABEL_H: f32 = 24.0;
/// Room on the right kept for the overlay scroll bar.
const SCROLLBAR: f32 = 0.0;

/// Everything a tile draws, read directly by index from the library when its row comes on screen.
fn make_cell(lib: &crate::library::Library, slot: &Slot) -> Option<Cell> {
    let it = lib.data.items.get(slot.item_idx)?;
    let image = lib
        .thumb_path(it)
        .filter(|p| !p.to_string_lossy().contains(".src."))
        .or_else(|| if it.kind == Kind::Image && it.ext == "svg" { lib.file_path(it) } else { None });
    let excerpt: String = if it.kind == Kind::Note {
        it.content
            .lines()
            .map(|l| l.trim().trim_start_matches('#').trim())
            .filter(|l| !l.is_empty())
            .skip(1)
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(400)
            .collect()
    } else {
        String::new()
    };
    Some(Cell {
        id: it.id.clone(),
        w: slot.w,
        h: slot.h,
        rating: it.rating,
        tags: it.tags.clone(),
        size: it.size,
        dims: (it.width, it.height),
        added: it.added,
        comments: it.annotations.len(),
        kind: it.kind,
        name: it.name.clone(),
        image,
        preview: it.preview.as_deref().map(|p| lib.abs(p)),
        strip: it.strip.as_deref().filter(|p| p.ends_with(".jpg")).map(|p| lib.abs(p)),
        file: lib.file_path(it),
        ext: it.ext.clone(),
        duration: it.duration,
        site: it.site.clone(),
        url: it.url.clone(),
        excerpt,
        liked: it.liked,
    })
}

fn build(s: &State, indices: &[usize], width: f32) -> GridModel {
    let lib = s.store.lock();
    let items = &lib.data.items;
    let gap = th::GAP;
    let target = s.thumb;
    let w = width.max(120.0);
    let mut rows = Vec::new();
    match s.layout {
        Layout::Justified => {
            let mut cur: Vec<(usize, usize, f32)> = Vec::new();
            let mut sum = 0.0f32;
            let flush = |cur: &mut Vec<(usize, usize, f32)>, sum: &mut f32, last: bool, rows: &mut Vec<GridRow>| {
                if cur.is_empty() {
                    return;
                }
                let gaps = gap * (cur.len() as f32 - 1.0);
                let mut h = (w - gaps) / *sum;
                if last {
                    h = h.min(target);
                }
                let mut cells: Vec<Slot> = cur
                    .iter()
                    .map(|&(list_pos, item_idx, a)| Slot { list_pos, item_idx, w: (a * h).floor(), h: 0.0 })
                    .collect();
                // Give the pixels flooring dropped to the last tile, so full rows end flush.
                if !last {
                    let extra = (w - cells_w(&cells) - gaps).max(0.0);
                    if let Some(lc) = cells.last_mut() {
                        lc.w += extra;
                    }
                }
                rows.push(GridRow { h: h.floor(), cells, columns: Vec::new(), pads: Vec::new() });
                cur.clear();
                *sum = 0.0;
            };
            for (list_pos, &item_idx) in indices.iter().enumerate() {
                let Some(it) = items.get(item_idx) else { continue };
                let a = it.aspect().clamp(0.3, 3.5);
                cur.push((list_pos, item_idx, a));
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
            rows.reserve(indices.len().div_ceil(cols));
            for (chunk_i, chunk) in indices.chunks(cols).enumerate() {
                let base = chunk_i * cols;
                let cells = chunk
                    .iter()
                    .enumerate()
                    .map(|(k, &item_idx)| Slot { list_pos: base + k, item_idx, w: size, h: 0.0 })
                    .collect();
                rows.push(GridRow { h: size, cells, columns: Vec::new(), pads: Vec::new() });
            }
        }
        Layout::Masonry => {
            // Columns, each tile at its own height, built in bands so the grid stays virtualised.
            let cols = (((w + gap) / (target * 1.25 + gap)).floor() as usize).max(1);
            let cw = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor();
            let per_band = cols * 10;
            let n_bands = indices.len().div_ceil(per_band);
            rows.reserve(n_bands);
            for (b, chunk) in indices.chunks(per_band).enumerate() {
                let base = b * per_band;
                let last = b + 1 == n_bands;
                let mut columns: Vec<Vec<(usize, usize, f32)>> = vec![Vec::new(); cols];
                let mut heights = vec![0.0f32; cols];
                for (k, &item_idx) in chunk.iter().enumerate() {
                    let Some(it) = items.get(item_idx) else { continue };
                    let th_ = cw / it.aspect().clamp(0.45, 2.6);
                    let c = (0..cols).min_by(|&a, &b| heights[a].total_cmp(&heights[b])).unwrap_or(0);
                    columns[c].push((base + k, item_idx, th_));
                    heights[c] += th_ + gap;
                }
                let band = heights.iter().cloned().fold(0.0f32, f32::max) - gap;
                let mut cells = Vec::with_capacity(chunk.len());
                let mut lens = Vec::with_capacity(cols);
                let mut pads = Vec::with_capacity(cols);
                for col_items in &columns {
                    let n = col_items.len();
                    let total: f32 = col_items.iter().map(|(_, _, h)| h).sum();
                    let gaps = gap * (n as f32 - 1.0).max(0.0);
                    let k = if last || total <= 0.0 { 1.0 } else { ((band - gaps) / total).clamp(0.9, 1.1) };
                    let mut heights: Vec<f32> = col_items.iter().map(|(_, _, h)| (h * k).floor()).collect();
                    let mut extra = if last { 0.0 } else { band - gaps - heights.iter().sum::<f32>() };
                    if extra.abs() < n as f32 + 1.0 {
                        if let Some(h) = heights.last_mut() {
                            *h += extra;
                        }
                        extra = 0.0;
                    }
                    let pad = if n > 1 { (extra / (n as f32 - 1.0)).max(0.0) } else { 0.0 };
                    for (&(list_pos, item_idx, _), hh) in col_items.iter().zip(heights) {
                        cells.push(Slot { list_pos, item_idx, w: cw, h: hh.max(20.0) });
                    }
                    lens.push(n);
                    pads.push(pad.floor());
                }
                rows.push(GridRow { h: band.max(0.0), cells, columns: lens, pads });
            }
        }
        Layout::List => {
            rows.reserve(indices.len());
            for (list_pos, &item_idx) in indices.iter().enumerate() {
                rows.push(GridRow {
                    h: LIST_ROW_H,
                    cells: vec![Slot { list_pos, item_idx, w, h: 0.0 }],
                    columns: Vec::new(),
                    pads: Vec::new(),
                });
            }
        }
    }
    GridModel { rows, layout: s.layout }
}

fn cells_w(cells: &[Slot]) -> f32 {
    cells.iter().map(|c| c.w).sum()
}

pub fn model(s: &State, indices: &Rc<Vec<usize>>, width: f32) -> Rc<GridModel> {
    let rev = s.store.lock().rev;
    let key = (rev, width.round() as u32, s.thumb.round() as u32, s.layout, Rc::as_ptr(indices) as usize);
    let c = s.cache.borrow_mut();
    if c.grid_key != Some(key) || c.grid.is_none() {
        drop(c);
        let t = std::time::Instant::now();
        let m = Rc::new(build(s, indices, width));
        if crate::media::timing() {
            eprintln!("kept: layout {} rows in {:?}", m.rows.len(), t.elapsed());
        }
        let mut c = s.cache.borrow_mut();
        c.grid = Some(m.clone());
        c.grid_key = Some(key);
        return m;
    }
    c.grid.clone().unwrap_or_else(|| Rc::new(GridModel { rows: vec![], layout: s.layout }))
}

pub fn grid(s: &State, cx: &mut Cx<State>, list: &Rc<Vec<String>>, indices: &Rc<Vec<usize>>) -> El {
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
        return area.child(empty_state(s)).children(jobs(s)).on_press(|s: &mut State| {
            s.selection.clear();
            s.selection_changed();
            s.load_inspector();
        });
    }
    let m = model(s, indices, content_w);
    let labels = s.settings.show_names;
    let labels = labels && !matches!(s.layout, Layout::List);
    let est = m.rows.first().map(|r| r.h).unwrap_or(s.thumb) + if s.layout == Layout::List { 2.0 } else { th::GAP } + if labels { LABEL_H } else { 0.0 };
    let km = m.clone();
    let kl = list.clone();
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
            move |_: &State, i| {
                let Some(gr) = km.rows.get(i) else { return Cow::Borrowed("") };
                let id = gr.cells.first().and_then(|c| kl.get(c.list_pos)).map(String::as_str).unwrap_or("");
                Cow::Owned(format!("row-{id}-{}", gr.cells.len()))
            },
            move |s: &State, i| match bm.rows.get(i) {
                Some(r) => grid_row(s, r, bm.layout, labels),
                None => el(),
            },
        );
    if s.layout == Layout::List {
        area = area.child(list_header(s));
    }
    area.child(
        col()
            .key("grid-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .focusable(true)
            .child(rows)
            .scroll(ScrollSpec::default())
            // A click on a tile focuses this scroll view, which would take Space (as a scroll
            // key, or as pressing it) before Kept's shortcuts: give them the key first.
            .on_key(|s: &mut State, k: &rune::KeyEvent, tx: &mut Tx| actions::on_key(s, k, tx))
            .on_press(|s: &mut State| {
                s.selection.clear();
                s.selection_changed();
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
    .children(jobs(s))
}

/// Downloads running in the background (videos through yt-dlp), in the grid's corner: what
/// it's getting and how far along, or why it failed.
fn jobs(s: &State) -> Option<El> {
    let jobs = s.store.jobs();
    if jobs.is_empty() {
        return None;
    }
    let mut c = col().key("jobs").pin(Some(PAD + 2.0), None, None, Some(18.0)).gap(8.0).items_start();
    for j in jobs.iter().rev().take(3) {
        let failed = j.error.is_some();
        let text_ = match &j.error {
            Some(e) => e.clone(),
            None if j.progress > 0.0 => format!("{} · {}%", j.label, (j.progress * 100.0).round() as i32),
            None => format!("{}…", j.label.trim_end_matches('…')),
        };
        let w = 360.0;
        c = c.child(
            col()
                .key(format!("job-{}", j.id))
                .w(w)
                .padding(12.0)
                .gap(9.0)
                .radius(12.0)
                .fill(Color::srgba(0x2a2a2af2))
                .border(1.0, Color::srgba(0xffffff14))
                .shadow(8.0, 24.0, Color::srgba(0x00000080))
                .child(
                    row()
                        .w_full()
                        .gap(9.0)
                        .items_start()
                        .child(el().size(8.0, 8.0).mt(5.0).radius(4.0).fill(if failed { th::danger() } else { th::accent() }))
                        .child(text(text_).font(th::SMALL_M.lh(18.0)).color(th::white()).wrap().grow(1.0).shrink().min_w(0.0)),
                )
                .children(j.ai_setup.then(|| {
                    row().w_full().pl(17.0).child(button(&format!("job-fix-{}", j.id), "Open Settings › AI", false, |s: &mut State, _| {
                        s.modal = Some(super::Modal::Settings { tab: super::tab::AI });
                        actions::ai_check(s);
                    }))
                }))
                .children((!failed).then(|| {
                    el().w_full().h(3.0).radius(2.0).fill(Color::srgba(0xffffff1a)).child(el().w(((w - 24.0) * j.progress.clamp(0.03, 1.0)).round()).h(3.0).radius(2.0).fill(th::accent()))
                })),
        );
    }
    Some(c)
}

fn grid_row(s: &State, r: &GridRow, layout: Layout, labels: bool) -> El {
    let cells: Vec<Cell> = {
        let lib = s.store.lock();
        r.cells.iter().filter_map(|sl| make_cell(&lib, sl)).collect()
    };
    match layout {
        Layout::List => return cells.first().map(|c| list_row(s, c)).unwrap_or_else(el),
        Layout::Masonry => {
            let mut out = row().w_full().gap(th::GAP).pb(th::GAP).items_start();
            let mut i = 0;
            for (ci, &n) in r.columns.iter().enumerate() {
                let mut column = col().gap(th::GAP + r.pads.get(ci).copied().unwrap_or(0.0));
                for c in cells.iter().skip(i).take(n) {
                    column = column.child(tile(s, c, c.h, layout, labels));
                }
                i += n;
                out = out.child(column);
            }
            return out;
        }
        _ => {}
    }
    let mut out = row().w_full().gap(th::GAP).pb(th::GAP);
    for c in &cells {
        out = out.child(tile(s, c, r.h, layout, labels));
    }
    out
}

/// One line of the list view: preview, name, type, size, rating, tags and date.
fn list_row(s: &State, c: &Cell) -> El {
    let selected = s.is_selected(&c.id);
    let img = c.image.as_ref().and_then(|p| s.image(p, 96));
    let thumb = el().size(44.0, 44.0).radius(7.0).clip_rounded(7.0).fill(th::tile_bg()).center();
    let thumb = match (c.kind, img) {
        (_, Some(img)) => thumb.child(el().w_full().h_full().pixels_fit(img.pixels(), SurfaceFit::Fill)),
        (k, None) => thumb.child(icon(
            match k {
                Kind::Note => &ic::NOTE,
                Kind::Link => &ic::LINK,
                Kind::Video => &ic::FILM,
                Kind::Audio => &ic::AUDIO,
                Kind::Image => &ic::IMAGE,
                Kind::File => &ic::FILE,
            },
            18.0,
        )
        .color(th::faint())),
    };
    let kind = if c.ext.is_empty() { c.kind.label().to_string() } else { c.ext.to_uppercase() };
    let dims = if c.dims.0 > 0 { format!("{} × {}", c.dims.0, c.dims.1) } else if c.duration > 0.0 { fmt_duration(c.duration) } else { String::new() };
    let size = if c.size > 0 { crate::library::human_size(c.size) } else { String::new() };
    let stars = if c.rating > 0 { "\u{2605}".repeat(c.rating as usize) } else { String::new() };
    let id = c.id.clone();
    let (id1, id2, id3) = (id.clone(), id.clone(), id.clone());
    let cell = |t: String, w: f32| text(t).font(th::SMALL).color(th::muted()).w(w).single_line().truncate();
    row()
        .key(format!("tile-{}", c.id))
        .w_full()
        .h(LIST_ROW_H)
        .mb(2.0)
        .px(8.0)
        .gap(14.0)
        .radius(10.0)
        .items_center()
        .role("button")
        .label(c.name.clone())
        .cursor(Cursor::Pointer)
        .fill(if selected { th::active() } else { Color::TRANSPARENT })
        .hover_fill(if selected { th::active() } else { th::hover() })
        .child(thumb)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .children(c.liked.then(|| icon(&ic::HEART_FILLED, 11.0).color(th::like())))
                        .child(text(c.name.clone()).font(th::BODY_M).color(th::text()).single_line().truncate().shrink())
                        .children((c.comments > 0).then(|| icon(&ic::COMMENT, 11.0).color(th::faint()))),
                )
                .children({
                    let sub = if c.tags.is_empty() { c.site.clone() } else { c.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join("  ") };
                    (!sub.is_empty()).then(|| text(sub).font(th::SMALL).color(th::faint()).single_line().truncate())
                }),
        )
        .child(cell(kind, 64.0))
        .child(cell(dims, 96.0))
        .child(cell(size, 72.0))
        .child(text(stars).font(th::SMALL).color(th::accent()).w(84.0).single_line())
        .child(cell(crate::library::short_date(c.added), 84.0))
        .on_press(move |s: &mut State, tx: &mut Tx| actions::click_item(s, &id1, tx.mods()))
        .on_double_press(move |s: &mut State| actions::open_quick(s, &id2))
        .on_secondary_press(move |s: &mut State, p: PointerPress, tx: &mut Tx| {
            if !s.selection.contains(&id3) {
                s.select_only(&id3);
            }
            actions::item_menu(s, p, tx);
        })
}

/// The column header over the list layout. Each label sorts by its column; pressing the
/// active one flips the direction.
fn list_header(s: &State) -> El {
    use crate::filter::SortKey;
    let head = |key: SortKey, label: &str, w: Option<f32>| {
        let on = s.sort.key == key;
        let arrow = if on { if s.sort.desc { " \u{2193}" } else { " \u{2191}" } } else { "" };
        let mut e = row()
            .key(format!("lh-{}", key.id()))
            .h(24.0)
            .items_center()
            .cursor(Cursor::Pointer)
            .role("button")
            .child(text(format!("{label}{arrow}")).font(th::SMALL_M).color(if on { th::text() } else { th::faint() }).single_line())
            .on_press(move |s: &mut State| {
                if s.sort.key == key {
                    s.sort.desc = !s.sort.desc;
                } else {
                    s.sort.key = key;
                    s.sort.desc = !matches!(key, SortKey::Name | SortKey::Kind);
                }
                s.save_settings();
            });
        e = match w {
            Some(w) => e.w(w),
            None => e.grow(1.0).shrink().min_w(0.0),
        };
        e
    };
    let cols = row()
        .w_full()
        .px(8.0)
        .pb(4.0)
        .gap(14.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], th::line())
        .child(el().w(44.0))
        .child(head(SortKey::Name, "Name", None))
        .child(head(SortKey::Kind, "Type", Some(64.0)))
        .child(head(SortKey::Dimensions, "Dimensions", Some(96.0)))
        .child(head(SortKey::Size, "Size", Some(72.0)))
        .child(head(SortKey::Rating, "Rating", Some(84.0)))
        .child(head(SortKey::Added, "Added", Some(84.0)));
    row().key("list-header").w_full().pl(PAD).pr(PAD + SCROLLBAR).pt(2.0).pb(4.0).child(cols)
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
    let selected = s.is_selected(&c.id);
    let fit = if layout == Layout::Grid { SurfaceFit::Fit } else { SurfaceFit::Fill };
    let _ = h;
    let r = th::TILE_R;
    let mut body = el().key("media").w(c.w).h(h).radius(r).clip_rounded(r).fill(th::tile_bg());
    let size = bucket(c.w.max(h));
    // A tile wider than the thumbnail's pixels (a big tile, or a high-DPI screen) draws from the
    // preview instead, so it never shows a blown-up thumbnail.
    let need = c.w.max(h) * s.scale.get();
    let src = if need > crate::media::THUMB_MAX as f32 * 1.05 { c.preview.as_ref().or(c.image.as_ref()) } else { c.image.as_ref() };
    let img = src.and_then(|p| s.image(p, size));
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
                Kind::Audio => &ic::AUDIO,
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
    // Scrubbing: where the pointer is across a video's tile picks a frame from its filmstrip,
    // and a bar and the time follow the pointer smoothly between frames.
    if c.kind == Kind::Video
        && let Some(strip) = &c.strip
    {
        let (cols, rows) = crate::model::strip_grid(&strip.to_string_lossy());
        let n = cols * rows;
        let (id, id2) = (c.id.clone(), c.id.clone());
        let tile_w = c.w;
        body = body
            // Instant: a pointer move's change would otherwise play on Rune's layout spring,
            // and the filmstrip would slide from frame to frame (two frames on the tile at
            // once, the bar hidden under them) instead of cutting to the one under the pointer.
            .on_pointer_move_local(move |s: &mut State, p, tx| {
                tx.instant();
                let f = (p.x / p.w.max(1.0)).clamp(0.0, 0.999);
                let frame = (f * n as f32) as u32;
                // A new frame, or the pointer moved a point: the bar glides with it.
                let moved = s.scrub.as_ref().is_none_or(|(i, fr, pf)| *i != id || *fr != frame || ((pf - f) * tile_w).abs() >= 1.0);
                if moved {
                    s.scrub = Some((id.clone(), frame, f));
                }
            })
            .on_hover_change(move |s: &mut State, inside, tx| {
                tx.instant();
                if !inside && s.scrub.as_ref().is_some_and(|(i, ..)| *i == id2) {
                    s.scrub = None;
                }
            });
        if let Some((_, frame, f)) = s.scrub.as_ref().filter(|(i, ..)| *i == c.id) {
            let w = c.w;
            let img = s.sheet_image(strip);
            if let Some(img) = &img {
                img.warm();
            }
            // Until the sheet is on the GPU the tile keeps its thumbnail, with the bar on it.
            let ready = img.as_ref().is_some_and(|i| i.is_resident() || rune::is_headless());
            let mut over = el().absolute(0.0, 0.0).size(w, h).inert();
            if ready && let Some(img) = img {
                // Each frame covers the tile, as the thumbnail does.
                let fa = if c.dims.0 > 0 && c.dims.1 > 0 { c.dims.0 as f32 / c.dims.1 as f32 } else { 16.0 / 9.0 };
                let (fw, fh) = if w / h.max(1.0) > fa { (w, w / fa) } else { (h * fa, h) };
                let (fc, fr) = ((*frame % cols) as f32, (*frame / cols) as f32);
                over = over.fill(th::tile_bg()).clip_rounded(0.0).child(
                    el().absolute(((w - fw) / 2.0 - fc * fw).floor(), ((h - fh) / 2.0 - fr * fh).floor())
                        .size(fw * cols as f32, fh * rows as f32)
                        .pixels_fit(img.pixels(), SurfaceFit::Stretch),
                );
            }
            over = over.child(el().absolute(0.0, h - 3.0).size(w, 3.0).fill(Color::srgba(0xffffff33)))
                .child(el().absolute(0.0, h - 3.0).size((w * f).max(3.0), 3.0).fill(th::accent()));
            if c.duration > 0.0 && w >= 96.0 && h >= 64.0 {
                // The time under the pointer, just above the bar, kept inside the tile.
                let label = fmt_duration(c.duration * *f as f64);
                let pw = 14.0 + 6.2 * label.len() as f32;
                over = over.child(
                    badge(row().absolute((w * f - pw / 2.0).clamp(6.0, (w - pw - 6.0).max(6.0)), h - 28.0))
                        .child(text(label).font(th::TINY.features("'tnum' 1")).color(th::white())),
                );
            }
            body = body.child(over);
        }
    }
    if !white_card {
        body = body.child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(r).border(1.0, th::tile_line()).inert());
    }
    let small = h < 84.0 || c.w < 84.0;
    // While scrubbing, the time under the pointer stands in for the length.
    let scrubbing = s.scrub.as_ref().is_some_and(|(i, ..)| *i == c.id);
    if matches!(c.kind, Kind::Video | Kind::Audio) && !small && !scrubbing {
        body = body.child(
            badge(row().absolute(8.0, h - 28.0))
                .child(icon(if c.kind == Kind::Audio { &ic::AUDIO } else { &ic::PLAY }, if c.kind == Kind::Audio { 11.0 } else { 8.0 }).color(th::white()))
                .children((c.duration > 0.0).then(|| text(fmt_duration(c.duration)).font(th::TINY.features("'tnum' 1")).color(th::white()))),
        );
    }
    let format_badge = match c.kind {
        Kind::Image => c.ext == "gif" || c.ext == "svg" || !crate::library::draws_natively(&c.ext),
        Kind::File => c.image.is_some(),
        _ => false,
    };
    if format_badge && !c.ext.is_empty() && !small {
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
    // A liked item wears a small heart on a dark chip, which reads on light pictures too.
    if c.liked {
        body = body.child(
            el().absolute(6.0, 6.0)
                .size(24.0, 24.0)
                .radius(12.0)
                .center()
                .inert()
                .fill(Color::srgba(0x161616b3))
                .child(icon(&ic::HEART_FILLED, 12.0).color(th::like())),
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
    let searching = !s.filters.query.is_empty() || s.filters.active() > 0;
    let library_empty = s.store.lock().data.items.iter().all(|it| it.deleted.is_some());
    // Title, explanation, icon, and whether to offer importing.
    let (title, body, glyph, import): (&str, &str, &rune::Icon, bool) = match &s.view {
        View::Trash => ("The trash is empty", "Deleted items wait here until you empty the trash.", &ic::TRASH, false),
        View::Likes => ("Nothing liked yet", "Hover a tile and press the heart, or select items and press L.", &ic::HEART_FILLED, false),
        _ if searching => ("Nothing matches", "Try other words or clear some filters.", &ic::SEARCH, false),
        View::Folder(_) => ("This collection is empty", "Drop files here, or drag items from the grid onto the collection in the sidebar.", &ic::UPLOAD, true),
        View::Smart(_) => ("No matches yet", "Items that fit this smart folder's rules show up here.", &ic::SEARCH_SMART, false),
        View::Duplicates => ("No duplicates", "Every file in this library is here only once.", &ic::DUPLICATE, false),
        View::Similar(_) => ("Nothing looks like this", "No other picture in the library is close to this one.", &ic::SIMILAR, false),
        View::Tag(_) => ("Nothing has this tag", "Items you tag with it show up here.", &ic::TAG, false),
        _ if library_empty => ("Start your library", PASTE_HINT.as_str(), &ic::UPLOAD, true),
        View::Uncategorized => ("Inbox zero", "Everything is in a collection. New finds that aren't filed yet land here.", &ic::INBOX, false),
        View::Untagged => ("Everything is tagged", "Items without a tag show up here.", &ic::TAG, false),
        View::Recent => ("Nothing new this week", "Items you add show up here for seven days.", &ic::CLOCK, true),
        _ => ("Start your library", PASTE_HINT.as_str(), &ic::UPLOAD, true),
    };
    let tint = if s.view == View::Likes { th::like() } else { th::text() };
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
                .child(icon(glyph, 28.0).color(tint)),
        )
        .child(text(title).font(th::TITLE).color(th::text()))
        .child(text(body).font(th::BODY.lh(19.0)).color(th::muted()).max_w(360.0).wrap().align(rune::Align::Center))
        .children(import.then(|| {
            row()
                .gap(8.0)
                .mt(6.0)
                .child(button("empty-import", "Import files…", true, |s: &mut State, tx: &mut Tx| actions::import_dialog(s, tx)))
                .child(button("empty-link", "Add a link", false, |s: &mut State, _| actions::open_add_link(s)))
        }))
}

fn tag_cloud(s: &State) -> El {
    let tags = s.tag_counts();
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
    for (t, n) in tags.iter().filter(|(t, _)| q.is_empty() || t.contains(&q)) {
        let (t1, t2) = (t.clone(), t.clone());
        let n = *n;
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
