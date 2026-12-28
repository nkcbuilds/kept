//! The toolbar across the top of the grid (it is also the window's title bar), the filter bar
//! under it and the floating zoom, layout and sort controls over the grid's corner.

use rune::{Align, Color, Cursor, Cx, El, Phase, PopupItem, PopupMenu, Side, Tx, col, el, icon, row, text, text_input};

use super::icons as ic;
use super::theme as th;
use super::widgets::{float_btn, segment, tool_btn};
use super::{Field, Layout, Popover, State};
use crate::filter::{DateRange, Shape, SortKey, View};
use crate::model::Kind;

pub fn view_title(s: &State) -> String {
    let lib = s.store.lock();
    match &s.view {
        View::All => lib.data.name.clone(),
        View::Uncategorized => "Inbox".into(),
        View::Untagged => "Untagged".into(),
        View::Likes => "Likes".into(),
        View::Recent => "Added This Week".into(),
        View::Trash => "Trash".into(),
        View::AllTags => "Tags".into(),
        View::Folder(id) => lib.folder(id).map(|f| f.name.clone()).unwrap_or_else(|| "Collection".into()),
        View::Smart(id) => lib.data.smart_folders.iter().find(|f| &f.id == id).map(|f| f.name.clone()).unwrap_or_default(),
        View::Tag(t) => format!("#{t}"),
        View::Duplicates => "Duplicates".into(),
        View::Similar(id) => lib.get(id).map(|it| format!("Similar to \u{201c}{}\u{201d}", it.name)).unwrap_or_else(|| "Similar".into()),
    }
}

fn sort_phrase(s: &State) -> &'static str {
    match (s.sort.key, s.sort.desc) {
        (SortKey::Random, _) => "shuffled",
        (SortKey::Added, true) => "newest first",
        (SortKey::Added, false) => "oldest first",
        (SortKey::Modified, _) => "by date modified",
        (SortKey::Name, _) => "by name",
        (SortKey::Rating, _) => "by rating",
        (SortKey::Size, _) => "by size",
        (SortKey::Dimensions, _) => "by dimensions",
        (SortKey::Kind, _) => "by type",
    }
}

pub fn toolbar(s: &State, cx: &mut Cx<State>, list: &[String], counts: &crate::filter::Counts) -> El {
    let insets = cx.chrome_insets();
    let tags_view = s.view == View::AllTags;
    let n = if tags_view { counts.tags } else { list.len() };
    let unit = if tags_view { if n == 1 { "tag" } else { "tags" } } else if n == 1 { "item" } else { "items" };
    let mut sub = format!("{n} {unit}");
    if !tags_view {
        sub.push_str(" \u{b7} ");
        sub.push_str(sort_phrase(s));
    }
    let nf = s.filters.active();
    if nf > 0 {
        sub.push_str(&format!(" \u{b7} {nf} filter{}", if nf == 1 { "" } else { "s" }));
    }

    let mut left = row().key("tb-left").grow(1.0).min_w(0.0).h_full().gap(10.0).items_center().window_drag();
    if !s.show_sidebar {
        left = left.child(super::widgets::icon_btn("show-sidebar", &ic::SIDEBAR, &crate::os::keys("Show sidebar (Ctrl+\\)"), false, |s: &mut State, _| {
            s.show_sidebar = true
        }));
    }
    left = left.child(
        col()
            .key("title")
            .shrink()
            .min_w(0.0)
            .gap(1.0)
            .child(text(view_title(s)).font(th::TITLE).color(th::text()).single_line().truncate())
            .child(text(sub).font(th::TINY.lh(14.0)).color(th::muted()).single_line().truncate()),
    );

    let mut center = row().key("tb-center").gap(6.0).items_center();
    if s.view != View::AllTags {
        center = center
        .child(segment("lay-justified", "Grid", s.layout == Layout::Justified, |s: &mut State, _| {
            s.layout = Layout::Justified;
            s.save_settings();
        }))
        .child(segment("lay-masonry", "Masonry", s.layout == Layout::Masonry, |s: &mut State, _| {
            s.layout = Layout::Masonry;
            s.save_settings();
        }))
        .child(segment("lay-grid", "Tiles", s.layout == Layout::Grid, |s: &mut State, _| {
            s.layout = Layout::Grid;
            s.save_settings();
        }))
        .child(segment("lay-list", "List", s.layout == Layout::List, |s: &mut State, _| {
            s.layout = Layout::List;
            s.save_settings();
        }));
    }

    let mut right = row().key("tb-right").grow(1.0).min_w(0.0).h_full().gap(8.0).items_center().justify_end().window_drag();
    right = right.child(filter_button(s)).child(tool_btn("toggle-inspector", &ic::INSPECTOR, "Inspector (I)", s.show_inspector, |s: &mut State, _| {
        s.show_inspector = !s.show_inspector;
        s.save_settings();
    }));
    right = if s.search_open || !s.search.text.is_empty() {
        right.child(search_box(s))
    } else {
        right.child(tool_btn("search-btn", &ic::SEARCH, &crate::os::keys("Search (Ctrl+F)"), false, |s: &mut State, tx: &mut Tx| {
            s.search_open = true;
            tx.focus("search-field", true);
        }))
    };

    row()
        .key("toolbar")
        .w_full()
        .h(th::TITLEBAR_H)
        .pl(if s.show_sidebar { 18.0 } else { 10.0 + insets.leading })
        .pr(if s.show_inspector { 16.0 } else { 12.0 + insets.trailing })
        .gap(12.0)
        .items_center()
        .child(left)
        .child(center)
        .child(right)
}

fn filter_button(s: &State) -> El {
    let n = s.filters.active();
    let mut b = tool_btn("filter", &ic::FILTER, "Filter (F)", s.show_filter_bar, |s: &mut State, _| {
        s.show_filter_bar = !s.show_filter_bar;
        s.popover = None;
    });
    if n > 0 && !s.show_filter_bar {
        b = b.child(
            el().absolute(19.0, -4.0)
                .h(15.0)
                .min_w(15.0)
                .px(4.0)
                .radius(8.0)
                .center()
                .fill(th::accent())
                .border(2.0, th::bg())
                .inert()
                .child(text(n.to_string()).font(TextStyleTiny::S).color(th::white())),
        );
    }
    b
}

struct TextStyleTiny;
impl TextStyleTiny {
    const S: rune::TextStyle = rune::TextStyle::new(9.5, 700.0);
}

fn search_box(s: &State) -> El {
    let has = !s.search.text.is_empty();
    row()
        .key("search")
        .w(230.0)
        .shrink()
        .min_w(120.0)
        .h(30.0)
        .pl(9.0)
        .pr(4.0)
        .gap(7.0)
        .radius(8.0)
        .items_center()
        .fill(th::button_bg())
        .border(1.0, if s.focused == Some(Field::Search) { th::accent() } else { Color::TRANSPARENT })
        .child(icon(&ic::SEARCH, 13.0).color(th::muted()))
        .child(
            text_input(&s.search, th::BODY)
                .key("search-field")
                .label("Search")
                .single_line()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .color(th::text())
                .placeholder("Search names, #tags, type:…", th::faint())
                .on_edit(|s: &mut State| &mut s.search)
                .on_input_change(|s: &mut State, _| s.filters.query = s.search.text.clone())
                .on_focus_change(|s: &mut State, f, _| {
                    if f {
                        s.focused = Some(Field::Search)
                    } else {
                        if s.focused == Some(Field::Search) {
                            s.focused = None
                        }
                        if s.search.text.is_empty() {
                            s.search_open = false;
                        }
                    }
                })
                .on_escape(|s: &mut State, tx: &mut Tx| {
                    s.search.clear();
                    s.filters.query.clear();
                    s.search_open = false;
                    tx.focus("grid-scroll", false);
                })
                .on_submit(|_s: &mut State, tx: &mut Tx| tx.focus("grid-scroll", false)),
        )
        .children(has.then(|| {
            el().key("clear-search")
                .size(22.0, 22.0)
                .radius(11.0)
                .center()
                .cursor(Cursor::Pointer)
                .hover_fill(th::line_strong())
                .child(icon(&ic::CLOSE, 10.0).color(th::muted()))
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.search.clear();
                    s.filters.query.clear();
                    tx.focus("search-field", true);
                })
        }))
}

// Floating controls ------------------------------------------------------------------------------

/// Zoom, layout and sort, floating over the grid's bottom-right corner.
pub fn float_controls(s: &State) -> El {
    row()
        .key("float-ctl")
        .pin(None, None, Some(18.0), Some(18.0))
        .gap(8.0)
        .child(float_btn("fl-zoom", &ic::ZOOM, &crate::os::keys("Thumbnail size (Ctrl + wheel)"), s.popover == Some(Popover::Zoom), |s: &mut State, _| {
            s.popover = if s.popover == Some(Popover::Zoom) { None } else { Some(Popover::Zoom) };
        }))
        .child(float_btn(
            "fl-layout",
            match s.layout {
                Layout::Grid => &ic::GRID,
                Layout::Masonry => &ic::MASONRY,
                Layout::List => &ic::LIST,
                Layout::Justified => &ic::JUSTIFIED,
            },
            "View options",
            false,
            |s: &mut State, tx: &mut Tx| view_menu(s, tx),
        ))
        .child(float_btn("fl-sort", &ic::SORT, "Sort", false, |s: &mut State, tx: &mut Tx| sort_menu(s, tx)))
}

const MIN_T: f32 = 70.0;
const MAX_T: f32 = 520.0;

/// The thumbnail-size slider that opens over the zoom button.
pub fn zoom_popover(s: &State) -> El {
    let w = 180.0;
    let t = ((s.thumb - MIN_T) / (MAX_T - MIN_T)).clamp(0.0, 1.0);
    let step = |key: &str, g: &'static rune::Icon, f: f32| {
        el().key(key.to_string())
            .size(24.0, 24.0)
            .radius(6.0)
            .center()
            .cursor(Cursor::Pointer)
            .hover_fill(th::line_strong())
            .child(icon(g, 12.0).color(th::muted()))
            .on_press(move |s: &mut State| {
                s.thumb = (s.thumb * f).clamp(MIN_T, MAX_T);
                s.save_settings();
            })
    };
    row()
        .key("zoom-pop")
        .h(44.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(12.0)
        .fill(Color::srgba(0x2a2a2af2))
        .backdrop_blur(20.0)
        .border(1.0, Color::srgba(0xffffff14))
        .shadow(8.0, 28.0, Color::srgba(0x00000099))
        .anchored("fl-zoom", Side::Top, Align::End, 8.0)
        .on_escape(|s: &mut State, _| s.popover = None)
        .modal(true, |s: &mut State| s.popover = None)
        .child(step("zoom-out", &ic::G_X, 1.0 / 1.2).child(el()))
        .child(
            el().key("size-slider")
                .w(w)
                .h(28.0)
                .items_center()
                .role("slider")
                .label("Thumbnail size")
                .cursor(Cursor::Pointer)
                .child(el().w_full().h(4.0).radius(2.0).fill(th::line_strong()).child(el().w(w * t).h(4.0).radius(2.0).fill(th::white())))
                .child(el().absolute(w * t - 8.0, 6.0).size(16.0, 16.0).radius(8.0).fill(th::white()).shadow(1.0, 4.0, Color::srgba(0x00000080)))
                .on_drag(move |s: &mut State, d, _| {
                    let f = (d.x / d.w.max(1.0)).clamp(0.0, 1.0);
                    s.thumb = MIN_T + f * (MAX_T - MIN_T);
                    if d.phase == Phase::Up {
                        s.save_settings();
                    }
                }),
        )
        .child(step("zoom-in", &ic::PLUS, 1.2))
}

fn view_menu(s: &mut State, tx: &mut Tx) {
    let menu = PopupMenu::new()
        .item(PopupItem::new("justified", "Grid").checked(s.layout == Layout::Justified))
        .item(PopupItem::new("masonry", "Masonry").checked(s.layout == Layout::Masonry))
        .item(PopupItem::new("grid", "Tiles").checked(s.layout == Layout::Grid))
        .item(PopupItem::new("list", "List").checked(s.layout == Layout::List))
        .separator()
        .item(PopupItem::new("names", "Show names").checked(s.settings.show_names))
        .separator()
        .item(PopupItem::new("small", "Small thumbnails"))
        .item(PopupItem::new("medium", "Medium thumbnails"))
        .item(PopupItem::new("large", "Large thumbnails"));
    tx.popup_menu(menu, "fl-layout", |s: &mut State, pick, _| {
        match pick {
            Some("justified") => s.layout = Layout::Justified,
            Some("grid") => s.layout = Layout::Grid,
            Some("masonry") => s.layout = Layout::Masonry,
            Some("list") => s.layout = Layout::List,
            Some("names") => s.settings.show_names = !s.settings.show_names,
            Some("small") => s.thumb = 90.0,
            Some("medium") => s.thumb = 140.0,
            Some("large") => s.thumb = 240.0,
            _ => return,
        }
        s.save_settings();
    });
}

fn sort_menu(s: &mut State, tx: &mut Tx) {
    let mut menu = PopupMenu::new();
    for k in SortKey::ALL {
        let label = if k == SortKey::Random { "Shuffle" } else { k.label() };
        menu = menu.item(PopupItem::new(k.id(), label).checked(s.sort.key == k));
    }
    menu = menu
        .separator()
        .item(PopupItem::new("desc", "Descending").checked(s.sort.desc).enabled(s.sort.key != SortKey::Random))
        .item(PopupItem::new("asc", "Ascending").checked(!s.sort.desc).enabled(s.sort.key != SortKey::Random));
    tx.popup_menu(menu, "fl-sort", |s: &mut State, pick, _| {
        match pick {
            Some("desc") => s.sort.desc = true,
            Some("asc") => s.sort.desc = false,
            Some(id) => {
                if let Some(k) = SortKey::from_id(id) {
                    if k == SortKey::Random {
                        s.sort.seed = s.sort.seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    }
                    s.sort.key = k;
                }
            }
            None => return,
        }
        s.save_settings();
    });
}

// The filter bar ---------------------------------------------------------------------------------

fn flt(key: &str, label: String, on: bool, ic: Option<&'static rune::Icon>, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .key(key.to_string())
        .h(28.0)
        .pl(11.0)
        .pr(9.0)
        .gap(6.0)
        .radius(9.0)
        .items_center()
        .role("button")
        .label(label.clone())
        .cursor(Cursor::Pointer)
        .fill(if on { th::white() } else { th::button_bg() })
        .hover_brightness(if on { 0.94 } else { 1.18 })
        .press_scale(0.97)
        .children(ic.map(|i| icon(i, 12.0).color(if on { th::black() } else { th::muted() })))
        .child(text(label).font(th::SMALL_M).color(if on { th::black() } else { th::text() }))
        .child(icon(&ic::CHEVRON_DOWN, 9.0).color(if on { th::black() } else { th::muted() }))
        .on_press(f)
}

pub fn filter_bar(s: &State) -> El {
    let f = &s.filters;
    let color_label = f.color.clone().map(|c| c.to_uppercase()).unwrap_or_else(|| "Color".into());
    let mut color_pill = flt("flt-color", color_label, f.color.is_some(), None, |s: &mut State, _| {
        s.popover = if s.popover == Some(Popover::Color) { None } else { Some(Popover::Color) };
    });
    if let Some(c) = &f.color {
        color_pill = color_pill.child(el().absolute(9.0, 8.0).size(12.0, 12.0).radius(6.0).fill(th::hex_color(c)).border(1.0, Color::srgba(0x0000002e)));
        color_pill = color_pill.pl(27.0);
    }
    let tags_label = match f.tags.len() {
        0 => "Tags".to_string(),
        1 => format!("#{}", f.tags[0]),
        n => format!("{n} tags"),
    };
    let rating_label = if f.min_rating > 0 { format!("{}+ stars", f.min_rating) } else { "Rating".into() };
    let type_label = if f.kinds.is_empty() && f.exts.is_empty() {
        "Type".to_string()
    } else {
        f.kinds.iter().map(|k| k.label().to_string()).chain(f.exts.iter().map(|e| e.to_uppercase())).collect::<Vec<_>>().join(", ")
    };
    let mut bar = row()
        .key("filter-bar")
        .w_full()
        .h(40.0)
        .px(18.0)
        .pb(6.0)
        .gap(6.0)
        .items_center()
        .child(color_pill)
        .child(flt("flt-tags", tags_label, !f.tags.is_empty(), Some(&ic::TAG), |s: &mut State, tx: &mut Tx| tags_menu(s, tx)))
        .child(flt(
            "flt-shape",
            f.shape.map(|x| x.label().to_string()).unwrap_or_else(|| "Shape".into()),
            f.shape.is_some(),
            None,
            |s: &mut State, tx: &mut Tx| shape_menu(s, tx),
        ))
        .child(flt("flt-rating", rating_label, f.min_rating > 0, Some(&ic::STAR), |s: &mut State, tx: &mut Tx| rating_menu(s, tx)))
        .child(flt("flt-type", type_label, !f.kinds.is_empty() || !f.exts.is_empty(), None, |s: &mut State, tx: &mut Tx| type_menu(s, tx)))
        .child(flt(
            "flt-date",
            f.date.map(|d| d.label().to_string()).unwrap_or_else(|| "Date added".into()),
            f.date.is_some(),
            Some(&ic::CLOCK),
            |s: &mut State, tx: &mut Tx| date_menu(s, tx),
        ))
        .child(toggle_chip("flt-notes", "Has notes", f.has_notes, |s| s.filters.has_notes = !s.filters.has_notes))
        .child(toggle_chip("flt-url", "Has URL", f.has_url, |s| s.filters.has_url = !s.filters.has_url));
    if f.active() > 0 {
        bar = bar.child(el().grow(1.0)).child(
            text("Clear")
                .key("flt-clear")
                .font(th::SMALL_M)
                .color(th::muted())
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State| {
                    s.filters.clear_bar();
                    s.popover = None;
                }),
        );
    }
    bar
}

fn toggle_chip(key: &str, label: &str, on: bool, f: impl Fn(&mut State) + 'static) -> El {
    el().key(key.to_string())
        .h(28.0)
        .px(11.0)
        .radius(9.0)
        .center()
        .role("switch")
        .label(label.to_string())
        .checked(on)
        .cursor(Cursor::Pointer)
        .fill(if on { th::white() } else { th::button_bg() })
        .hover_brightness(if on { 0.94 } else { 1.18 })
        .press_scale(0.97)
        .child(text(label.to_string()).font(th::SMALL_M).color(if on { th::black() } else { th::text() }))
        .on_press(move |s: &mut State| f(s))
}

fn tags_menu(s: &mut State, tx: &mut Tx) {
    let tags = s.store.lock().tag_counts();
    let mut menu = PopupMenu::new();
    if tags.is_empty() {
        menu = menu.item(PopupItem::new("none", "No tags yet").enabled(false));
    }
    for (t, n) in tags.iter().take(40) {
        menu = menu.item(PopupItem::new(format!("t:{t}"), format!("{t}  ({n})")).checked(s.filters.tags.contains(t)));
    }
    if !s.filters.tags.is_empty() {
        menu = menu.separator().item(PopupItem::new("clear", "Any tags"));
    }
    tx.popup_menu(menu, "flt-tags", |s: &mut State, pick, _| match pick {
        Some("clear") => s.filters.tags.clear(),
        Some(p) if p.starts_with("t:") => {
            let t = p[2..].to_string();
            if let Some(i) = s.filters.tags.iter().position(|x| *x == t) {
                s.filters.tags.remove(i);
            } else {
                s.filters.tags.push(t);
            }
        }
        _ => {}
    });
}

fn shape_menu(s: &mut State, tx: &mut Tx) {
    let mut menu = PopupMenu::new().item(PopupItem::new("any", "Any shape").checked(s.filters.shape.is_none())).separator();
    for sh in Shape::ALL {
        menu = menu.item(PopupItem::new(sh.label(), sh.label()).checked(s.filters.shape == Some(sh)));
    }
    tx.popup_menu(menu, "flt-shape", |s: &mut State, pick, _| {
        if let Some(p) = pick {
            s.filters.shape = Shape::ALL.into_iter().find(|x| x.label() == p);
        }
    });
}

fn rating_menu(s: &mut State, tx: &mut Tx) {
    let mut menu = PopupMenu::new().item(PopupItem::new("0", "Any rating").checked(s.filters.min_rating == 0)).separator();
    for n in 1..=5u8 {
        let stars = "\u{2605}".repeat(n as usize);
        let label = if n == 5 { stars } else { format!("{stars} and up") };
        menu = menu.item(PopupItem::new(n.to_string(), label).checked(s.filters.min_rating == n));
    }
    tx.popup_menu(menu, "flt-rating", |s: &mut State, pick, _| {
        if let Some(n) = pick.and_then(|p| p.parse().ok()) {
            s.filters.min_rating = n;
        }
    });
}

fn type_menu(s: &mut State, tx: &mut Tx) {
    let mut menu = PopupMenu::new();
    for k in Kind::ALL {
        menu = menu.item(PopupItem::new(format!("k:{}", k.label()), k.label()).checked(s.filters.kinds.contains(&k)));
    }
    let mut exts: Vec<(String, usize)> = {
        let lib = s.store.lock();
        let mut m = std::collections::HashMap::<String, usize>::new();
        for it in lib.data.items.iter().filter(|i| i.is_live() && !i.ext.is_empty()) {
            *m.entry(it.ext.clone()).or_default() += 1;
        }
        m.into_iter().collect()
    };
    exts.sort_by_key(|e| std::cmp::Reverse(e.1));
    if !exts.is_empty() {
        let mut fmt = PopupMenu::new();
        for (e, n) in exts.iter().take(24) {
            fmt = fmt.item(PopupItem::new(format!("e:{e}"), format!("{}  ({n})", e.to_uppercase())).checked(s.filters.exts.contains(e)));
        }
        menu = menu.separator().submenu("Format", fmt);
    }
    menu = menu.separator().item(PopupItem::new("clear", "Any type"));
    tx.popup_menu(menu, "flt-type", |s: &mut State, pick, _| match pick {
        Some("clear") => {
            s.filters.kinds.clear();
            s.filters.exts.clear();
        }
        Some(p) if p.starts_with("k:") => {
            if let Some(k) = Kind::ALL.into_iter().find(|k| k.label() == &p[2..]) {
                if let Some(i) = s.filters.kinds.iter().position(|x| *x == k) {
                    s.filters.kinds.remove(i);
                } else {
                    s.filters.kinds.push(k);
                }
            }
        }
        Some(p) if p.starts_with("e:") => {
            let e = p[2..].to_string();
            if let Some(i) = s.filters.exts.iter().position(|x| *x == e) {
                s.filters.exts.remove(i);
            } else {
                s.filters.exts.push(e);
            }
        }
        _ => {}
    });
}

fn date_menu(s: &mut State, tx: &mut Tx) {
    let mut menu = PopupMenu::new().item(PopupItem::new("any", "Any time").checked(s.filters.date.is_none())).separator();
    for d in DateRange::ALL {
        menu = menu.item(PopupItem::new(d.label(), d.label()).checked(s.filters.date == Some(d)));
    }
    tx.popup_menu(menu, "flt-date", |s: &mut State, pick, _| {
        if let Some(p) = pick {
            s.filters.date = DateRange::ALL.into_iter().find(|d| d.label() == p);
        }
    });
}

/// Colour swatches for the colour filter, shown under its pill.
pub fn color_popover(s: &State) -> El {
    const SWATCHES: [u32; 24] = [
        0xe53935, 0xf4511e, 0xfb8c00, 0xfdd835, 0xc0ca33, 0x7cb342, 0x43a047, 0x00897b, 0x00acc1, 0x039be5, 0x1e88e5, 0x3949ab,
        0x5e35b1, 0x8e24aa, 0xd81b60, 0xf06292, 0x8d6e63, 0x5d4037, 0xffffff, 0xbdbdbd, 0x757575, 0x424242, 0x212121, 0x000000,
    ];
    let mut grid = col().gap(6.0);
    for chunk in SWATCHES.chunks(8) {
        let mut r = row().gap(6.0);
        for &c in chunk {
            let hex = format!("#{c:06x}");
            let on = s.filters.color.as_deref() == Some(hex.as_str());
            let h2 = hex.clone();
            r = r.child(
                el().key(format!("sw-{hex}"))
                    .size(24.0, 24.0)
                    .radius(12.0)
                    .fill(Color::srgb(c))
                    .border(if on { 2.0 } else { 1.0 }, if on { th::white() } else { Color::srgba(0xffffff22) })
                    .hover_scale(1.12)
                    .cursor(Cursor::Pointer)
                    .role("button")
                    .label(hex.clone())
                    .on_press(move |s: &mut State| {
                        s.filters.color = Some(h2.clone());
                        s.popover = None;
                    }),
            );
        }
        grid = grid.child(r);
    }
    let sel_palette: Vec<String> = s.first_selected_item().map(|it| it.palette.iter().map(|p| p.hex.clone()).collect()).unwrap_or_default();
    let mut c = col()
        .key("color-pop")
        .w(246.0)
        .padding(12.0)
        .gap(10.0)
        .radius(12.0)
        .fill(th::raised())
        .border(1.0, Color::srgba(0xffffff14))
        .shadow(10.0, 32.0, Color::srgba(0x00000099))
        .anchored("flt-color", rune::Side::Bottom, rune::Align::Start, 6.0)
        .modal(true, |s: &mut State| s.popover = None)
        .on_escape(|s: &mut State, _| s.popover = None)
        .child(text("Find by color").font(th::SMALL_M).color(th::text()))
        .child(grid);
    if !sel_palette.is_empty() {
        let mut r = row().gap(6.0);
        for hex in sel_palette {
            let h2 = hex.clone();
            r = r.child(
                el().key(format!("selsw-{hex}"))
                    .size(24.0, 24.0)
                    .radius(6.0)
                    .fill(th::hex_color(&hex))
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State| {
                        s.filters.color = Some(h2.clone());
                        s.popover = None;
                    }),
            );
        }
        c = c.child(text("From the selected item").font(th::TINY).color(th::muted())).child(r);
    }
    c.child(
        row()
            .gap(6.0)
            .child(super::widgets::field("hex-field", &s.hex, "#hex, e.g. #2687ff", |s: &mut State| &mut s.hex).on_submit(
                |s: &mut State, _| {
                    let h = s.hex.text.trim().to_string();
                    if crate::media::parse_hex(&h).is_some() {
                        s.filters.color = Some(if h.starts_with('#') { h } else { format!("#{h}") });
                        s.popover = None;
                    }
                },
            ))
            .child(super::widgets::button("color-any", "Any", false, |s: &mut State, _| {
                s.filters.color = None;
                s.popover = None;
            })),
    )
}
