//! Kept's icon set: bold, mostly filled glyphs on a 24-point grid, drawn by Rune from SVG in
//! the element's colour. Drawn for Kept.

use rune::Icon;

/// A filled glyph.
macro_rules! solid {
    ($name:ident, $id:literal, $body:literal) => {
        pub static $name: Icon = Icon {
            name: $id,
            view: 24.0,
            body: concat!(r#"<g fill="currentColor" stroke="none">"#, $body, "</g>"),
        };
    };
}

/// A stroked glyph with a heavy, rounded line.
macro_rules! line {
    ($name:ident, $id:literal, $w:literal, $body:literal) => {
        pub static $name: Icon = Icon {
            name: $id,
            view: 24.0,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width=""#,
                $w,
                r#"" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</g>"
            ),
        };
    };
}

// Navigation.
solid!(ALL, "all", r#"<rect x="2" y="2" width="14.5" height="14.5" rx="3.6" fill-opacity=".42"/><rect x="7.5" y="7.5" width="14.5" height="14.5" rx="3.6"/>"#);
solid!(INBOX, "inbox", r#"<path d="M12 2.2c.7 0 1.25.55 1.25 1.25v7.2l2.2-2.2a1.25 1.25 0 0 1 1.77 1.77l-4.34 4.34a1.25 1.25 0 0 1-1.76 0L6.78 10.2a1.25 1.25 0 0 1 1.77-1.77l2.2 2.2v-7.2c0-.7.55-1.25 1.25-1.25Z"/><path d="M2.5 15.1c0-.7.55-1.25 1.25-1.25h3.1c.5 0 .95.3 1.15.75l.55 1.25c.2.45.65.75 1.15.75h4.6c.5 0 .95-.3 1.15-.75l.55-1.25c.2-.45.65-.75 1.15-.75h3.1c.7 0 1.25.55 1.25 1.25v3.9a2.8 2.8 0 0 1-2.8 2.8H5.3a2.8 2.8 0 0 1-2.8-2.8Z"/>"#);
solid!(HEART_FILLED, "heart-filled", r#"<path d="M12 21.3c-.32 0-.63-.1-.88-.3C6.2 17.15 2.3 13.7 2.3 9.05 2.3 5.88 4.75 3.4 7.8 3.4c1.75 0 3.25.82 4.2 2.15.95-1.33 2.45-2.15 4.2-2.15 3.05 0 5.5 2.48 5.5 5.65 0 4.65-3.9 8.1-8.82 11.95-.25.2-.56.3-.88.3Z"/>"#);
line!(HEART, "heart", "2", r#"<path d="M12 20.3C7.1 16.45 3.3 13.3 3.3 9.05 3.3 6.4 5.3 4.4 7.8 4.4c1.75 0 3.3 1 4.2 2.6.9-1.6 2.45-2.6 4.2-2.6 2.5 0 4.5 2 4.5 4.65 0 4.25-3.8 7.4-8.7 11.25Z"/>"#);
solid!(TRASH, "trash", r#"<path d="M9.6 2.3h4.8c.9 0 1.6.7 1.6 1.6v.6h4.1a1.1 1.1 0 1 1 0 2.2H3.9a1.1 1.1 0 1 1 0-2.2H8v-.6c0-.9.7-1.6 1.6-1.6Z"/><path d="M5.1 8h13.8l-.95 11.4a2.3 2.3 0 0 1-2.3 2.1H8.35a2.3 2.3 0 0 1-2.3-2.1Z"/>"#);
solid!(TAG, "tag", r#"<path fill-rule="evenodd" d="M11.3 2.4H5.2a2.8 2.8 0 0 0-2.8 2.8v6.1c0 .74.3 1.45.82 1.98l8.2 8.2a2.8 2.8 0 0 0 3.96 0l6.1-6.1a2.8 2.8 0 0 0 0-3.96l-8.2-8.2a2.8 2.8 0 0 0-1.98-.82ZM7.6 9.4a1.8 1.8 0 1 0 0-3.6 1.8 1.8 0 0 0 0 3.6Z"/>"#);
solid!(SEARCH_SMART, "search-smart", r#"<path fill-rule="evenodd" d="M10.4 2.2a8.2 8.2 0 0 1 6.55 13.13l4.36 4.36a1.15 1.15 0 0 1-1.63 1.62l-4.36-4.35A8.2 8.2 0 1 1 10.4 2.2Zm0 2.3a5.9 5.9 0 1 0 0 11.8 5.9 5.9 0 0 0 0-11.8Z"/>"#);

// Toolbar.
line!(SEARCH, "search", "2.4", r#"<circle cx="10.6" cy="10.6" r="6.6"/><path d="m15.6 15.6 4.9 4.9"/>"#);
solid!(FILTER, "filter", r#"<path d="M4.1 4h15.8c.95 0 1.45 1.1.83 1.82L14.6 13v5.55c0 .4-.22.76-.57.94l-2.6 1.3a1.05 1.05 0 0 1-1.52-.94V13L3.27 5.82C2.65 5.1 3.15 4 4.1 4Z"/>"#);
line!(PLUS, "plus", "2.3", r#"<path d="M12 4.8v14.4M4.8 12h14.4"/>"#);
solid!(SIDEBAR, "sidebar", r#"<path fill-rule="evenodd" d="M6.3 3.5h11.4a3.8 3.8 0 0 1 3.8 3.8v9.4a3.8 3.8 0 0 1-3.8 3.8H6.3a3.8 3.8 0 0 1-3.8-3.8V7.3a3.8 3.8 0 0 1 3.8-3.8Zm3.5 2.2v12.6h7.9a1.6 1.6 0 0 0 1.6-1.6V7.3a1.6 1.6 0 0 0-1.6-1.6Z"/>"#);
solid!(INSPECTOR, "inspector", r#"<path fill-rule="evenodd" d="M6.3 3.5h11.4a3.8 3.8 0 0 1 3.8 3.8v9.4a3.8 3.8 0 0 1-3.8 3.8H6.3a3.8 3.8 0 0 1-3.8-3.8V7.3a3.8 3.8 0 0 1 3.8-3.8Zm0 2.2a1.6 1.6 0 0 0-1.6 1.6v9.4c0 .88.72 1.6 1.6 1.6h6.9V5.7Z"/>"#);
line!(ZOOM, "zoom", "2.3", r#"<circle cx="10.4" cy="10.4" r="6.7"/><path d="m15.5 15.5 5 5M10.4 7.6v5.6M7.6 10.4h5.6"/>"#);
solid!(GRID, "grid", r#"<rect x="3" y="4" width="8.2" height="7" rx="2.2"/><rect x="12.8" y="4" width="8.2" height="7" rx="2.2"/><rect x="3" y="13" width="8.2" height="7" rx="2.2" fill-opacity=".6"/><rect x="12.8" y="13" width="8.2" height="7" rx="2.2" fill-opacity=".6"/>"#);
solid!(JUSTIFIED, "justified", r#"<rect x="3" y="4" width="11" height="7" rx="2.2"/><rect x="15.6" y="4" width="5.4" height="7" rx="2.2"/><rect x="3" y="13" width="5.4" height="7" rx="2.2" fill-opacity=".6"/><rect x="10" y="13" width="11" height="7" rx="2.2" fill-opacity=".6"/>"#);
pub static SORT: Icon = Icon {
    name: "sort",
    view: 24.0,
    body: r#"<g fill="currentColor"><rect x="3" y="4.6" width="9.5" height="2.6" rx="1.3"/><rect x="3" y="10.7" width="6.8" height="2.6" rx="1.3" fill-opacity=".75"/><rect x="3" y="16.8" width="4.2" height="2.6" rx="1.3" fill-opacity=".5"/></g><g fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M17.2 4.4v15M13.8 16l3.4 3.4 3.4-3.4"/></g>"#,
};

// Kinds.
line!(LINK, "link", "2.3", r#"<path d="M10.2 13.8a4.4 4.4 0 0 0 6.2 0l3-3a4.4 4.4 0 0 0-6.2-6.2l-1.3 1.3"/><path d="M13.8 10.2a4.4 4.4 0 0 0-6.2 0l-3 3a4.4 4.4 0 0 0 6.2 6.2l1.3-1.3"/>"#);
solid!(NOTE, "note", r#"<path fill-rule="evenodd" d="M6.8 2.3h6.3c.62 0 1.2.25 1.63.68l4.3 4.3c.43.43.67 1.01.67 1.62V19a2.7 2.7 0 0 1-2.7 2.7H6.8A2.7 2.7 0 0 1 4.1 19V5a2.7 2.7 0 0 1 2.7-2.7Zm1.3 10.1a.9.9 0 0 0 0 1.8h7.8a.9.9 0 0 0 0-1.8Zm0 3.6a.9.9 0 0 0 0 1.8h5.2a.9.9 0 0 0 0-1.8Z"/>"#);
solid!(FILE, "file", r#"<path d="M6.8 2.3h6.3c.62 0 1.2.25 1.63.68l4.3 4.3c.43.43.67 1.01.67 1.62V19a2.7 2.7 0 0 1-2.7 2.7H6.8A2.7 2.7 0 0 1 4.1 19V5a2.7 2.7 0 0 1 2.7-2.7Z"/>"#);
solid!(IMAGE, "image", r#"<path fill-rule="evenodd" d="M5.8 3h12.4A2.8 2.8 0 0 1 21 5.8v12.4a2.8 2.8 0 0 1-2.8 2.8H5.8A2.8 2.8 0 0 1 3 18.2V5.8A2.8 2.8 0 0 1 5.8 3Zm3 3.6a2 2 0 1 0 0 4 2 2 0 0 0 0-4Zm9.9 11.9-4.6-6.1a.9.9 0 0 0-1.42-.02l-3.35 4.2-1.6-1.75a.9.9 0 0 0-1.33.01L5.3 18.5Z"/>"#);
solid!(FILM, "film", r#"<path fill-rule="evenodd" d="M5.8 3h12.4A2.8 2.8 0 0 1 21 5.8v12.4a2.8 2.8 0 0 1-2.8 2.8H5.8A2.8 2.8 0 0 1 3 18.2V5.8A2.8 2.8 0 0 1 5.8 3Zm4 5.4v7.2c0 .6.65.97 1.17.67l5.9-3.6a.78.78 0 0 0 0-1.34l-5.9-3.6a.78.78 0 0 0-1.17.67Z"/>"#);
solid!(PAUSE, "pause", r#"<rect x="6" y="4.5" width="4.4" height="15" rx="1.4"/><rect x="13.6" y="4.5" width="4.4" height="15" rx="1.4"/>"#);
solid!(PLAY, "play", r#"<path d="M7.2 4.6v14.8c0 1 1.08 1.6 1.93 1.08l11.9-7.4a1.27 1.27 0 0 0 0-2.16l-11.9-7.4A1.27 1.27 0 0 0 7.2 4.6Z"/>"#);

/// A speaker with its sound on, and with it off.
pub static SOUND: Icon = Icon {
    name: "sound",
    view: 24.0,
    body: concat!(
        r#"<path fill="currentColor" d="M3.5 9.4h3.1l4.6-3.9c.6-.5 1.55-.08 1.55.72v11.56c0 .8-.95 1.22-1.55.72l-4.6-3.9H3.5A1 1 0 0 1 2.5 13.6v-3.2a1 1 0 0 1 1-1Z"/>"#,
        r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M16 9.2a4 4 0 0 1 0 5.6"/><path d="M18.8 6.6a7.6 7.6 0 0 1 0 10.8"/></g>"#
    ),
};
pub static MUTED: Icon = Icon {
    name: "muted",
    view: 24.0,
    body: concat!(
        r#"<path fill="currentColor" d="M3.5 9.4h3.1l4.6-3.9c.6-.5 1.55-.08 1.55.72v11.56c0 .8-.95 1.22-1.55.72l-4.6-3.9H3.5A1 1 0 0 1 2.5 13.6v-3.2a1 1 0 0 1 1-1Z"/>"#,
        r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="m16.2 9.4 5 5.2"/><path d="m21.2 9.4-5 5.2"/></g>"#
    ),
};
solid!(AUDIO, "audio", r#"<path d="M11 4.6a1 1 0 0 1 2 0v14.8a1 1 0 0 1-2 0Z"/><path d="M6.6 8.2a1 1 0 0 1 2 0v7.6a1 1 0 0 1-2 0Z" fill-opacity=".8"/><path d="M15.4 7a1 1 0 0 1 2 0v10a1 1 0 0 1-2 0Z" fill-opacity=".8"/><path d="M2.2 10.6a1 1 0 0 1 2 0v2.8a1 1 0 0 1-2 0Z" fill-opacity=".6"/><path d="M19.8 9.8a1 1 0 0 1 2 0v4.4a1 1 0 0 1-2 0Z" fill-opacity=".6"/>"#);
solid!(MASONRY, "masonry", r#"<rect x="3" y="3" width="8.2" height="10" rx="2.2"/><rect x="12.8" y="3" width="8.2" height="6" rx="2.2"/><rect x="3" y="14.6" width="8.2" height="6.4" rx="2.2" fill-opacity=".6"/><rect x="12.8" y="10.6" width="8.2" height="10.4" rx="2.2" fill-opacity=".6"/>"#);
solid!(LIST, "list", r#"<rect x="3" y="4" width="4.6" height="4.2" rx="1.4"/><rect x="9.4" y="5" width="11.6" height="2.2" rx="1.1"/><rect x="3" y="9.9" width="4.6" height="4.2" rx="1.4" fill-opacity=".8"/><rect x="9.4" y="10.9" width="11.6" height="2.2" rx="1.1" fill-opacity=".8"/><rect x="3" y="15.8" width="4.6" height="4.2" rx="1.4" fill-opacity=".6"/><rect x="9.4" y="16.8" width="11.6" height="2.2" rx="1.1" fill-opacity=".6"/>"#);
solid!(DUPLICATE, "duplicate", r#"<rect x="8" y="8" width="13.5" height="13.5" rx="3"/><rect x="2.5" y="2.5" width="13.5" height="13.5" rx="3" fill-opacity=".5"/>"#);
solid!(SIMILAR, "similar", r#"<circle cx="9" cy="12" r="6.6" fill-opacity=".55"/><circle cx="15" cy="12" r="6.6"/>"#);
solid!(COMMENT, "comment", r#"<path d="M6.2 3.5h11.6a3.7 3.7 0 0 1 3.7 3.7v7.1a3.7 3.7 0 0 1-3.7 3.7h-4.6l-4.3 3.3c-.66.5-1.6.03-1.6-.8v-2.5h-1.1a3.7 3.7 0 0 1-3.7-3.7V7.2a3.7 3.7 0 0 1 3.7-3.7Z"/>"#);

solid!(PLUGIN, "plugin", r#"<path d="M9 2.5a2.2 2.2 0 0 1 2.2 2.2v.8h3.3A2.5 2.5 0 0 1 17 8v3.3h.8a2.2 2.2 0 1 1 0 4.4H17V19a2.5 2.5 0 0 1-2.5 2.5h-3.3v-1a2.2 2.2 0 1 0-4.4 0v1H5.5A2.5 2.5 0 0 1 3 19v-3.3h1a2.2 2.2 0 1 0 0-4.4H3V8a2.5 2.5 0 0 1 2.5-2.5h1.3v-.8A2.2 2.2 0 0 1 9 2.5Z"/>"#);

// Rating.
line!(STAR, "star", "1.9", r#"<path d="m12 3.6 2.55 5.17 5.7.83-4.12 4.02.97 5.68L12 16.6l-5.1 2.7.97-5.68L3.75 9.6l5.7-.83Z"/>"#);
solid!(STAR_FILLED, "star-filled", r#"<path d="M12.9 2.9a1 1 0 0 0-1.8 0L8.75 7.7l-5.3.77a1 1 0 0 0-.55 1.7l3.83 3.74-.9 5.27a1 1 0 0 0 1.45 1.06L12 17.75l4.73 2.49a1 1 0 0 0 1.45-1.06l-.9-5.27 3.83-3.74a1 1 0 0 0-.55-1.7l-5.3-.77Z"/>"#);

// General.
line!(CHEVRON_RIGHT, "chevron-right", "2.3", r#"<path d="m9.5 5.5 6.5 6.5-6.5 6.5"/>"#);
line!(CHEVRON_DOWN, "chevron-down", "2.3", r#"<path d="m5.5 9.5 6.5 6.5 6.5-6.5"/>"#);
line!(CHEVRON_LEFT, "chevron-left", "2.3", r#"<path d="m14.5 5.5-6.5 6.5 6.5 6.5"/>"#);
line!(CHEVRON_UPDOWN, "chevron-updown", "2.3", r#"<path d="m7.5 9.5 4.5-4.5 4.5 4.5M7.5 14.5l4.5 4.5 4.5-4.5"/>"#);
line!(CLOSE, "close", "2.3", r#"<path d="M17.5 6.5l-11 11M6.5 6.5l11 11"/>"#);
line!(HASH, "hash", "2.1", r#"<path d="M5 9h14.5M4.5 15H19M10.2 3.8 8.3 20.2M15.7 3.8l-1.9 16.4"/>"#);
solid!(CLOCK, "clock", r#"<path fill-rule="evenodd" d="M12 2.3a9.7 9.7 0 1 1 0 19.4 9.7 9.7 0 0 1 0-19.4Zm0 4a1.1 1.1 0 0 0-1.1 1.1V12c0 .3.12.57.32.78l3 3a1.1 1.1 0 0 0 1.56-1.56L13.1 11.5V7.4A1.1 1.1 0 0 0 12 6.3Z"/>"#);
solid!(SETTINGS, "settings", r#"<path fill-rule="evenodd" d="M10.3 2.3h3.4l.55 2.6c.6.22 1.16.54 1.66.94l2.52-.84 1.7 2.94-1.98 1.76c.1.62.1 1.26 0 1.88l1.98 1.76-1.7 2.94-2.52-.84c-.5.4-1.06.72-1.66.94l-.55 2.6h-3.4l-.55-2.6a6.3 6.3 0 0 1-1.66-.94l-2.52.84-1.7-2.94 1.98-1.76a6 6 0 0 1 0-1.88L3.87 8.94l1.7-2.94 2.52.84c.5-.4 1.06-.72 1.66-.94ZM12 8.9a3.1 3.1 0 1 0 0 6.2 3.1 3.1 0 0 0 0-6.2Z"/>"#);
line!(EXTERNAL, "external", "2.2", r#"<path d="M14 4h6v6M10.5 13.5 20 4M18 14v3.5a2.5 2.5 0 0 1-2.5 2.5h-9A2.5 2.5 0 0 1 4 17.5v-9A2.5 2.5 0 0 1 6.5 6H10"/>"#);
solid!(COPY, "copy", r#"<rect x="8" y="8" width="13.5" height="13.5" rx="3"/><path d="M15.5 6.4V5.3a2.8 2.8 0 0 0-2.8-2.8H5.3a2.8 2.8 0 0 0-2.8 2.8v7.4a2.8 2.8 0 0 0 2.8 2.8h1.1V9.9a3.5 3.5 0 0 1 3.5-3.5Z" fill-opacity=".55"/>"#);
solid!(SPARKLE, "sparkle", r#"<path d="M10 2.5c.45 4.3 2.4 6.25 6.7 6.7-4.3.45-6.25 2.4-6.7 6.7-.45-4.3-2.4-6.25-6.7-6.7 4.3-.45 6.25-2.4 6.7-6.7Z"/><path d="M18.2 13.4c.24 2.3 1.2 3.26 3.5 3.5-2.3.24-3.26 1.2-3.5 3.5-.24-2.3-1.2-3.26-3.5-3.5 2.3-.24 3.26-1.2 3.5-3.5Z"/>"#);
solid!(BOT, "bot", r#"<path fill-rule="evenodd" d="M12 2a1.3 1.3 0 0 1 .65 2.43V6.5h3.85A3.5 3.5 0 0 1 20 10v7.5a3.5 3.5 0 0 1-3.5 3.5h-9A3.5 3.5 0 0 1 4 17.5V10a3.5 3.5 0 0 1 3.5-3.5h3.85V4.43A1.3 1.3 0 0 1 12 2ZM9 11.6a1.4 1.4 0 1 0 0 2.8 1.4 1.4 0 0 0 0-2.8Zm6 0a1.4 1.4 0 1 0 0 2.8 1.4 1.4 0 0 0 0-2.8Z"/><rect x="1" y="12" width="2.2" height="4" rx="1.1"/><rect x="20.8" y="12" width="2.2" height="4" rx="1.1"/>"#);
line!(UPLOAD, "upload", "2.3", r#"<path d="M12 15V3.8M7.5 8.3 12 3.8l4.5 4.5M4 14.5v3a2.5 2.5 0 0 0 2.5 2.5h11a2.5 2.5 0 0 0 2.5-2.5v-3"/>"#);
solid!(EYE, "eye", r#"<path fill-rule="evenodd" d="M12 5c4.6 0 8.2 3.2 9.7 6.3.2.45.2.95 0 1.4C20.2 15.8 16.6 19 12 19s-8.2-3.2-9.7-6.3a1.6 1.6 0 0 1 0-1.4C3.8 8.2 7.4 5 12 5Zm0 3.6a3.4 3.4 0 1 0 0 6.8 3.4 3.4 0 0 0 0-6.8Z"/>"#);

// Collection glyphs, white on the collection's colour.
line!(G_ARROW, "g-arrow", "2.8", r#"<path d="M5 12h13.5M13 6.5l5.5 5.5-5.5 5.5"/>"#);
line!(G_UP, "g-up", "2.8", r#"<path d="M12 19V5.5M6.5 11 12 5.5l5.5 5.5"/>"#);
line!(G_COMMAND, "g-command", "2.3", r#"<path d="M9 9V6.5A2.5 2.5 0 1 0 6.5 9H17.5A2.5 2.5 0 1 0 15 6.5V17.5a2.5 2.5 0 1 0 2.5-2.5H6.5A2.5 2.5 0 1 0 9 17.5Z"/>"#);
line!(G_X, "g-x", "2.8", r#"<path d="M17.5 6.5l-11 11M6.5 6.5l11 11"/>"#);
line!(MINUS, "minus", "2.4", r#"<path d="M5.5 12h13"/>"#);
line!(G_CHECK, "g-check", "3", r#"<path d="m5 12.5 4.5 4.5L19 7.5"/>"#);
line!(G_PLUS, "g-plus", "2.9", r#"<path d="M12 5v14M5 12h14"/>"#);
solid!(G_BOLT, "g-bolt", r#"<path d="M13.6 2.2 4.6 13.1c-.4.48-.06 1.2.56 1.2h5.5l-1.3 7.4c-.12.7.76 1.1 1.2.55l9-10.9c.4-.48.06-1.2-.56-1.2h-5.5l1.3-7.4c.12-.7-.76-1.1-1.2-.55Z"/>"#);
solid!(G_CIRCLE, "g-circle", r#"<circle cx="12" cy="12" r="7"/>"#);
solid!(G_BOOKMARK, "g-bookmark", r#"<path d="M6.8 2.5h10.4c.94 0 1.7.76 1.7 1.7V20.4c0 .85-.98 1.33-1.65.8L12 17.2l-5.25 4c-.67.52-1.65.05-1.65-.8V4.2c0-.94.76-1.7 1.7-1.7Z"/>"#);
solid!(G_FLAME, "g-flame", r#"<path d="M12.6 2.2c-.4-.3-.98-.03-.98.47 0 2.9-1.6 4.6-3.2 6.3C6.9 10.6 5.3 12.3 5.3 15a6.7 6.7 0 0 0 13.4 0c0-2.4-1.1-4.2-2.2-5.6-.3-.38-.9-.25-1 .22-.17.85-.6 1.6-1.25 2.06.35-3.7-.9-7.3-1.65-9.48Z"/>"#);
line!(G_AMP, "g-hash", "2.6", r#"<path d="M5 9h14.5M4.5 15H19M10.2 3.8 8.3 20.2M15.7 3.8l-1.9 16.4"/>"#);

/// The glyphs a collection can wear, by stored id.
pub static COLLECTION_GLYPHS: [(&str, &Icon); 13] = [
    ("star", &STAR_FILLED),
    ("arrow", &G_ARROW),
    ("command", &G_COMMAND),
    ("up", &G_UP),
    ("x", &G_X),
    ("bolt", &G_BOLT),
    ("hash", &G_AMP),
    ("check", &G_CHECK),
    ("plus", &G_PLUS),
    ("heart", &HEART_FILLED),
    ("bookmark", &G_BOOKMARK),
    ("flame", &G_FLAME),
    ("circle", &G_CIRCLE),
];
