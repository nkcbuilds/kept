//! Building blocks shared by the panes, in the reference's language: filled square buttons,
//! white for "on", pill segments, quiet fields and colour-tile collection icons.

use rune::{Color, Cursor, El, Icon, TextEdit, Tx, el, icon, row, text, text_input};

use super::State;
use super::icons as ic;
use super::theme as th;

/// A filled square toolbar button: grey at rest, white with a dark glyph when `active`.
pub fn tool_btn(key: &str, glyph: &'static Icon, tip: &str, active: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    el().key(key.to_string())
        .size(30.0, 30.0)
        .radius(8.0)
        .center()
        .role("button")
        .label(tip.to_string())
        .focusable(true)
        .cursor(Cursor::Pointer)
        .fill(if active { th::white() } else { th::button_bg() })
        .hover_brightness(if active { 0.94 } else { 1.18 })
        .press_scale(0.94)
        .help(tip.to_string())
        .child(icon(glyph, 15.0).color(if active { th::black() } else { th::text() }))
        .on_press(f)
}

/// A ghost icon button, for headers, rows and dialogs.
pub fn icon_btn(key: &str, glyph: &'static Icon, tip: &str, active: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    el().key(key.to_string())
        .size(28.0, 28.0)
        .radius(7.0)
        .center()
        .role("button")
        .label(tip.to_string())
        .focusable(true)
        .cursor(Cursor::Pointer)
        .fill(if active { th::active() } else { Color::TRANSPARENT })
        .hover_fill(th::field())
        .press_scale(0.94)
        .help(tip.to_string())
        .child(icon(glyph, 15.0).color(if active { th::text() } else { th::muted() }))
        .on_press(f)
}

/// A small icon button for section headers.
pub fn mini_btn(key: &str, glyph: &'static Icon, tip: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    el().key(key.to_string())
        .size(22.0, 22.0)
        .radius(6.0)
        .center()
        .role("button")
        .label(tip.to_string())
        .cursor(Cursor::Pointer)
        .hover_fill(th::field())
        .help(tip.to_string())
        .child(icon(glyph, 12.0).color(th::label()))
        .on_press(f)
}

/// A floating control over the grid, as the zoom, layout and sort buttons in the corner.
pub fn float_btn(key: &str, glyph: &'static Icon, tip: &str, active: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    el().key(key.to_string())
        .size(34.0, 34.0)
        .radius(10.0)
        .center()
        .role("button")
        .label(tip.to_string())
        .focusable(true)
        .cursor(Cursor::Pointer)
        .fill(if active { th::white() } else { Color::srgba(0x333333e6) })
        .backdrop_blur(18.0)
        .border(1.0, Color::srgba(0xffffff14))
        .shadow(4.0, 16.0, Color::srgba(0x00000080))
        .hover_brightness(if active { 0.94 } else { 1.2 })
        .press_scale(0.93)
        .help(tip.to_string())
        .child(icon(glyph, 16.0).color(if active { th::black() } else { th::text() }))
        .on_press(f)
}

/// One option of a pill toggle, as Grid / Infinity in the toolbar.
pub fn segment(key: &str, label: &str, on: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    el().key(key.to_string())
        .h(30.0)
        .px(14.0)
        .radius(9.0)
        .center()
        .role("tab")
        .label(label.to_string())
        .focusable(true)
        .cursor(Cursor::Pointer)
        .fill(if on { th::white() } else { th::button_bg() })
        .shadow(if on { 1.0 } else { 0.0 }, if on { 3.0 } else { 0.0 }, Color::srgba(0x00000059))
        .hover_brightness(if on { 1.0 } else { 1.18 })
        .press_scale(0.96)
        .child(text(label.to_string()).font(th::SMALL_M.lh(16.0)).color(if on { th::black() } else { th::text() }))
        .on_press(f)
}

/// A text button: `primary` is the white pill used for the main action.
pub fn button(key: &str, label: &str, primary: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    el().key(key.to_string())
        .h(32.0)
        .px(15.0)
        .radius(9.0)
        .center()
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .cursor(Cursor::Pointer)
        .fill(if primary { th::white() } else { th::button_bg() })
        .hover_brightness(if primary { 0.92 } else { 1.18 })
        .press_scale(0.96)
        .child(text(label.to_string()).font(th::SMALL_M).color(if primary { th::black() } else { th::text() }))
        .on_press(f)
}

pub fn danger_button(key: &str, label: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    el().key(key.to_string())
        .h(32.0)
        .px(15.0)
        .radius(9.0)
        .center()
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .cursor(Cursor::Pointer)
        .fill(th::danger())
        .hover_brightness(1.1)
        .press_scale(0.96)
        .child(text(label.to_string()).font(th::SMALL_M).color(th::white()))
        .on_press(f)
}

/// A one-line text field with a placeholder.
pub fn field(key: &str, edit: &TextEdit, placeholder: &str, lens: impl for<'a> Fn(&'a mut State) -> &'a mut TextEdit + 'static) -> El {
    text_input(edit, th::BODY)
        .key(key.to_string())
        .single_line()
        .label(if placeholder.is_empty() { key.to_string() } else { placeholder.to_string() })
        .w_full()
        .py(7.0)
        .px(10.0)
        .radius(8.0)
        .fill(th::field())
        .border(1.0, Color::TRANSPARENT)
        .hover_border(th::line_strong())
        .focus_border(th::accent())
        .color(th::text())
        .placeholder(placeholder.to_string(), th::faint())
        .on_edit(lens)
}

/// A multi-line field that grows with its text.
pub fn area(key: &str, edit: &TextEdit, placeholder: &str, min_h: f32, lens: impl for<'a> Fn(&'a mut State) -> &'a mut TextEdit + 'static) -> El {
    text_input(edit, th::BODY.lh(19.0))
        .key(key.to_string())
        .label(if placeholder.is_empty() { key.to_string() } else { placeholder.to_string() })
        .w_full()
        .min_h(min_h)
        .px(10.0)
        .py(8.0)
        .radius(8.0)
        .fill(th::field())
        .border(1.0, Color::TRANSPARENT)
        .hover_border(th::line_strong())
        .focus_border(th::accent())
        .color(th::text())
        .placeholder(placeholder.to_string(), th::faint())
        .return_inserts_newline(true)
        .on_edit(lens)
}

/// The small uppercase label over a block, as LIBRARY or ITEMS in the inspector.
pub fn section_label(t: &str) -> El {
    text(t.to_uppercase()).font(th::LABEL.tracking(0.7)).color(th::label())
}

/// The count at the end of a sidebar row: grey text, or a blue pill on the selected row.
pub fn count(n: usize, selected: bool) -> El {
    if selected {
        el().h(19.0)
            .min_w(24.0)
            .px(7.0)
            .radius(10.0)
            .center()
            .fill(th::accent())
            .child(text(n.to_string()).font(th::SMALL_M.features("'tnum' 1")).color(th::white()))
    } else {
        text(n.to_string()).font(th::SMALL.features("'tnum' 1")).color(th::muted())
    }
}

/// The rounded-square colour tile a collection wears, with a white glyph and a soft sheen.
pub fn collection_icon(rgb: u32, glyph: &'static Icon, size: f32) -> El {
    el().size(size, size)
        .radius(size * 0.28)
        .center()
        .gradient(th::shade(rgb, 0.18), th::shade(rgb, -0.12))
        .border(1.0, Color::srgba(0xffffff1f))
        .child(icon(glyph, size * 0.56).color(th::white()))
}

/// The colour and glyph a collection shows: its own, or ones picked from its place and id.
pub fn collection_look(f: &crate::model::Folder, order: usize) -> (u32, &'static Icon) {
    let rgb = th::parse_hex(&f.color).unwrap_or(th::COLLECTION_COLORS[order % th::COLLECTION_COLORS.len()]);
    let id = crate::library::folder_glyph(f);
    let g = ic::COLLECTION_GLYPHS.iter().find(|(k, _)| *k == id).map(|(_, g)| *g).unwrap_or(&ic::STAR_FILLED);
    (rgb, g)
}

/// Five stars; pressing the current rating clears it.
pub fn stars(key: &str, rating: u8, size: f32, set: impl Fn(&mut State, u8, &mut Tx) + Clone + 'static) -> El {
    let mut r = row().key(key.to_string()).gap(1.0).items_center();
    for n in 1..=5u8 {
        let on = n <= rating;
        let set = set.clone();
        r = r.child(
            el().key(format!("star-{n}"))
                .size(size + 6.0, size + 6.0)
                .center()
                .radius(5.0)
                .cursor(Cursor::Pointer)
                .role("button")
                .label(format!("{n} stars"))
                .hover_scale(1.15)
                .press_scale(0.9)
                .child(icon(if on { &ic::STAR_FILLED } else { &ic::STAR }, size).color(if on { th::star() } else { th::faint() }))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let v = if rating == n { 0 } else { n };
                    set(s, v, tx);
                }),
        );
    }
    r
}

/// What a chip's remove button does.
pub type OnRemove = Box<dyn Fn(&mut State, &mut Tx)>;

/// A tag chip with an optional remove button.
pub fn chip(key: &str, label: &str, on_remove: Option<OnRemove>) -> El {
    let removable = on_remove.is_some();
    let mut c = row()
        .key(key.to_string())
        .h(26.0)
        .pl(10.0)
        .pr(if removable { 4.0 } else { 10.0 })
        .gap(2.0)
        .radius(13.0)
        .items_center()
        .fill(th::field())
        .hover_group()
        .child(text(label.to_string()).font(th::SMALL).color(th::text()));
    if let Some(f) = on_remove {
        c = c.child(
            el().key("x")
                .size(18.0, 18.0)
                .radius(9.0)
                .center()
                .cursor(Cursor::Pointer)
                .hover_fill(th::button_bg())
                .group_opacity(0.45, 1.0)
                .role("button")
                .label(format!("Remove {label}"))
                .child(icon(&ic::CLOSE, 9.0).color(th::text()))
                .on_press(move |s: &mut State, tx: &mut Tx| f(s, tx)),
        );
    }
    c
}

/// A label and value row in the inspector's properties.
pub fn prop(k: &str, v: String) -> El {
    row()
        .key(format!("prop-{k}"))
        .w_full()
        .gap(10.0)
        .items_center()
        .child(text(k.to_uppercase()).font(th::LABEL.tracking(0.7)).color(th::label()).w(84.0))
        .child(text(v).font(th::SMALL).color(th::text()).grow(1.0).shrink().selectable(true).truncate_middle())
}

/// A thin full-width divider.
pub fn divider() -> El {
    el().w_full().h(1.0).fill(th::line())
}
