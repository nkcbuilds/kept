//! Layers over the window: the drop target, Quick Look, dialogs, popovers and toasts.

use rune::{Color, Cursor, Cx, El, PopupItem, PopupMenu, ScrollSpec, SurfaceFit, TextStyle, Tx, col, el, icon, row, text};

use super::icons as ic;
use super::theme as th;
use super::widgets::{area, button, danger_button, field, icon_btn, section_label, stars};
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
    // Out of the way while a dialog is open; it's back when the dialog closes.
    if s.update_card && s.modal.is_none() && !matches!(s.update, super::UpdateState::Idle | super::UpdateState::Checking | super::UpdateState::UpToDate) {
        out.push(update_card(s));
    }
    if let Some(req) = &s.menu {
        menu(req, &mut out);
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
    let preview = it.preview.as_deref().map(|p| lib.abs(p));
    drop(lib);
    let (ww, wh) = cx.window_size();
    // `file_scaled` already multiplies by the display scale factor; bucket to fixed sizes so
    // window resizes don't thrash decodes and HiDPI screens decode at exact native pixels.
    let stage_pt = (ww - 160.0).max(wh - th::TITLEBAR_H - 48.0);
    let max_pt: u32 = if stage_pt <= 1024.0 { 1024 } else if stage_pt <= 1536.0 { 1536 } else { 2048 };
    // Decode the pictures either side and upload them to the GPU off the UI thread, so the
    // arrows switch to a picture that's ready to draw (no empty frame, no stall).
    if it.kind == Kind::Image {
        let (list, _) = s.list();
        if let Some(i) = list.iter().position(|x| *x == q.id) {
            let near: Vec<String> = [i.checked_sub(1), Some(i + 1)].into_iter().flatten().filter_map(|j| list.get(j).cloned()).collect();
            for near_id in near {
                let path = {
                    let lib = s.store.lock();
                    lib.get(&near_id).filter(|n| n.kind == Kind::Image && n.ext != "svg" && n.ext != "gif").and_then(|n| {
                        n.preview
                            .as_deref()
                            .map(|p| lib.abs(p))
                            .or_else(|| if crate::library::draws_natively(&n.ext) { lib.file_path(n) } else { None })
                            .or_else(|| lib.thumb_path(n).filter(|p| !p.to_string_lossy().contains(".src.")))
                    })
                };
                if let Some(im) = path.and_then(|p| s.image(&p, max_pt)) {
                    im.warm();
                }
            }
        }
    }
    let stage = match it.kind {
        Kind::Image => {
            let path = if it.ext == "svg" {
                file.clone()
            } else if let Some(p) = preview.clone() {
                Some(p)
            } else if crate::library::draws_natively(&it.ext) {
                file.clone().or(thumb.clone())
            } else {
                thumb.clone()
            };
            match path.and_then(|p| s.image(&p, if it.ext == "svg" || it.ext == "gif" { 0 } else { max_pt })) {
                Some(img) => {
                    // Fit to the stage, but never blow a small image past its own size.
                    let panel = if q.comments { COMMENTS_W } else { 0.0 };
                    let stage_w = (ww - 160.0 - panel).max(100.0);
                    let stage_h = (wh - th::TITLEBAR_H - 48.0).max(100.0);
                    let e = el().key(format!("ql-img-{}", it.id)).radius(4.0);
                    if it.width > 0 && it.height > 0 && it.ext != "svg" {
                        let (iw, ih) = (it.width as f32, it.height as f32);
                        let k = (stage_w / iw).min(stage_h / ih).min(1.0);
                        let (dw, dh) = ((iw * k).floor(), (ih * k).floor());
                        if q.comments {
                            let e = e.size(dw, dh).child(el().w_full().h_full().radius(4.0).clip_rounded(4.0).pixels_fit(img.pixels(), SurfaceFit::Stretch));
                            comment_layer(e, q, &it, dw, dh)
                        } else {
                            // The whole stage takes the zoom gestures; the picture moves inside it.
                            let (sw, sh) = (ww, wh - th::TITLEBAR_H);
                            q.geom.set([sw, sh, dw, dh, k]);
                            let z = q.zoom;
                            let zoomed = z > 1.001;
                            // The original file keeps a zoomed picture sharp. It loads the first
                            // time the zoom passes the preview's resolution and then stays for
                            // this item, so zooming back and forth never decodes it again. It's
                            // drawn over the preview, which shows until it has decoded.
                            if z * k * iw.max(ih) > max_pt as f32 * 0.95 {
                                q.sharp.set(true);
                            }
                            let sharp = q
                                .sharp
                                .get()
                                .then(|| file.clone().filter(|_| crate::library::draws_natively(&it.ext)).or(preview.clone()))
                                .flatten()
                                .map(|p| s.image(&p, 8192))
                                .flatten()
                                .filter(|hi| hi.error().is_none())
                                // Uploaded off the UI thread, and drawn once it's on the GPU: a
                                // first draw would otherwise upload ~100 MB mid-gesture and stall.
                                .inspect(|hi| hi.warm())
                                .filter(|hi| hi.is_resident() || rune::is_headless());
                            img.warm();
                            if rune::is_headless() {
                                // Snapshots don't repaint when a decode lands (the app's image waker
                                // does that), so a scene waits for its pictures.
                                let _ = img.wait();
                                if let Some(hi) = &sharp {
                                    let _ = hi.wait();
                                }
                            }
                            let layer = |img: &rune::Image| el().absolute(0.0, 0.0).size(dw, dh).pixels_fit(img.pixels(), SurfaceFit::Stretch).inert();
                            // The picture keeps its fitted layout; zoom and pan are a GPU scale and
                            // shift that glide on a short spring (a drag follows the pointer exactly).
                            let glide = rune::Spring::new(0.2, 0.0);
                            let picture = el()
                                .key(format!("ql-pic-{}", it.id))
                                .absolute(((sw - dw) / 2.0).floor(), ((sh - dh) / 2.0).floor())
                                .size(dw, dh)
                                .clip_rounded(4.0 / z)
                                .child(layer(&img))
                                .children(sharp.map(|hi| layer(&hi)))
                                .scale(z)
                                .scale_motion(glide)
                                .offset(q.pan[0], q.pan[1])
                                .offset_motion(glide)
                                .inert();
                            el()
                                .key(format!("ql-zoom-{}", it.id))
                                .size(sw, sh)
                                .clip_rounded(0.0)
                                .cursor(if zoomed { Cursor::Grab } else { Cursor::ZoomIn })
                                .child(picture)
                                .on_wheel(|s: &mut State, w, tx: &mut Tx| {
                                    let Some(q) = s.quick.as_mut() else { return false };
                                    let f = (1.0 + w.dy * 0.0035).clamp(0.5, 2.0);
                                    q.zoom_at(q.zoom * f, w.x, w.y);
                                    tx.animated();
                                    true
                                })
                                .on_drag(move |s: &mut State, d: &mut rune::Drag, _| {
                                    let Some(q) = s.quick.as_mut() else { return };
                                    match d.phase {
                                        rune::Phase::Down => q.pan_from = q.pan,
                                        rune::Phase::Move if q.zoom > 1.001 => {
                                            q.pan = [q.pan_from[0] + d.dx, q.pan_from[1] + d.dy];
                                            q.clamp_pan();
                                        }
                                        // A double-click toggles between the whole picture and actual pixels.
                                        rune::Phase::Up if d.clicks == 2 && d.dx.abs() < 4.0 && d.dy.abs() < 4.0 => {
                                            if q.zoom > 1.001 { q.fit() } else { q.actual_at(d.x, d.y) }
                                        }
                                        _ => {}
                                    }
                                })
                        }
                    } else {
                        e.w_full().h_full().clip_rounded(4.0).pixels_fit(img.pixels(), SurfaceFit::Fit)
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
            let img = thumb.clone().and_then(|p| s.image(&p, 0));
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
        Kind::File if crate::model3d::is_model(&it.ext) => model_stage(s, q, &it, file.clone(), preview.clone().or(thumb.clone()), ww, wh),
        Kind::File => {
            let pic = preview.clone().or(thumb.clone()).and_then(|p| s.image(&p, max_pt));
            let stage_h = (wh - th::TITLEBAR_H - 150.0).max(120.0);
            col()
                .key("ql-file")
                .w_full()
                .h_full()
                .gap(16.0)
                .items_center()
                .justify_center()
                .child(match pic {
                    Some(img) => el()
                        .w_full()
                        .h(stage_h)
                        .pixels_fit(img.pixels(), SurfaceFit::Fit),
                    None => col()
                        .gap(14.0)
                        .items_center()
                        .child(icon(&ic::FILE, 56.0).color(th::muted()))
                        .child(text(it.name.clone()).font(th::TITLE).color(th::white())),
                })
                .child(button("ql-open-file", "Open with default app", true, |s: &mut State, tx: &mut Tx| actions::open_selected(s, tx)))
        }
        Kind::Audio => {
            let wave = thumb.clone().and_then(|p| s.image(&p, 0));
            let playing = q.player.as_ref().is_some_and(|p| p.is_playing());
            let pl = q.player.clone();
            col()
                .key("ql-audio")
                .w(760.0_f32.min(ww - 160.0))
                .gap(22.0)
                .items_center()
                .children(wave.map(|img| {
                    // The waveform's own background colour around it, so bars never touch the edge.
                    el().w_full()
                        .h(300.0)
                        .radius(14.0)
                        .fill(Color::srgb(0x1d1d1f))
                        .padding(28.0)
                        .child(el().w_full().h_full().pixels_fit(img.pixels(), SurfaceFit::Fill))
                }))
                .children((q.player.is_none()).then(|| {
                    row()
                        .gap(14.0)
                        .items_center()
                        .child(
                            el().key("ql-audio-play")
                                .size(52.0, 52.0)
                                .radius(26.0)
                                .center()
                                .fill(th::accent())
                                .cursor(Cursor::Pointer)
                                .hover_brightness(1.1)
                                .press_scale(0.94)
                                .child(icon(if playing { &ic::PAUSE } else { &ic::PLAY }, 20.0).color(Color::srgb(0x161616)))
                                .on_press(move |_: &mut State| {
                                    if let Some(p) = &pl {
                                        if p.is_playing() { p.pause() } else { p.play() }
                                    }
                                }),
                        )
                        .child(
                            text(clock(it.duration))
                                .font(th::BODY_M.features("'tnum' 1"))
                                .color(th::muted()),
                        )
                }))
        }
    };
    // A picture that zooms fills the whole stage edge to edge, as does a 3D model; everything
    // else sits padded.
    let model = it.kind == Kind::File && crate::model3d::is_model(&it.ext);
    // A video or a sound gets the timeline, with room left for it under the picture.
    let timeline = matches!(it.kind, Kind::Video | Kind::Audio) && q.player.is_some();
    let strip = {
        let lib = s.store.lock();
        it.strip.as_deref().filter(|p| p.ends_with(".jpg")).map(|p| lib.abs(p))
    };
    let zooms = (it.kind == Kind::Image && !q.comments && it.width > 0 && it.height > 0 && it.ext != "svg") || model;
    let meta = [
        (it.width > 0).then(|| format!("{} × {}", it.width, it.height)),
        (it.pages > 0).then(|| if it.pages == 1 { "1 page".to_string() } else { format!("{} pages", it.pages) }),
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
                        // Clear of the macOS traffic lights (0 elsewhere).
                        .pl(18.0 + cx.chrome_insets().leading)
                        .pr(18.0 + cx.chrome_insets().trailing)
                        .gap(10.0)
                        .items_center()
                        .window_drag()
                        .child(text(it.name.clone()).font(th::BODY_M).color(th::white()).truncate().shrink())
                        .child(text(meta).font(th::SMALL).color(th::muted()))
                        .child(el().grow(1.0))
                        .child({
                            let rid = it.id.clone();
                            stars("ql-rating", it.rating, 13.0, move |s: &mut State, v, _| {
                                let p = crate::library::Patch { rating: Some(v), ..Default::default() };
                                s.store.edit(|lib| lib.update(&rid, &p));
                            })
                        })
                        .child({
                            let lid = it.id.clone();
                            let liked = it.liked;
                            el().key("ql-like")
                                .size(28.0, 28.0)
                                .radius(7.0)
                                .center()
                                .role("button")
                                .label(if liked { "Unlike (L)" } else { "Like (L)" })
                                .help(if liked { "Unlike (L)" } else { "Like (L)" })
                                .cursor(Cursor::Pointer)
                                .hover_fill(th::field())
                                .press_scale(0.92)
                                .child(icon(if liked { &ic::HEART_FILLED } else { &ic::HEART }, 15.0).color(if liked { th::like() } else { th::muted() }))
                                .on_press(move |s: &mut State| actions::set_liked(s, std::slice::from_ref(&lid), !liked))
                        })
                        .children(matches!(it.kind, Kind::Image | Kind::Video).then(|| {
                            let n = it.annotations.len();
                            icon_btn("ql-comments", &ic::COMMENT, &if n > 0 { format!("Comments ({n}) · C") } else { "Comments (C)".to_string() }, q.comments, |s: &mut State, _| {
                                if let Some(q) = s.quick.as_mut() {
                                    q.comments = !q.comments;
                                    q.draft = None;
                                    q.fit();
                                }
                            })
                        }))
                        .child(icon_btn("ql-close", &ic::CLOSE, "Close (Esc)", false, |s: &mut State, _| actions::close_quick(s))),
                )
                .child(
                    row()
                        .key("ql-body")
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .child(col().key("ql-stage").grow(1.0).min_w(0.0).h_full().padding(if zooms { 0.0 } else { 24.0 }).px(if zooms { 0.0 } else { 80.0 }).pb(if timeline { 84.0 } else if zooms { 0.0 } else { 24.0 }).center().child(stage))
                        .children((q.comments && matches!(it.kind, Kind::Image | Kind::Video)).then(|| comments_panel(q, &it))),
                ),
        )
        .child(nav("ql-prev", &ic::CHEVRON_LEFT, -1, Some(18.0)))
        .child(nav("ql-next", &ic::CHEVRON_RIGHT, 1, if q.comments && it.kind == Kind::Image { Some(ww - COMMENTS_W - 62.0) } else { None }))
        .children((zooms && !model).then(|| zoom_bar(q, ww)))
        .children(model.then(|| model_bar(q, ww)))
        .children(timeline.then(|| media_bar(s, q, &it, strip, ww, if q.comments { COMMENTS_W } else { 0.0 })))
}

/// The timeline under a video or a sound in Quick Look: play and pause, the time, a track to
/// click or drag through (the picture follows the drag a keyframe at a time and lands on the
/// exact frame when it ends), the length, and the sound. Over the track, a frame from the
/// video's filmstrip shows where the pointer is.
fn media_bar(s: &State, q: &super::QuickLook, it: &crate::model::Item, strip: Option<std::path::PathBuf>, ww: f32, panel: f32) -> El {
    let Some(p) = q.player.clone() else { return el() };
    let v = &q.video;
    v.duration.set(it.duration);
    let video = it.kind == Kind::Video;
    let w = (ww - panel - 160.0).clamp(320.0, 860.0);
    let side = 52.0; // the time and the length
    let btn = 32.0;
    let track_w = w - 12.0 - btn * 2.0 - side * 2.0 - 10.0 * 4.0;
    v.track_w.set(track_w);
    v.sync(&p);
    let playing = p.is_playing();
    let length = v.length(&p);
    let muted = p.muted();
    let small_btn = |key: &str, glyph: &'static rune::Icon, tip: &str, f: Box<dyn Fn(&mut State)>| {
        el().key(key.to_string())
            .size(btn, btn)
            .radius(8.0)
            .center()
            .role("button")
            .label(tip.to_string())
            .help(tip.to_string())
            .cursor(Cursor::Pointer)
            .hover_fill(Color::srgba(0xffffff1f))
            .press_scale(0.92)
            .child(icon(glyph, 15.0).color(th::white()))
            .on_press(move |s: &mut State| f(s))
    };
    let hover = v.hover;
    let active = hover.is_some() || v.scrub.is_some();
    let rail_h = if active { 6.0 } else { 4.0 };
    let track_h = 28.0;
    let ry = (track_h - rail_h) / 2.0;
    let mut track = el()
        .key("ql-track")
        .size(track_w, track_h)
        .cursor(Cursor::Pointer)
        .role("slider")
        .label("Playback position")
        .range_value(v.at(&p).clamp(0.0, length.max(0.0)), 0.0, length.max(1e-6))
        .range_step((length / 20.0).clamp(0.1, 5.0))
        .on_set_value(|s: &mut State, t, _| {
            if let Some(p) = s.quick.as_ref().and_then(|q| q.player.clone()) {
                p.seek(t);
            }
        })
        .child(el().absolute(0.0, ry).size(track_w, rail_h).radius(rail_h / 2.0).fill(Color::srgba(0xffffff2e)).inert())
        .children(hover.map(|f| el().absolute(0.0, ry).size(track_w * f, rail_h).radius(rail_h / 2.0).fill(Color::srgba(0xffffff26)).inert()))
        .child(el().absolute(0.0, ry).h(rail_h).live_width(&v.fill).radius(rail_h / 2.0).fill(th::accent()).inert())
        .child(
            el().absolute(0.0, (track_h - super::VideoUi::KNOB) / 2.0)
                .size(super::VideoUi::KNOB, super::VideoUi::KNOB)
                .radius(super::VideoUi::KNOB / 2.0)
                .fill(th::white())
                .shadow(1.0, 4.0, Color::srgba(0x00000080))
                .opacity(if active { 1.0 } else { 0.0 })
                .live_offset(&v.knob)
                .inert(),
        )
        // Instant, as a drag's moves are: the preview and the hover shade follow the pointer
        // rather than gliding after it on the layout spring.
        .on_pointer_move_local(move |s: &mut State, e, tx| {
            tx.instant();
            if let Some(q) = s.quick.as_mut() {
                let f = (e.x / track_w).clamp(0.0, 1.0);
                if q.video.hover.is_none_or(|h| ((h - f) * track_w).abs() >= 1.0) {
                    q.video.hover = Some(f);
                }
            }
        })
        .on_hover_change(|s: &mut State, inside, tx| {
            tx.instant();
            if !inside && let Some(q) = s.quick.as_mut() {
                q.video.hover = None;
            }
        })
        .on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
            let Some(q) = s.quick.as_mut() else { return };
            let Some(p) = q.player.clone() else { return };
            let len = q.video.length(&p);
            if len <= 0.0 {
                return;
            }
            let f = (d.x / track_w).clamp(0.0, 1.0);
            let t = f as f64 * len;
            let v = &mut q.video;
            match d.phase {
                rune::Phase::Down => {
                    v.was_playing = p.is_playing();
                    p.pause();
                    v.scrub = Some(t);
                    v.hover = Some(f);
                    p.seek_fast(t);
                    v.last_fast = Some(std::time::Instant::now());
                }
                rune::Phase::Move => {
                    v.scrub = Some(t);
                    v.hover = Some(f);
                    // One keyframe seek at a time: a slow (software) decoder isn't flooded,
                    // and the last frame stays up while the next one comes.
                    let due = v.last_fast.is_none_or(|at| at.elapsed() >= std::time::Duration::from_millis(40));
                    if !p.is_seeking() || due {
                        p.seek_fast(t);
                        v.last_fast = Some(std::time::Instant::now());
                    }
                    tx.instant();
                }
                rune::Phase::Up => {
                    let end = if d.cancelled() { p.time() } else { t };
                    v.scrub = None;
                    p.seek(end);
                    if v.was_playing {
                        p.play();
                    }
                }
            }
            v.sync(&p);
        });
    // The frame under the pointer, from the filmstrip, with its time.
    if let Some(f) = hover {
        let t = f as f64 * length;
        let aspect = if it.width > 0 && it.height > 0 { it.width as f32 / it.height as f32 } else { 16.0 / 9.0 };
        let (cw, ch) = if aspect >= 1.2 { (176.0, (176.0 / aspect).round()) } else { ((128.0 * aspect).round(), 128.0) };
        let sheet = strip.as_deref().filter(|_| video).and_then(|p| s.sheet_image(p).map(|img| (img, crate::model::strip_grid(&p.to_string_lossy()))));
        let mut card = col().key("ql-preview").gap(5.0).items_center().inert();
        if let Some((img, (cols, rows))) = sheet {
            img.warm();
            let n = cols * rows;
            let k = ((f * n as f32) as u32).min(n - 1);
            let (fc, fr) = ((k % cols) as f32, (k / cols) as f32);
            card = card.child(
                el().size(cw, ch)
                    .radius(8.0)
                    .clip_rounded(8.0)
                    .fill(Color::srgb(0x1a1a1a))
                    .border(1.0, Color::srgba(0xffffff24))
                    .shadow(6.0, 18.0, Color::srgba(0x00000099))
                    .children((img.is_resident() || rune::is_headless()).then(|| el().absolute(-fc * cw, -fr * ch).size(cw * cols as f32, ch * rows as f32).pixels_fit(img.pixels(), SurfaceFit::Stretch))),
            );
        }
        let label = super::clock(t);
        card = card.child(el().h(22.0).px(8.0).radius(6.0).center().fill(Color::srgba(0x161616e6)).child(text(label).font(th::SMALL_M.features("'tnum' 1")).color(th::white())));
        let card_w = cw.max(60.0);
        let card_h = if strip.is_some() && video { ch + 27.0 } else { 22.0 };
        track = track.child(card.absolute((track_w * f - card_w / 2.0).clamp(-40.0, track_w - card_w + 40.0), -(card_h + 14.0)).w(card_w));
    }
    row()
        .key("ql-media-bar")
        .pin(Some((ww - panel - w) / 2.0), None, None, Some(18.0))
        .w(w)
        .h(48.0)
        .px(6.0)
        .gap(10.0)
        .items_center()
        .radius(13.0)
        .fill(Color::srgba(0x2a2a2ae6))
        .border(1.0, Color::srgba(0xffffff14))
        .shadow(8.0, 24.0, Color::srgba(0x00000080))
        .child(small_btn(
            "ql-play",
            if playing { &ic::PAUSE } else { &ic::PLAY },
            if playing { "Pause (K)" } else { "Play (K)" },
            Box::new(|s: &mut State| {
                if let Some(p) = s.quick.as_ref().and_then(|q| q.player.clone()) {
                    if p.is_playing() { p.pause() } else { p.play() }
                }
            }),
        ))
        .child(el().w(side).child(text("0:00").font(th::SMALL_M.features("'tnum' 1")).color(th::white()).live_text(&v.time)))
        .child(track)
        .child(el().w(side).child(text(super::clock(length.round())).font(th::SMALL_M.features("'tnum' 1")).color(th::muted())))
        .child(small_btn(
            "ql-sound",
            if muted { &ic::MUTED } else { &ic::SOUND },
            if muted { "Sound on (M)" } else { "Mute (M)" },
            Box::new(|s: &mut State| super::actions::toggle_sound(s)),
        ))
}

/// Quick Look's stage for a 3D model: the GPU draws it at an effect slot that takes the
/// gestures. Drag turns it, right-drag (or Shift+drag) moves it, the wheel zooms, and a
/// double-click (or R) goes back to the first view. Until the model has loaded, its thumbnail
/// stands in.
fn model_stage(s: &State, q: &super::QuickLook, it: &crate::model::Item, file: Option<std::path::PathBuf>, poster: Option<std::path::PathBuf>, ww: f32, wh: f32) -> El {
    let (sw, sh) = (ww, (wh - th::TITLEBAR_H).max(100.0));
    let mut m = q.model.borrow_mut();
    if m.mesh.is_none() && m.error.is_none() && !m.loading {
        match file {
            Some(path) => {
                m.loading = true;
                let (id, ext, aspect) = (it.id.clone(), it.ext.clone(), sw / sh);
                let landed = move |s: &mut State, r: Result<std::sync::Arc<crate::model3d::Mesh>, String>| {
                    let Some(q) = s.quick.as_mut().filter(|q| q.id == id) else { return };
                    let m = q.model.get_mut();
                    m.loading = false;
                    match r {
                        Ok(mesh) => {
                            let home = crate::model3d::fit(&mesh, crate::model3d::Camera::default(), aspect);
                            (m.cam, m.home, m.from) = (home, home, home);
                            m.mesh = Some(mesh);
                        }
                        Err(e) => m.error = Some(e),
                    }
                };
                let job = move || super::viewer3d::load(&path, &ext);
                match s.handle.clone().filter(|_| !rune::is_headless()) {
                    Some(h) => {
                        std::thread::Builder::new()
                            .name("kept-model".into())
                            .spawn(move || {
                                let r = job();
                                h.update(move |s: &mut State, _| landed(s, r));
                            })
                            .ok();
                    }
                    // A snapshot waits for the model.
                    None => {
                        drop(m);
                        let r = job();
                        // Views can't change state; a snapshot keeps the mesh in the cell.
                        let mut m = q.model.borrow_mut();
                        m.loading = false;
                        match r {
                            Ok(mesh) => {
                                let home = crate::model3d::fit(&mesh, crate::model3d::Camera::default(), sw / sh);
                                (m.cam, m.home, m.from) = (home, home, home);
                                m.mesh = Some(mesh);
                            }
                            Err(e) => m.error = Some(e),
                        }
                        return model_stage(s, q, it, None, poster, ww, wh);
                    }
                }
            }
            None => m.error = Some("The file isn't in the library's folder.".into()),
        }
    }
    let ready = m.mesh.is_some();
    if ready {
        super::viewer3d::show(super::viewer3d::Scene { mesh: m.mesh.clone(), cam: m.cam, wire: m.wire });
    }
    let error = m.error.clone();
    let failed = error.is_some();
    drop(m);
    let poster_img = (!ready).then(|| poster.and_then(|p| s.image(&p, 1024))).flatten();
    let slot = rune::effect(super::viewer3d::SLOT)
        .key(format!("ql-3d-{}", it.id))
        .absolute(0.0, 0.0)
        .size(sw, sh)
        .cursor(Cursor::Grab)
        .pointer_buttons([rune::PointerButton::Secondary, rune::PointerButton::Middle])
        .on_wheel(|s: &mut State, w, tx: &mut Tx| {
            let Some(q) = s.quick.as_mut() else { return false };
            let m = q.model.get_mut();
            let f = (1.0 + w.dy * 0.0035).clamp(0.5, 2.0);
            m.cam.zoom = (m.cam.zoom / f).clamp(0.03, 8.0);
            tx.animated();
            true
        })
        .on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
            let Some(q) = s.quick.as_mut() else { return };
            let m = q.model.get_mut();
            let pan = tx.button() != rune::PointerButton::Primary || d.press_mods.shift;
            match d.phase {
                rune::Phase::Down => m.from = m.cam,
                rune::Phase::Move if pan => {
                    // A point under the pointer stays under it: world units per point at the
                    // depth looked at, in model radii.
                    let k = 2.0 * (crate::model3d::FOV * 0.5).tan() / (crate::model3d::FOV * 0.5).sin() * 1.08 * m.from.zoom / sh;
                    m.cam.pan = [m.from.pan[0] - d.dx * k, m.from.pan[1] + d.dy * k];
                }
                rune::Phase::Move => {
                    m.cam.yaw = m.from.yaw - d.dx * 0.0085;
                    m.cam.pitch = (m.from.pitch + d.dy * 0.0085).clamp(-1.52, 1.52);
                }
                rune::Phase::Up if d.clicks == 2 && d.dx.abs() < 4.0 && d.dy.abs() < 4.0 => m.cam = m.home,
                _ => {}
            }
        });
    el().key("ql-3d")
        .size(sw, sh)
        .clip_rounded(0.0)
        .children(poster_img.map(|img| {
            let side = (sw.min(sh) * 0.8).floor();
            el().absolute(((sw - side) / 2.0).floor(), ((sh - side) / 2.0).floor()).size(side, side).pixels_fit(img.pixels(), SurfaceFit::Fit).opacity(0.55).inert()
        }))
        .child(slot)
        .children(error.map(|e| {
            col().absolute_frac(0.5, 0.5)
                .w(420.0)
                .ml(-210.0)
                .mt(-60.0)
                .gap(12.0)
                .items_center()
                .inert()
                .child(icon(&ic::FILE, 40.0).color(th::muted()))
                .child(text(e).font(th::BODY).color(th::muted()).wrap().align(rune::Align::Center))
        }))
        .children((!ready && !rune::is_headless() && !failed).then(|| {
            text("Loading model…").font(th::SMALL_M).color(th::muted()).absolute_frac(0.5, 1.0).mt(-72.0).inert()
        }))
}

/// `12,345`.
fn thousands(v: usize) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The controls under a 3D model: back to the first view, the wireframe, and what's in it.
fn model_bar(q: &super::QuickLook, ww: f32) -> El {
    let m = q.model.borrow();
    let info = m.mesh.as_ref().map(|mesh| {
        let i = &mesh.info;
        let n = |v: usize, one: &str, many: &str| if v == 1 { format!("1 {one}") } else { format!("{} {many}", thousands(v)) };
        let mut parts = vec![n(i.triangles, "triangle", "triangles")];
        if i.materials > 0 {
            parts.push(n(i.materials, "material", "materials"));
        }
        if i.textures > 0 {
            parts.push(n(i.textures, "texture", "textures"));
        }
        parts.join(" · ")
    });
    let wire = m.wire;
    drop(m);
    let button = |key: &str, label: &str, tip: &str, on: bool, f: fn(&mut super::Model3d)| {
        el().key(key.to_string())
            .h(30.0)
            .px(11.0)
            .radius(8.0)
            .center()
            .role("button")
            .label(tip.to_string())
            .help(tip.to_string())
            .cursor(Cursor::Pointer)
            .fill(if on { Color::srgba(0xffffff26) } else { Color::srgba(0x00000000) })
            .hover_fill(Color::srgba(0xffffff1f))
            .press_scale(0.95)
            .child(text(label.to_string()).font(th::SMALL_M).color(if on { th::white() } else { Color::srgb(0xd6d6d6) }))
            .on_press(move |s: &mut State| {
                if let Some(q) = s.quick.as_mut() {
                    f(q.model.get_mut());
                }
            })
    };
    let w = 420.0_f32.min(ww - 40.0);
    row()
        .key("ql-3d-bar")
        .pin(Some((ww - w) / 2.0), None, None, Some(18.0))
        .w(w)
        .h(40.0)
        .px(5.0)
        .gap(2.0)
        .items_center()
        .radius(12.0)
        .fill(Color::srgba(0x2a2a2ae6))
        .border(1.0, Color::srgba(0xffffff14))
        .shadow(8.0, 24.0, Color::srgba(0x00000080))
        .child(button("ql-3d-reset", "Reset view", "Back to the first view (R or double-click)", false, |m| m.cam = m.home))
        .child(button("ql-3d-wire", "Wireframe", "Show the edges (W)", wire, |m| m.wire = !m.wire))
        .child(el().grow(1.0))
        .children(info.map(|t| text(t).font(th::SMALL.features("'tnum' 1")).color(th::muted()).truncate().shrink().pr(10.0)))
}

/// The zoom controls under a picture in Quick Look: out, the scale (press it for actual
/// pixels or back to the whole picture), in, and Fit.
fn zoom_bar(q: &super::QuickLook, ww: f32) -> El {
    let k = q.geom.get()[4];
    let pct = (k * q.zoom * 100.0).round().max(1.0);
    let zoomed = q.zoom > 1.001;
    let step = |key: &str, g: &'static rune::Icon, tip: &str, f: f32| {
        el().key(key.to_string())
            .size(30.0, 30.0)
            .radius(8.0)
            .center()
            .role("button")
            .label(tip.to_string())
            .cursor(Cursor::Pointer)
            .hover_fill(Color::srgba(0xffffff1f))
            .press_scale(0.92)
            .child(icon(g, 14.0).color(th::white()))
            .on_press(move |s: &mut State| {
                if let Some(q) = s.quick.as_mut() {
                    q.zoom_by(f);
                }
            })
    };
    let w = 200.0;
    row()
        .key("ql-zoom-bar")
        .pin(Some((ww - w) / 2.0), None, None, Some(18.0))
        .w(w)
        .h(40.0)
        .px(5.0)
        .gap(2.0)
        .items_center()
        .radius(12.0)
        .fill(Color::srgba(0x2a2a2ae6))
        .border(1.0, Color::srgba(0xffffff14))
        .shadow(8.0, 24.0, Color::srgba(0x00000080))
        .child(step("ql-zoom-out", &ic::MINUS, "Zoom out (−)", 1.0 / 1.25))
        .child(
            el().key("ql-zoom-pct")
                .grow(1.0)
                .h(30.0)
                .radius(8.0)
                .center()
                .role("button")
                .label(if zoomed { "Show the whole picture" } else { "Actual pixels" })
                .cursor(Cursor::Pointer)
                .hover_fill(Color::srgba(0xffffff1f))
                .child(text(format!("{pct}%")).font(th::SMALL_M.features("'tnum' 1")).color(th::white()))
                .on_press(|s: &mut State| {
                    if let Some(q) = s.quick.as_mut() {
                        if q.zoom > 1.001 {
                            q.fit();
                        } else {
                            let [sw, sh, ..] = q.geom.get();
                            q.actual_at(sw / 2.0, sh / 2.0);
                        }
                    }
                }),
        )
        .child(step("ql-zoom-in", &ic::PLUS, "Zoom in (+)", 1.25))
        .child(
            el().key("ql-zoom-fit")
                .h(30.0)
                .px(10.0)
                .radius(8.0)
                .center()
                .role("button")
                .label("Fit")
                .cursor(Cursor::Pointer)
                .hover_fill(Color::srgba(0xffffff1f))
                .child(text("Fit").font(th::SMALL_M).color(if zoomed { th::white() } else { th::muted() }))
                .on_press(|s: &mut State| {
                    if let Some(q) = s.quick.as_mut() {
                        q.fit();
                    }
                }),
        )
}

const COMMENTS_W: f32 = 320.0;

/// Numbered markers for an image's comments, and (with the panel open) dragging to mark a new
/// area.
fn comment_layer(mut e: El, q: &super::QuickLook, it: &crate::model::Item, dw: f32, dh: f32) -> El {
    if !q.comments && it.annotations.is_empty() {
        return e;
    }
    let marker = |n: usize, a: [f32; 4], draft: bool| {
        let (x, y, w, h) = (a[0] * dw, a[1] * dh, a[2] * dw, a[3] * dh);
        let mut m = el().absolute(x, y).inert();
        if w > 2.0 && h > 2.0 {
            m = m.size(w, h).radius(6.0).border(2.0, th::accent()).fill(th::accent().alpha(if draft { 0.16 } else { 0.08 }));
            if draft {
                m = m.border_dash(6.0, 4.0);
            }
        }
        let dot = el()
            .size(22.0, 22.0)
            .radius(11.0)
            .center()
            .fill(th::accent())
            .shadow(2.0, 6.0, Color::srgba(0x0000008c))
            .child(text(if draft { "+".to_string() } else { n.to_string() }).font(rune::TextStyle::new(11.0, 700.0)).color(Color::srgb(0x161616)));
        m.child(dot.absolute(-11.0, -11.0))
    };
    if q.comments || !it.annotations.is_empty() {
        for (i, a) in it.annotations.iter().enumerate() {
            e = e.child(marker(i + 1, [a.x, a.y, a.w, a.h], false));
        }
    }
    if let Some(d) = q.draft {
        e = e.child(marker(0, d, true));
    }
    if q.comments {
        e = e.cursor(Cursor::Crosshair).on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
            let Some(q) = s.quick.as_mut() else { return };
            let (fx, fy) = ((d.x / dw).clamp(0.0, 1.0), (d.y / dh).clamp(0.0, 1.0));
            let (sx, sy) = ((d.start_x / dw).clamp(0.0, 1.0), (d.start_y / dh).clamp(0.0, 1.0));
            let r = [sx.min(fx), sy.min(fy), (fx - sx).abs(), (fy - sy).abs()];
            // A click marks a point; a drag marks an area.
            let r = if r[2] < 0.01 && r[3] < 0.01 { [sx, sy, 0.0, 0.0] } else { r };
            q.draft = Some(r);
            if matches!(d.phase, rune::Phase::Up) {
                tx.focus("ql-comment-field", true);
            }
        });
    }
    e
}

fn comments_panel(q: &super::QuickLook, it: &crate::model::Item) -> El {
    let video = it.kind == Kind::Video;
    let mut list = col().key("ql-comment-list").w_full().gap(8.0);
    if it.annotations.is_empty() {
        let tip = if video { "Pause where you want and write a comment: it's pinned to that moment. Click it later to jump back." } else { "Click the picture to pin a comment to a spot, or drag to mark an area." };
        list = list.child(text(tip).font(th::SMALL.lh(18.0)).color(th::muted()).wrap());
    }
    // A video's comments in the order of the moments they're about.
    let mut order: Vec<usize> = (0..it.annotations.len()).collect();
    if video {
        order.sort_by(|&a, &b| it.annotations[a].time.unwrap_or(0.0).total_cmp(&it.annotations[b].time.unwrap_or(0.0)));
    }
    for (i, a) in order.into_iter().map(|k| (k, &it.annotations[k])) {
        let aid = a.id.clone();
        // A video comment's marker is its time, and pressing it jumps the video there.
        let marker = match a.time {
            Some(t) => {
                let player = q.player.clone();
                el().h(22.0)
                    .px(7.0)
                    .radius(11.0)
                    .center()
                    .fill(th::accent())
                    .cursor(Cursor::Pointer)
                    .help("Go to this moment".to_string())
                    .child(text(clock(t)).font(rune::TextStyle::new(11.0, 700.0).features("'tnum' 1")).color(Color::srgb(0x161616)))
                    .on_press(move |_: &mut State| {
                        if let Some(p) = &player {
                            p.seek(t);
                            p.pause();
                        }
                    })
            }
            None => el()
                .size(22.0, 22.0)
                .radius(11.0)
                .center()
                .fill(th::accent())
                .child(text((i + 1).to_string()).font(rune::TextStyle::new(11.0, 700.0)).color(Color::srgb(0x161616))),
        };
        list = list.child(
            row()
                .key(format!("ql-c-{}", a.id))
                .w_full()
                .gap(10.0)
                .padding(10.0)
                .radius(10.0)
                .fill(Color::srgba(0xffffff0d))
                .items_start()
                .child(marker)
                .child(text(a.text.clone()).font(th::BODY.lh(19.0)).color(th::white()).wrap().grow(1.0).shrink().selectable(true))
                .child(super::widgets::mini_btn(&format!("ql-c-del-{}", a.id), &ic::CLOSE, "Delete comment", move |s: &mut State, _| {
                    actions::delete_comment(s, &aid);
                })),
        );
    }
    let hint = if video {
        format!("Comment at {}", clock(q.player.as_ref().map(|p| p.time()).unwrap_or(0.0)))
    } else if q.draft.is_some() {
        "Write a comment for the marked spot".into()
    } else {
        "Write a comment".into()
    };
    col()
        .key("ql-comments-panel")
        .w(COMMENTS_W)
        .h_full()
        .padding(18.0)
        .gap(14.0)
        .fill(Color::srgb(0x1b1b1b))
        .border(1.0, Color::srgba(0xffffff0d))
        .child(text("Comments").font(th::TITLE).color(th::white()))
        .child(col().w_full().grow(1.0).min_h(0.0).child(list).scroll(ScrollSpec::default()))
        .child(
            field("ql-comment-field", &q.note, &hint, |s: &mut State| match s.quick.as_mut() {
                Some(q) => &mut q.note,
                None => unreachable_edit(),
            })
            .on_submit(|s: &mut State, tx: &mut Tx| actions::add_comment(s, tx)),
        )
        .child(text(if video { "Enter adds it at the moment the video is at · click a time to go back to it" } else { "Enter adds it · Esc clears the mark" }).font(th::TINY).color(th::faint()).wrap())
}

fn clock(d: f64) -> String {
    let t = d.max(0.0).round() as u64;
    format!("{}:{:02}", t / 60, t % 60)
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
            .modal(true, |s: &mut State| {
                actions::ai_commit(s);
                s.modal = None
            })
            .child(
                row()
                    .w_full()
                    .h(56.0)
                    .pl(22.0)
                    .pr(14.0)
                    .items_center()
                    .justify_between()
                    .child(text(title.to_string()).font(TextStyle::new(16.0, 650.0)).color(th::text()))
                    .child(icon_btn(&format!("{key}-x"), &ic::CLOSE, "Close", false, |s: &mut State, _| {
                        actions::ai_commit(s);
                        s.modal = None
                    })),
            )
            .child(col().key(format!("{key}-body")).w_full().shrink().min_h(0.0).px(22.0).pb(8.0).gap(14.0).child(body).scroll(ScrollSpec::default()))
            .child(row().w_full().px(22.0).pt(14.0).pb(18.0).gap(8.0).justify_end().child(footer)),
    )
}

/// A numbered step in Settings › AI.
fn step(n: usize, title: &str) -> El {
    row()
        .gap(9.0)
        .items_center()
        .pt(6.0)
        .child(el().size(20.0, 20.0).radius(10.0).center().fill(th::button_bg()).child(text(n.to_string()).font(th::TINY).color(th::text())))
        .child(text(title.to_string()).font(th::BODY_M).color(th::text()))
}

fn effort_name(e: &str) -> String {
    match e {
        "low" => "Low".into(),
        "medium" => "Medium".into(),
        "high" => "High".into(),
        "xhigh" => "Extra high".into(),
        "max" => "Max".into(),
        "minimal" => "Minimal".into(),
        "none" => "None".into(),
        e => {
            let mut c = e.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
    }
}

/// The provider's models, to pick one: what it reported, the chosen one marked.
fn model_list(s: &State, p: crate::ai::Provider) -> El {
    use crate::ai::Provider;
    let loading = s.ai.loading.contains(p.id());
    let models = match s.ai.models.get(p.id()) {
        Some(Ok(list)) => list.clone(),
        Some(Err(e)) if !loading => {
            // Nothing to retry until there's a key or a server: the steps above say what to do.
            let (why, retry) = if p.uses_key() && crate::ai::saved_key(p).is_none() {
                ("Add your key above and its models show here.".to_string(), false)
            } else if p == Provider::Local && s.ai.status.get(p.id()).is_some_and(|(r, _)| !r) {
                ("Once the server is running, its models show here.".to_string(), false)
            } else {
                (format!("Couldn't list the models: {e}"), true)
            };
            return row()
                .key("ai-models")
                .w_full()
                .gap(10.0)
                .items_center()
                .padding(12.0)
                .radius(10.0)
                .fill(th::field())
                .child(text(why).font(th::SMALL.lh(18.0)).color(th::muted()).wrap().grow(1.0).shrink())
                .children(retry.then(|| button("ai-models-retry", "Try again", false, |s: &mut State, _| actions::ai_load_models(s))));
        }
        _ => {
            return row()
                .key("ai-models")
                .w_full()
                .padding(12.0)
                .radius(10.0)
                .fill(th::field())
                .child(text(format!("Asking {} which models it has…", p.name())).font(th::SMALL).color(th::muted()));
        }
    };
    let current = actions::ai_current_model(s, p);
    let mut rows = models;
    if !current.is_empty() && !rows.iter().any(|m| m.id == current) {
        rows.insert(0, crate::ai::ModelInfo { id: current.clone(), name: current.clone(), detail: "Chosen before; not in the list any more".into(), ..Default::default() });
    }
    if rows.is_empty() {
        let none = if p == Provider::Local { "The server has no models yet. In Ollama, ollama pull qwen2.5vl gets one." } else { "No models that can read pictures." };
        return row().key("ai-models").w_full().padding(12.0).radius(10.0).fill(th::field()).child(text(none).font(th::SMALL).color(th::muted()).wrap());
    }
    // A long list (an API key's dozens of models) shows its first few, and the chosen one.
    const FEW: usize = 6;
    let total = rows.len();
    let long = total > FEW + 1;
    let mut list = col().key("ai-models").w_full().gap(6.0).directional_focus();
    for (i, m) in rows.into_iter().enumerate() {
        let on = m.id == current;
        if long && !s.ai.all_models && i >= FEW && !on {
            continue;
        }
        let id = m.id.clone();
        let radio = el()
            .size(16.0, 16.0)
            .radius(8.0)
            .center()
            .border(1.5, if on { th::accent() } else { th::line_strong() })
            .children(on.then(|| el().size(8.0, 8.0).radius(4.0).fill(th::accent())));
        let tag = (m.default && m.name != "Default").then(|| {
            el().h(19.0).px(7.0).radius(6.0).center().fill(th::button_bg()).child(text("Default").font(th::TINY).color(th::muted()))
        });
        list = list.child(
            row()
                .key(format!("ai-m-{}", if m.id.is_empty() { "default" } else { &m.id }))
                .w_full()
                .gap(11.0)
                .px(13.0)
                .py(9.0)
                .radius(10.0)
                .items_center()
                .fill(th::field())
                .border(1.0, if on { th::accent() } else { Color::TRANSPARENT })
                .role("radio")
                .label(m.name.clone())
                .checked(on)
                .focusable(true)
                .cursor(Cursor::Pointer)
                .hover_fill(th::hover())
                .child(radio)
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(3.0)
                        .child(text(m.name.clone()).font(th::BODY_M).color(th::text()).single_line())
                        .children((!m.detail.is_empty()).then(|| text(m.detail.clone()).font(th::TINY).color(th::muted()).wrap())),
                )
                .children(tag)
                .on_press(move |s: &mut State| actions::ai_set_model(s, p, id.clone())),
        );
    }
    if long {
        let label = if s.ai.all_models { "Show fewer".to_string() } else { format!("Show all {total} models") };
        list = list.child(row().child(button("ai-models-all", &label, false, |s: &mut State, _| s.ai.all_models = !s.ai.all_models)));
    }
    list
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
        Modal::BatchRename { pattern } => {
            let n = s.selection.len();
            let names: Vec<String> = {
                let lib = s.store.lock();
                s.selection.iter().take(3).enumerate().map(|(i, id)| actions::rename_pattern(&pattern.text, &lib.get(id).map(|it| it.name.clone()).unwrap_or_default(), i + 1, n)).collect()
            };
            dialog(
                "dlg-rename",
                &format!("Rename {n} items"),
                480.0,
                col()
                    .w_full()
                    .gap(14.0)
                    .child(labeled("New name", field("rename-pattern", pattern, "{name}", lens!(BatchRename, pattern)).on_submit(|s: &mut State, tx: &mut Tx| actions::submit_modal(s, tx))))
                    .child(text("{name} the current name  ·  {n} a number  ·  {date} today").font(th::SMALL).color(th::muted()))
                    .child(labeled("Preview", col().gap(4.0).children(names.into_iter().map(|n| text(n).font(th::BODY).color(th::text()).truncate())))),
                ok_cancel("Rename"),
            )
        }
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
    // A Mac app keeps the extension inside itself, where Chrome's picker can't reach: a copy goes
    // in Application Support.
    if crate::install::app_bundle().is_some()
        && let Ok(d) = crate::install::chromium_extension_dir()
    {
        return d;
    }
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
    let tabs = super::tab::NAMES;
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
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(text(t.to_string()).font(th::SMALL_M).color(if on { th::black() } else { th::text() }))
                        .children((i == super::tab::ABOUT as usize && s.update_pending()).then(|| el().size(6.0, 6.0).radius(3.0).fill(th::accent()))),
                )
                .on_press(move |s: &mut State| {
                    actions::ai_commit(s);
                    s.modal = Some(Modal::Settings { tab: i as u8 });
                    if i as u8 == super::tab::AI {
                        actions::ai_check(s);
                    }
                }),
        );
    }
    let port = crate::server::port();
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| "kept.exe".into());
    let body = match tab {
        super::tab::GENERAL => {
            let lib = s.store.lock();
            let path = lib.root.to_string_lossy().to_string();
            let name = lib.data.name.clone();
            drop(lib);
            let mut c = col()
                .w_full()
                .gap(14.0)
                .child(labeled("Current library", code_block("lib-path", path.clone())))
                .child(text(format!("\u{201c}{name}\u{201d} keeps originals in files{sep}, previews in thumbs{sep}, one small file per item in items{sep} (safe to sync with Dropbox or {cloud}) and its collections in library.json. Agents can read them directly.", sep = std::path::MAIN_SEPARATOR, cloud = if crate::os::MAC { "iCloud Drive" } else { "OneDrive" })).font(th::SMALL).color(th::muted()).wrap())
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
                .child(switch_row(
                    "set-dupes",
                    "Skip files that are already in the library",
                    "Adding the same file again files the item you have in the new collection, with the new tags, instead of making a copy.",
                    s.settings.skip_duplicates,
                    true,
                    |s: &mut State, _| {
                        s.settings.skip_duplicates = !s.settings.skip_duplicates;
                        s.save_settings();
                    },
                ))
                .child(section_label("Background"))
                .child(switch_row(
                    "set-tray",
                    &format!("Keep Kept in the {} when closed", crate::os::tray_word()),
                    &format!("Closing the window leaves Kept in {}, so the browser extension and agents can still save. It uses no CPU while it waits.", crate::os::tray_place()),
                    s.settings.close_to_tray,
                    true,
                    |s: &mut State, _| {
                        s.settings.close_to_tray = !s.settings.close_to_tray;
                        s.save_settings();
                    },
                ))
                .child(switch_row(
                    "set-login",
                    crate::os::start_at_login(),
                    &format!("Kept starts in the {} when you sign in, without opening a window.", crate::os::tray_word()),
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
                text(crate::os::keys("Space  Quick Look  ·  Ctrl+F  Search  ·  F  Filters  ·  I  Inspector  ·  0–5  Rate  ·  T  Tag  ·  Delete  Trash  ·  Ctrl+Z  Undo trash  ·  Ctrl+V  Paste  ·  Ctrl+L  Add link  ·  Ctrl+N  New note  ·  Ctrl+Shift+N  New collection  ·  L  Like  ·  Ctrl+\\  Sidebar  ·  Ctrl+wheel  Thumbnail size"))
                    .font(th::SMALL.lh(19.0))
                    .color(th::muted())
                    .wrap(),
            )
        }
        super::tab::CAPTURE => capture_tab(s),
        super::tab::PLUGINS => plugins_tab(s),
        super::tab::ABOUT => about_tab(s),
        super::tab::AI => ai_tab(s),
        super::tab::EXTENSION => {
            let dir = extension_dir();
            let d2 = dir.clone();
            let ff = crate::install::firefox_extension_path();
            col()
                .w_full()
                .gap(14.0)
                .child(text("The Kept extension saves from Edge, Firefox, Opera, Chrome and Brave straight into this library. Right-click anything to save the real file under it (the full image, or the best video), point and click to save any part of a page, hover and press Save, drag onto a folder, pick all the images and videos on a page, or capture an area or the full page.").font(th::BODY.lh(20.0)).color(th::text()).wrap())
                .child(section_label(if crate::os::MAC { "Chrome, Edge, Brave, Arc and Opera" } else { "Edge, Opera, Chrome and Brave" }))
                .child(
                    text(if crate::os::MAC {
                        "1. Open chrome://extensions (edge://extensions in Edge, brave://extensions in Brave).\n2. Turn on Developer mode.\n3. Choose \u{201c}Load unpacked\u{201d}, press \u{21e7}\u{2318}G in the folder picker and paste this folder:"
                    } else {
                        "1. Open edge://extensions (opera://extensions in Opera, chrome://extensions in Chrome).\n2. Turn on Developer mode.\n3. Choose \u{201c}Load unpacked\u{201d} and pick this folder:"
                    })
                    .font(th::BODY.lh(21.0))
                    .color(th::muted())
                    .wrap(),
                )
                .child(code_block("ext-path", dir.to_string_lossy().to_string()))
                .child(row().child(button("ext-open", "Open extension folder", true, move |_: &mut State, tx: &mut Tx| {
                    let _ = tx.open_path(&d2);
                })))
                .child(section_label("Firefox"))
                .child(text("1. Open about:debugging#/runtime/this-firefox.\n2. Choose \u{201c}Load Temporary Add-on\u{2026}\u{201d} and pick manifest.json in this folder:").font(th::BODY.lh(21.0)).color(th::muted()).wrap())
                .child(code_block("ext-ff-path", ff.to_string_lossy().to_string()))
                .child(row().child(button("ext-ff-open", "Open Firefox folder", false, |s: &mut State, tx: &mut Tx| match crate::install::firefox_extension_dir() {
                    Ok(d) => {
                        let _ = tx.open_path(&d);
                    }
                    Err(e) => s.toast(format!("Couldn't make the Firefox folder: {e}"), tx),
                })))
                .child(text("Firefox keeps a temporary add-on until it closes. The copy from Firefox Add-ons stays and updates itself.").font(th::SMALL.lh(18.0)).color(th::faint()).wrap())
                .child(section_label("In the browser"))
                .child(text(crate::os::keys("Alt+Shift+K  Popup  \u{b7}  Alt+Shift+E  Pick an element  \u{b7}  Alt+Shift+S  Save page  \u{b7}  Alt+Shift+A  Capture area\nAlt+right-click  Save what's under the pointer  \u{b7}  Drag an image  Drop it on a folder\nChange shortcuts at edge://extensions/shortcuts, or in Firefox at about:addons \u{203a} \u{2699} \u{203a} Manage Extension Shortcuts"))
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
                .child(text("Agents can see what you have selected in Kept, visually inspect references, read the descriptions you write for them, organize in batches and save new finds.").font(th::BODY.lh(20.0)).color(th::text()).wrap())
                .child(
                    row()
                        .gap(8.0)
                        .items_center()
                        .child(el().size(8.0, 8.0).radius(4.0).fill(if port > 0 { th::ok() } else { th::danger() }))
                        .child(text(if port > 0 { format!("Live sync active on 127.0.0.1:{port} (MCP also works offline)") } else { "Offline mode (MCP opens your library directly)".into() }).font(th::SMALL).color(th::muted())),
                )
                .child(section_label("Claude Code"))
                .child(code_block("mcp-cc", format!("claude mcp add kept -- \"{exe}\" mcp")))
                .child(section_label("Codex CLI"))
                .child(code_block("mcp-codex", format!("codex mcp add kept -- \"{exe}\" mcp")))
                .child(section_label("Claude Desktop, Cursor and other MCP clients"))
                .child(code_block("mcp-json", mcp_json))
                .child(text("Tools: get_current_context, get_library_stats, search_library (with images), inspect_items, get_item, list_folders, list_tags, list_smart_folders, save_link, save_image, save_note, update_item, batch_update_items, create_folder, update_folder, add_comment, delete_comment, find_similar, list_duplicates, trash_item, restore_item.").font(th::SMALL.lh(18.0)).color(th::muted()).wrap())
                .child(text("Resources: kept://context, kept://stats, kept://folders, kept://tags, kept://item/{id}  ·  Prompts: use-selected-references, organize-inbox, design-brief-from-collection.").font(th::SMALL.lh(18.0)).color(th::muted()).wrap())
                .child(section_label("Local HTTP API"))
                .child(code_block("api-url", format!("http://127.0.0.1:{}/api", if port > 0 { port } else { crate::server::DEFAULT_PORT })))
                .child(text("GET /context, /stats  ·  GET /items?q=&url=&type=&tag=&folder=&rating=&color=&liked=&untagged=  ·  GET /items/:id  ·  PATCH /items/:id  ·  POST /items/batch  ·  POST /items/:id/restore  ·  POST /save  ·  POST /import  ·  POST /items/:id/comments  ·  GET/POST /folders, PATCH /folders/:id, /tags, /smart-folders.").font(th::SMALL.lh(18.0)).color(th::muted()).wrap())
        }
    };
    dialog(
        "dlg-settings",
        "Settings",
        620.0,
        // One height for every tab, so the dialog doesn't jump as you switch; a long tab scrolls.
        col()
            .w_full()
            .gap(16.0)
            .child(tabbar)
            .child(col().key(format!("set-body-{tab}")).w_full().h(520.0).child(body).scroll(ScrollSpec::default())),
        button("dlg-done", "Done", true, |s: &mut State, _| {
            actions::ai_commit(s);
            s.modal = None
        }),
    )
}

/// Settings › AI's sign-in to Codex: Codex's own ChatGPT sign-in, which the Codex app and CLI
/// share, started from here.
fn codex_sign_in(s: &State, said: Option<&str>) -> El {
    use super::Login;
    let note = |t: &str| text(t.to_string()).font(th::SMALL.lh(18.0)).color(th::text()).wrap().w_full();
    let faint = |t: &str| text(t.to_string()).font(th::SMALL.lh(17.0)).color(th::faint()).wrap().w_full();
    let cancel = || button("ai-login-cancel", "Cancel", false, |s: &mut State, _| actions::ai_codex_login_cancel(s));
    let start = |failed: Option<&str>| {
        let why = if said == Some("Signed out") {
            "OpenAI signed Codex out, so it can't answer until you sign in again. The Codex app and CLI use the same ChatGPT account, so they'll work again too."
        } else {
            "Codex uses your ChatGPT account. Sign in once here, and the Codex app and CLI are signed in too."
        };
        col()
            .w_full()
            .gap(10.0)
            .child(note(why))
            .children(failed.map(|e| text(format!("Signing in didn't work: {e}")).font(th::SMALL.lh(18.0)).color(th::danger()).wrap().w_full()))
            .child(
                row()
                    .gap(8.0)
                    .items_center()
                    .child(button("ai-login", "Sign in with ChatGPT", true, |s: &mut State, _| actions::ai_codex_login(s, false)))
                    .child(button("ai-login-code", "Use a code instead", false, |s: &mut State, _| actions::ai_codex_login(s, true)))
                    .child(el().grow(1.0))
                    .child(button("ai-recheck", if s.ai.checking { "Checking…" } else { "Check again" }, false, |s: &mut State, _| actions::ai_check(s))),
            )
            .child(faint("Use a code if signing in through the browser keeps ending this way, or if the page can't reach Kept."))
    };
    match &s.ai.login {
        Login::None => start(None),
        Login::Failed(e) => start(Some(e.as_str())),
        Login::Starting(_) => col().w_full().gap(10.0).child(note("Opening OpenAI's sign-in page…")).child(row().gap(8.0).child(cancel())),
        Login::Browser(_, url) => {
            let url = url.clone();
            col()
                .w_full()
                .gap(10.0)
                .child(note("Finish signing in on the page that opened in your browser. Kept carries on by itself once you're done."))
                .child(
                    row()
                        .gap(8.0)
                        .items_center()
                        .child(button("ai-login-open", "Open the page again", false, move |_: &mut State, tx: &mut Tx| {
                            let _ = tx.open_url(&url);
                        }))
                        .child(cancel()),
                )
        }
        Login::Code { url, code, .. } => {
            let (url, copy) = (url.clone(), code.clone());
            col()
                .w_full()
                .gap(10.0)
                .child(note("On OpenAI's page, sign in and enter this code:"))
                .child(
                    row()
                        .gap(12.0)
                        .items_center()
                        .child(
                            el().key("ai-login-code-box")
                                .px(14.0)
                                .h(40.0)
                                .radius(10.0)
                                .center()
                                .fill(th::field())
                                .border(1.0, th::line_strong())
                                .child(text(code.clone()).font(th::HEAD).color(th::text()).single_line())
                                .role("text")
                                .label(format!("Code {code}")),
                        )
                        .child(button("ai-login-copy", "Copy", false, move |s: &mut State, tx: &mut Tx| {
                            tx.copy(copy.clone());
                            s.toast("Copied the code", tx);
                        })),
                )
                .child(
                    row()
                        .gap(8.0)
                        .items_center()
                        .child(button("ai-login-open", "Open the page again", false, move |_: &mut State, tx: &mut Tx| {
                            let _ = tx.open_url(&url);
                        }))
                        .child(cancel()),
                )
                .child(faint("Kept carries on by itself once you've entered it. The code works for 15 minutes."))
        }
    }
}

fn ai_tab(s: &State) -> El {
    use crate::ai::{PROVIDERS, Provider};
    use super::Trial;
    let chosen = Provider::from_id(&s.settings.ai.provider);
    // Two across, so the chosen one's settings show without scrolling.
    let card = |p: Provider| {
        let on = chosen == Some(p);
        let (ready, what) = match s.ai.status.get(p.id()) {
            Some((r, w)) => (Some(*r), w.clone()),
            None => (None, if s.ai.checking { "Checking…".to_string() } else { " ".to_string() }),
        };
        let radio = el()
            .size(16.0, 16.0)
            .radius(8.0)
            .center()
            .border(1.5, if on { th::accent() } else { th::line_strong() })
            .children(on.then(|| el().size(8.0, 8.0).radius(4.0).fill(th::accent())));
        row()
            .key(format!("ai-p-{}", p.id()))
            .grow(1.0)
            .shrink()
            .w(0.0)
            .gap(11.0)
            .px(13.0)
            .py(10.0)
            .radius(10.0)
            .items_center()
            .fill(th::field())
            .border(1.0, if on { th::accent() } else { Color::TRANSPARENT })
            .role("radio")
            .label(p.name())
            .checked(on)
            .focusable(true)
            .cursor(Cursor::Pointer)
            .hover_fill(th::hover())
            .child(radio)
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(3.0)
                    .child(text(p.name()).font(th::BODY_M).color(th::text()).single_line())
                    .child(
                        row()
                            .gap(6.0)
                            .items_center()
                            .child(el().size(6.0, 6.0).radius(3.0).fill(match ready {
                                Some(true) => th::ok(),
                                Some(false) => th::faint(),
                                None => Color::TRANSPARENT,
                            }))
                            .child(text(what).font(th::TINY).color(if ready == Some(true) { th::text() } else { th::muted() }).single_line()),
                    ),
            )
            .on_press(move |s: &mut State| actions::ai_pick(s, p))
    };
    let mut list = col().key("ai-providers").w_full().gap(8.0).directional_focus();
    for pair in PROVIDERS.chunks(2) {
        list = list.child(row().w_full().gap(8.0).children(pair.iter().map(|&p| card(p))));
    }
    let mut c = col()
        .w_full()
        .gap(14.0)
        .child(text("Kept can look at what you save and give it a name, a description and tags, so search finds it later. Nothing is sent anywhere until you pick who does the looking.").font(th::BODY_M.lh(20.0)).color(th::text()).wrap())
        .child(step(1, "Choose who looks"))
        .child(list);
    let Some(p) = chosen else {
        return c;
    };
    c = c.child(text(p.blurb()).font(th::SMALL.lh(18.0)).color(th::muted()).wrap());
    let mut n = 2;
    let ready = s.ai.status.get(p.id()).map(|(r, w)| (*r, w.as_str()));
    let check_again = |h: &str| {
        row()
            .w_full()
            .gap(10.0)
            .items_center()
            .child(text(h.to_string()).font(th::SMALL.lh(18.0)).color(th::text()).wrap().grow(1.0).shrink())
            .child(button("ai-recheck", if s.ai.checking { "Checking…" } else { "Check again" }, false, |s: &mut State, _| actions::ai_check(s)))
    };
    // Getting the provider ready, when it needs anything.
    let setup = match (p, ready) {
        (Provider::ClaudeCode, Some((false, "Not installed"))) => Some(("Install Claude Code", "Get it from claude.com/claude-code, then come back here.")),
        (Provider::ClaudeCode, Some((false, _))) => Some(("Sign in to Claude Code", "Open a terminal, run claude and sign in, then come back here.")),
        (Provider::Codex, Some((false, "Not installed"))) => Some(("Install Codex", "Get the Codex CLI from developers.openai.com/codex, then come back here.")),
        _ => None,
    };
    if let Some((title, h)) = setup {
        c = c.child(step(n, title)).child(check_again(h));
        n += 1;
    } else if p == Provider::Codex && (ready.is_some_and(|(r, _)| !r) || !matches!(s.ai.login, super::Login::None)) {
        c = c.child(step(n, "Sign in to Codex")).child(codex_sign_in(s, ready.map(|(_, w)| w)));
        n += 1;
    }
    if p.uses_key() {
        let key_box = match crate::ai::saved_key(p) {
            Some(k) => row()
                .w_full()
                .gap(10.0)
                .items_center()
                .child(icon(&ic::G_CHECK, 14.0).color(th::ok()))
                .child(
                    text(format!("Saved in {}, ending in {}", crate::os::key_store(), k.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect::<String>()))
                        .font(th::SMALL)
                        .color(th::text())
                        .grow(1.0)
                        .shrink()
                        .wrap(),
                )
                .child(button("ai-key-remove", "Remove", false, |s: &mut State, tx: &mut Tx| actions::ai_remove_key(s, tx))),
            None => {
                let url = p.key_url();
                col()
                    .w_full()
                    .gap(6.0)
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .child(field("ai-key", &s.ai.key, "Paste your API key", |s: &mut State| &mut s.ai.key).secure().grow(1.0).shrink().on_submit(|s: &mut State, tx: &mut Tx| actions::ai_save_key(s, tx)))
                            .child(button("ai-key-save", "Save key", true, |s: &mut State, tx: &mut Tx| actions::ai_save_key(s, tx))),
                    )
                    .child(
                        row()
                            .gap(4.0)
                            .child(text(format!("Kept keeps it in {}, never in a file.", crate::os::key_store())).font(th::SMALL).color(th::faint()))
                            .child(text("Get a key").font(th::SMALL).color(th::accent()).cursor(Cursor::Pointer).on_press(move |_: &mut State, tx: &mut Tx| {
                                let _ = tx.open_url(url);
                            })),
                    )
            }
        };
        c = c.child(step(n, &format!("Add your {} key", p.name()))).child(key_box);
        n += 1;
    }
    if p == Provider::Local {
        c = c.child(step(n, "Start the server")).child(
            col()
                .w_full()
                .gap(8.0)
                .child(field("ai-url", &s.ai.url, crate::ai::DEFAULT_LOCAL_URL, |s: &mut State| &mut s.ai.url).on_focus_change(|s: &mut State, f, _| {
                    if !f {
                        actions::ai_commit(s);
                        actions::ai_check(s);
                    }
                }))
                .child(text("Ollama answers at http://localhost:11434/v1 once it's running (ollama pull qwen2.5vl gets a model). In LM Studio, start the server and use http://localhost:1234/v1.").font(th::SMALL.lh(17.0)).color(th::faint()).wrap())
                .children((ready.is_some_and(|(r, _)| !r)).then(|| check_again("Nothing is answering there yet. Start Ollama or LM Studio's server, then check again."))),
        );
        n += 1;
    }
    let model_hint = match p {
        Provider::ClaudeCode => "What your Claude plan can use. Haiku is quick and plenty for naming and tagging.",
        Provider::Codex => "What your ChatGPT plan can use in Codex.",
        Provider::Anthropic => "The Claude models your key can use. Haiku is quick and costs least; Opus writes the most careful descriptions.",
        Provider::OpenAi | Provider::Gemini => "The models your key can use. Pick one that can read pictures.",
        Provider::Local => "The models on the server. Pick one that can read pictures, such as qwen2.5vl, gemma3 or llava.",
    };
    c = c.child(step(n, "Choose a model")).child(model_list(s, p)).child(text(model_hint).font(th::SMALL.lh(17.0)).color(th::faint()).wrap());
    n += 1;
    let efforts = actions::ai_efforts(s, p);
    if !efforts.is_empty() {
        let current = s.settings.ai.effort(p);
        let mut seg = row().key("ai-efforts").directional_focus().gap(3.0).padding(3.0).radius(10.0).fill(th::field());
        for e in efforts {
            let on = e == current;
            let name = effort_name(&e);
            seg = seg.child(
                el().key(format!("ai-e-{e}"))
                    .h(28.0)
                    .px(13.0)
                    .radius(7.0)
                    .center()
                    .role("radio")
                    .label(name.clone())
                    .checked(on)
                    .focusable(true)
                    .cursor(Cursor::Pointer)
                    .fill(if on { th::white() } else { Color::TRANSPARENT })
                    .hover_fill(if on { th::white() } else { th::hover() })
                    .child(text(name).font(th::SMALL_M).color(if on { th::black() } else { th::text() }))
                    .on_press(move |s: &mut State| actions::ai_set_effort(s, p, e.clone())),
            );
        }
        let cost = if p.uses_key() { "costs more" } else { "uses more of your plan" };
        c = c
            .child(step(n, "Choose how hard it thinks"))
            .child(seg)
            .child(text(format!("Low is plenty for naming and tagging, and the quickest. Higher takes longer and {cost}.")).font(th::SMALL.lh(17.0)).color(th::faint()).wrap());
        n += 1;
    }
    let target = if s.selection.is_empty() { "your newest picture" } else { "the selected item" };
    let running = matches!(s.ai.trial, Trial::Running(_));
    c = c.child(step(n, "Try it")).child(
        row()
            .gap(10.0)
            .items_center()
            .child(button("ai-try", if running { "Looking…" } else { "Try it" }, false, |s: &mut State, tx: &mut Tx| {
                if !matches!(s.ai.trial, super::Trial::Running(_)) {
                    actions::ai_try(s, tx)
                }
            }))
            .child(text(format!("Shows what it would write for {target}, without changing anything.")).font(th::SMALL).color(th::muted()).wrap().shrink()),
    );
    let trial = match &s.ai.trial {
        Trial::None => None,
        Trial::Running(name) => Some(col().child(text(format!("Looking at \u{201c}{name}\u{201d}…")).font(th::SMALL).color(th::muted()))),
        Trial::Failed(e) => Some(col().child(text(e.clone()).font(th::SMALL.lh(18.0)).color(th::danger()).wrap())),
        Trial::Done { name, s: sug, secs } => {
            let mut tags = row().w_full().flex_wrap().gap(6.0);
            for t in &sug.tags {
                tags = tags.child(super::widgets::chip(&format!("ai-tag-{t}"), t, None));
            }
            Some(
                col()
                    .w_full()
                    .gap(8.0)
                    .child(text(sug.title.clone()).font(th::BODY_M).color(th::text()).wrap())
                    .child(text(sug.description.clone()).font(th::SMALL.lh(18.0)).color(th::muted()).wrap())
                    .child(tags)
                    .child(text(format!("For \u{201c}{name}\u{201d} in {secs:.1} s. Nothing was changed.")).font(th::TINY).color(th::faint()).wrap()),
            )
        }
    };
    if let Some(t) = trial {
        c = c.child(col().key("ai-trial").w_full().padding(12.0).radius(10.0).fill(th::field()).child(t));
    }
    let untagged = actions::ai_untagged(s).len();
    c.child(el().w_full().h(1.0).fill(th::line()))
        .child(section_label("What it does"))
        .child(switch_row(
            "ai-auto",
            "Describe and tag new items automatically",
            "What you save from now on gets tags, a description and, if it needs one, a name, a moment after it arrives. Items you already have are left alone.",
            s.settings.ai.auto,
            true,
            |s: &mut State, _| {
                let a = &mut s.settings.ai;
                a.auto = !a.auto;
                if a.auto {
                    a.auto_since = crate::library::now_ms();
                }
                s.save_settings();
            },
        ))
        .child(switch_row(
            "ai-rename",
            "Rename items whose names say nothing",
            "IMG_2041.jpg, Screenshot 2026-03-01 or a page title shared by many items gets a real name. Names you chose are kept.",
            s.settings.ai.rename,
            true,
            |s: &mut State, _| {
                s.settings.ai.rename = !s.settings.ai.rename;
                s.save_settings();
            },
        ))
        .children((untagged > 0).then(|| {
            row()
                .gap(10.0)
                .items_center()
                .child(button("ai-untagged", &if untagged == 1 { "Describe and tag 1 item without tags".to_string() } else { format!("Describe and tag {untagged} items without tags") }, false, |s: &mut State, tx: &mut Tx| {
                    let ids = actions::ai_untagged(s);
                    actions::ai_describe(s, ids, tx);
                }))
        }))
        .child(
            text("For each item Kept sends its picture (at most 1280 pixels across; for a video, a frame and a strip of frames), its name, link, notes, the text read from it and your library's most used tags. Tags are added, never removed, and a description you wrote is never replaced. Right-click items › Describe and tag with AI to do it by hand.")
                .font(th::SMALL.lh(18.0))
                .color(th::faint())
                .wrap(),
        )
}

fn capture_tab(s: &State) -> El {
    let on = s.settings.global_shortcuts;
    let keys = [
        (actions::SHORTCUT_AREA, "Capture an area of the screen"),
        (actions::SHORTCUT_SCREEN, "Capture the whole screen"),
        (actions::SHORTCUT_CLIPBOARD, "Save what's on the clipboard"),
        (actions::SHORTCUT_SHOW, "Show Kept"),
    ];
    let mut list = col().w_full().gap(6.0);
    for (k, what) in keys {
        list = list.child(
            row()
                .w_full()
                .gap(12.0)
                .items_center()
                .child(
                    el().w(120.0)
                        .child(text(crate::os::global_keys(k)).font(th::SMALL_M).color(if on { th::text() } else { th::faint() })),
                )
                .child(text(what).font(th::SMALL).color(th::muted())),
        );
    }
    col()
        .w_full()
        .gap(14.0)
        .child(text(format!("Capture what's on screen straight into Kept, from any app, even while Kept sits in the {}. Captures go to the collection you have open.", crate::os::tray_word())).font(th::BODY.lh(20.0)).color(th::text()).wrap())
        .child(switch_row(
            "set-shortcuts",
            "System-wide shortcuts",
            "Kept listens for these keys in every app. Turn them off if another app uses them.",
            on,
            true,
            |s: &mut State, _| {
                s.settings.global_shortcuts = !s.settings.global_shortcuts;
                s.save_settings();
                if let Some(h) = s.handle.clone() {
                    if s.settings.global_shortcuts { actions::register_shortcuts(s, &h) } else { actions::unregister_shortcuts(s, &h) }
                }
            },
        ))
        .child(list)
        .child(
            row()
                .gap(8.0)
                .child(button("cap-area", "Capture an area", true, |s: &mut State, tx: &mut Tx| {
                    s.modal = None;
                    actions::capture_area(s, tx)
                }))
                .child(button("cap-screen", "Capture the screen", false, |s: &mut State, tx: &mut Tx| {
                    s.modal = None;
                    actions::capture_screen(s, tx)
                })),
        )
        .child(text(if crate::os::MAC { "Area capture uses macOS's own selection, as \u{21e7}\u{2318}4 does; what you select is saved as soon as you let go." } else { "Area capture uses Windows' own snipping overlay; what you snip is saved as soon as you let go." }).font(th::SMALL.lh(18.0)).color(th::faint()).wrap())
}

fn plugins_tab(s: &State) -> El {
    let dir = crate::plugins::user_dir();
    let mut list = col().w_full().gap(8.0);
    if s.plugins.is_empty() {
        list = list.child(text("No plugins yet.").font(th::SMALL).color(th::muted()));
    }
    for p in &s.plugins {
        let pdir = p.dir.clone();
        let pid = p.id.clone();
        let is_lib = p.scope == crate::plugins::Scope::Library;
        list = list.child(
            row()
                .key(format!("plugin-{}", p.id))
                .w_full()
                .gap(12.0)
                .padding(12.0)
                .radius(10.0)
                .fill(th::field())
                .items_start()
                .child(el().size(30.0, 30.0).radius(8.0).center().fill(th::accent().alpha(0.16)).child(icon(&ic::PLUGIN, 16.0).color(th::accent())))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .gap(3.0)
                        .child(text(p.name.clone()).font(th::BODY_M).color(th::text()))
                        .child(text(p.description.clone()).font(th::SMALL.lh(17.0)).color(th::muted()).wrap())
                        .child(text(if is_lib { "Runs on the library" } else { "Right-click items › Plugins" }).font(th::TINY).color(th::faint())),
                )
                .children(is_lib.then(|| {
                    button(&format!("plugin-run-{}", p.id), "Run", false, move |s: &mut State, tx: &mut Tx| {
                        actions::run_plugin(s, &pid, tx);
                    })
                }))
                .child(super::widgets::mini_btn(&format!("plugin-open-{}", p.id), &ic::EXTERNAL, "Open its folder", move |_: &mut State, tx: &mut Tx| {
                    let _ = tx.open_path(&pdir);
                })),
        );
    }
    col()
        .w_full()
        .gap(14.0)
        .child(text("Plugins are small programs that act on what you select: export, convert, lay out, send elsewhere. Each is a folder with a plugin.json; it gets the selected items on stdin and can change the library through the local API.").font(th::BODY.lh(20.0)).color(th::text()).wrap())
        .child(list)
        .child(
            row()
                .gap(8.0)
                .child(button("plugins-open", "Open plugins folder", false, move |_: &mut State, tx: &mut Tx| {
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = tx.open_path(&dir);
                }))
                .child(button("plugins-reload", "Reload", false, |s: &mut State, tx: &mut Tx| {
                    s.plugins = crate::plugins::list();
                    let n = s.plugins.len();
                    s.toast(if n == 1 { "1 plugin".to_string() } else { format!("{n} plugins") }, tx);
                })),
        )
}

fn about_tab(s: &State) -> El {
    use super::UpdateState as U;
    let installed_here = crate::install::is_installed_copy();
    let dev_build = crate::install::is_dev_build();
    let status = match &s.update {
        U::Idle => "".to_string(),
        U::Checking => "Checking…".into(),
        U::UpToDate => "Kept is up to date.".into(),
        U::Available(r) => format!("Kept {} is available.", r.version),
        U::Installing => "Downloading and installing…".into(),
        U::Ready(v) => format!("Kept {v} is installed. Restart Kept to use it."),
        U::Failed(e) => format!("Couldn't update: {e}"),
    };
    let action = match &s.update {
        U::Available(_) => Some(button("upd-install", "Install update", true, |s: &mut State, _| actions::install_update(s))),
        U::Ready(_) => Some(button("upd-restart", "Restart Kept", true, |_: &mut State, tx: &mut Tx| {
            crate::install::relaunch();
            tx.quit();
        })),
        U::Checking | U::Installing => None,
        _ => Some(button("upd-check", "Check for updates", false, |s: &mut State, _| actions::check_updates(s, true))),
    };
    col()
        .w_full()
        .gap(14.0)
        .child(
            row()
                .gap(14.0)
                .items_center()
                .child(el().size(52.0, 52.0).child(icon(&KEPT_MARK, 52.0)))
                .child(
                    col()
                        .gap(2.0)
                        .child(text("Kept").font(th::HEAD).color(th::text()))
                        .child(text(format!("Version {}", env!("CARGO_PKG_VERSION"))).font(th::SMALL).color(th::muted())),
                ),
        )
        .child(section_label("Updates"))
        .child(row().gap(10.0).items_center().children(action).child(text(status).font(th::SMALL).color(th::muted()).wrap().shrink()))
        .children(match &s.update {
            U::Available(r) if !r.notes.trim().is_empty() => Some(
                col()
                    .w_full()
                    .gap(6.0)
                    .child(text(r.notes.trim().chars().take(600).collect::<String>()).font(th::SMALL.lh(18.0)).color(th::muted()).wrap())
                    .children((!r.url.is_empty()).then(|| {
                        let url = r.url.clone();
                        text("Read the release notes on GitHub").font(th::SMALL).color(th::accent()).cursor(Cursor::Pointer).on_press(move |_: &mut State, tx: &mut Tx| {
                            let _ = tx.open_url(&url);
                        })
                    })),
            ),
            _ => None,
        })
        .child(switch_row("set-updates", "Check for updates automatically", "Kept asks GitHub for a new release when it starts and every few hours, and tells you when there is one. Nothing is installed without you.", s.settings.check_updates, true, |s: &mut State, _| {
            s.settings.check_updates = !s.settings.check_updates;
            s.save_settings();
        }))
        .child(section_label("Install"))
        .child(
            text(if installed_here {
                match crate::install::app_bundle() {
                    Some(app) => format!("Kept runs from {}. To remove it, move it to the Bin; your libraries stay.", app.display()),
                    None => format!("Kept is installed for this Windows account in {}. Remove it from Settings › Apps like any app; your libraries stay.", crate::install::install_dir().display()),
                }
            } else if dev_build {
                format!("This is a development build, running from {}. It doesn't update itself; the installed Kept does.", std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.display().to_string())).unwrap_or_default())
            } else {
                if crate::os::MAC { "Move Kept.app into Applications and open it from there to get updates.".to_string() } else { "Kept isn't installed on this PC yet. Install it to add it to the Start menu and Settings › Apps, and to get updates.".to_string() }
            })
            .font(th::SMALL.lh(18.0))
            .color(th::muted())
            .wrap(),
        )
        .children((!installed_here && !dev_build && !crate::os::MAC).then(|| {
            row().child(button("install", "Install Kept", true, |s: &mut State, tx: &mut Tx| {
                let r = crate::install::install();
                match r {
                    Ok(exe) => {
                        s.toast("Installed. Starting the installed Kept…", tx);
                        let _ = exe;
                        crate::install::relaunch_installed();
                        tx.quit();
                    }
                    Err(e) => s.toast(format!("Couldn't install: {e}"), tx),
                }
            }))
        }))
}

static KEPT_MARK: rune::Icon = rune::Icon {
    name: "kept-mark",
    view: 64.0,
    body: r##"<defs><linearGradient id="km" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffd23f"/><stop offset="1" stop-color="#ff9f0a"/></linearGradient></defs><rect width="64" height="64" rx="14.5" fill="url(#km)"/><g fill="#1b1b1b"><path d="M15 12h12a3 3 0 0 1 3 3v37l-9-5.6-9 5.6V15a3 3 0 0 1 3-3Z"/><rect x="33" y="12" width="19" height="16" rx="3"/><rect x="33" y="31" width="19" height="21" rx="3"/></g>"##,
};

/// The dialog that says a new Kept is out: update now or later. Update now downloads and
/// installs it, then Kept restarts by itself into the new version.
fn update_card(s: &State) -> El {
    use super::UpdateState as U;
    let current = env!("CARGO_PKG_VERSION");
    let (title, sub) = match &s.update {
        U::Available(r) => (format!("Kept {} is here", r.version), format!("You have {current}. Updating takes a few seconds, and Kept restarts by itself when it's done.")),
        U::Installing if s.update_progress >= 0.999 => ("Installing…".to_string(), "Kept restarts by itself in a moment.".to_string()),
        U::Installing => (format!("Downloading the update… {}%", (s.update_progress * 100.0).round() as i32), "Kept installs it and restarts by itself when it's done.".to_string()),
        U::Ready(v) => (format!("Kept {v} is installed"), "Kept couldn't restart itself. Restart it to start using the new version.".to_string()),
        U::Failed(e) => ("Couldn't update".to_string(), e.clone()),
        _ => (String::new(), String::new()),
    };
    // What's new: the release notes' paragraphs, without headings.
    let notes: Vec<String> = match &s.update {
        U::Available(r) => r.notes.split("\n\n").map(str::trim).filter(|p| !p.is_empty() && !p.starts_with('#')).take(4).map(|p| p.replace('\n', " ")).collect(),
        _ => Vec::new(),
    };
    let url = match &s.update {
        U::Available(r) => r.url.clone(),
        _ => String::new(),
    };
    let available = matches!(s.update, U::Available(_));
    let busy = matches!(s.update, U::Installing);
    let buttons: Vec<El> = match &s.update {
        U::Available(_) => vec![
            button("upd-later", "Later", false, |s: &mut State, _| actions::later_update(s)),
            button("upd-now", "Update now", true, |s: &mut State, _| actions::install_update(s)),
        ],
        U::Ready(_) => vec![
            button("upd-later", "Later", false, |s: &mut State, _| s.update_card = false),
            button("upd-restart-now", "Restart Kept", true, |_: &mut State, tx: &mut Tx| {
                crate::install::relaunch();
                tx.quit();
            }),
        ],
        U::Failed(_) => vec![
            button("upd-close", "Close", false, |s: &mut State, _| s.update_card = false),
            button("upd-retry", "Try again", true, |s: &mut State, _| actions::check_updates(s, true)),
        ],
        _ => vec![],
    };
    // Dismissing (×, Esc or a click outside) is "Later"; nothing dismisses it mid-install.
    let dismiss = |s: &mut State| match s.update {
        super::UpdateState::Available(_) => actions::later_update(s),
        super::UpdateState::Installing => {}
        _ => s.update_card = false,
    };
    let notes_el = (!notes.is_empty()).then(|| {
        let mut c = col().key("upd-notes").w_full().max_h(180.0).gap(8.0).padding(14.0).radius(10.0).fill(th::field());
        let mut left = 520usize;
        for n in notes {
            if left == 0 {
                break;
            }
            let shown: String = if n.chars().count() > left { format!("{}…", n.chars().take(left).collect::<String>().trim_end()) } else { n.clone() };
            left = left.saturating_sub(n.chars().count());
            c = c.child(text(shown).font(th::SMALL.lh(19.0)).color(th::text()).wrap());
        }
        c.scroll(ScrollSpec::default())
    });
    let card = col()
        .key("update-dialog")
        .w(460.0)
        .padding(24.0)
        .gap(18.0)
        .radius(18.0)
        .fill(Color::srgb(0x222222))
        .border(1.0, Color::srgba(0xffffff14))
        .shadow(24.0, 64.0, Color::srgba(0x000000b3))
        .modal(true, dismiss)
        .on_escape(move |s: &mut State, _| dismiss(s))
        .child(
            row()
                .w_full()
                .gap(14.0)
                .items_start()
                .child(el().size(48.0, 48.0).child(icon(&KEPT_MARK, 48.0)))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(4.0)
                        .child(text(title).font(TextStyle::new(17.0, 650.0)).color(th::text()).wrap())
                        .child(text(sub).font(th::SMALL.lh(18.0)).color(th::muted()).wrap()),
                )
                .children((!busy).then(|| icon_btn("upd-x", &ic::CLOSE, if available { "Later" } else { "Close" }, false, move |s: &mut State, _| dismiss(s)))),
        )
        .children(notes_el)
        .children(busy.then(|| el().key("upd-progress").w_full().h(4.0).radius(2.0).fill(th::field()).child(el().w((412.0 * s.update_progress.clamp(0.02, 1.0)).round()).h(4.0).radius(2.0).fill(th::accent()))))
        .children((!buttons.is_empty() || !url.is_empty()).then(|| {
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .children((!url.is_empty()).then(|| {
                    text("Release notes").font(th::SMALL_M).color(th::accent()).cursor(Cursor::Pointer).on_press(move |_: &mut State, tx: &mut Tx| {
                        let _ = tx.open_url(&url);
                    })
                }))
                .child(el().grow(1.0))
                .children(buttons)
        }));
    full().key("update-scrim").fill(Color::srgba(0x000000b8)).center().child(card)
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
        Kind::Audio => &ic::AUDIO,
    }
}

/// The open pop-up or context menu, in Kept's colours. Rune hands each menu over (see
/// `in_window_popup_menus`), so they all share this look: right-click menus, the filter
/// pickers and the library menu.
fn menu(req: &rune::PopupMenuRequest, out: &mut Vec<El>) {
    use rune_kit_core::{Kit, Menu, MenuCheckPlacement, PaletteSeed};
    thread_local! {
        static KIT: Kit = {
            let mut k = Kit::from_palette(PaletteSeed { bg: th::raised(), fg: th::text(), accent: th::accent() });
            // A soft drop shadow lifts the menu off busy thumbnails.
            let lift = vec![
                rune::Shadow { y: 8.0, blur: 28.0, color: Color::srgba(0x00000099), ..Default::default() },
                rune::Shadow { y: 1.0, blur: 3.0, color: Color::srgba(0x00000066), ..Default::default() },
            ];
            k.elevation.floating = lift.clone();
            k.elevation.md = lift;
            k
        };
    }
    KIT.with(|kit| {
        Menu::from_popup_menu("popup", req, |s: &mut State, picked, tx: &mut Tx| {
            s.menu = None;
            tx.resolve_popup_menu(picked);
        })
        .surface_fill(th::raised())
        .border_color(th::line_strong())
        .check_placement(MenuCheckPlacement::Trailing)
        .check_color(th::accent())
        .padding(5.0)
        .build_overlay(kit, out);
    });
}
