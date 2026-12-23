//! The media worker: builds thumbnails, reads dimensions and extracts colour palettes off the
//! UI thread. Videos use `ffmpeg`/`ffprobe` when they are on PATH.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;

use image::{DynamicImage, GenericImageView, ImageReader};

use crate::library::Store;
use crate::model::{Kind, Swatch};

pub const THUMB_MAX: u32 = 720;

pub fn start(store: &Store) {
    let (tx, rx) = mpsc::channel::<String>();
    store.set_media_queue(tx);
    // Two workers share the queue.
    let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
    for n in 0..2 {
        let store = store.clone();
        let rx = rx.clone();
        std::thread::Builder::new()
            .name(format!("kept-media-{n}"))
            .spawn(move || {
                loop {
                    let id = {
                        let rx = rx.lock().unwrap_or_else(|e| e.into_inner());
                        match rx.recv() {
                            Ok(id) => id,
                            Err(_) => return,
                        }
                    };
                    process(&store, &id);
                }
            })
            .ok();
    }
    // Anything left unprocessed by an earlier run.
    let pending: Vec<String> = {
        let lib = store.lock();
        lib.data
            .items
            .iter()
            .filter(|it| it.file.is_some() && it.thumb.is_none() && !it.thumb_failed && matches!(it.kind, Kind::Image | Kind::Video))
            .map(|it| it.id.clone())
            .collect()
    };
    for id in pending {
        store.process(&id);
    }
}

struct Result_ {
    thumb: Option<String>,
    width: u32,
    height: u32,
    duration: f64,
    palette: Vec<Swatch>,
    failed: bool,
}

pub fn process(store: &Store, id: &str) {
    let (kind, ext, file, thumb_src, root) = {
        let lib = store.lock();
        let Some(it) = lib.get(id) else { return };
        (it.kind, it.ext.clone(), lib.file_path(it), it.thumb.as_ref().filter(|t| t.contains(".src.")).map(|t| lib.abs(t)), lib.root.clone())
    };
    let thumbs = root.join("thumbs");
    let r = match (kind, file, thumb_src) {
        // A link or page screenshot: shrink it and take its palette.
        (_, _, Some(src)) => image_job(&src, &thumbs, id, false),
        (Kind::Image, Some(f), _) if ext == "svg" => svg_job(&f),
        (Kind::Image, Some(f), _) => image_job(&f, &thumbs, id, true),
        (Kind::Video, Some(f), _) => video_job(&f, &thumbs, id),
        _ => return,
    };
    {
        let mut lib = store.lock();
        let rel = r.thumb.as_ref().map(|p| format!("thumbs/{p}"));
        if let Some(it) = lib.get_mut(id) {
            if let Some(rel) = rel {
                it.thumb = Some(rel);
            }
            if it.kind != Kind::Link {
                if r.width > 0 {
                    it.width = r.width;
                    it.height = r.height;
                }
                if r.duration > 0.0 {
                    it.duration = r.duration;
                }
            } else if it.width == 0 && r.width > 0 {
                it.width = r.width;
                it.height = r.height;
            }
            if !r.palette.is_empty() {
                it.palette = r.palette;
            }
            it.thumb_failed = r.failed;
        }
        lib.touch();
    }
    store.changed();
}

fn open_image(path: &Path) -> Option<DynamicImage> {
    let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut reader = reader;
    reader.no_limits();
    reader.decode().ok()
}

fn image_job(src: &Path, thumbs: &Path, id: &str, original: bool) -> Result_ {
    let Some(img) = open_image(src) else {
        return Result_ { thumb: None, width: 0, height: 0, duration: 0.0, palette: Vec::new(), failed: original };
    };
    let (w, h) = img.dimensions();
    let small = if w.max(h) > THUMB_MAX { img.thumbnail(THUMB_MAX, THUMB_MAX) } else { img.clone() };
    let has_alpha = small.color().has_alpha() && small.to_rgba8().pixels().any(|p| p.0[3] < 250);
    let name = if has_alpha { format!("{id}.png") } else { format!("{id}.jpg") };
    let out = thumbs.join(&name);
    let saved = if has_alpha {
        small.to_rgba8().save(&out).is_ok()
    } else {
        let rgb = small.to_rgb8();
        std::fs::File::create(&out)
            .ok()
            .map(std::io::BufWriter::new)
            .and_then(|mut f| image::codecs::jpeg::JpegEncoder::new_with_quality(&mut f, 86).encode_image(&rgb).ok())
            .is_some()
    };
    let palette = palette_of(&small);
    Result_ {
        thumb: saved.then_some(name),
        width: w,
        height: h,
        duration: 0.0,
        palette,
        failed: !saved && original,
    }
}

fn svg_job(src: &Path) -> Result_ {
    // Rune rasterises SVG itself; read the intrinsic size for layout.
    let text = std::fs::read_to_string(src).unwrap_or_default();
    let (w, h) = svg_size(&text).unwrap_or((512, 512));
    Result_ { thumb: None, width: w, height: h, duration: 0.0, palette: Vec::new(), failed: false }
}

fn svg_size(svg: &str) -> Option<(u32, u32)> {
    let open = svg.find("<svg")?;
    let tag = &svg[open..open + svg[open..].find('>')?];
    let attr = |name: &str| -> Option<String> {
        let at = tag.find(&format!(" {name}=")).or_else(|| tag.find(&format!("\n{name}=")))?;
        let rest = &tag[at + name.len() + 2..];
        let q = rest.chars().next()?;
        let end = rest[1..].find(q)?;
        Some(rest[1..1 + end].to_string())
    };
    let num = |s: &str| s.trim_end_matches("px").trim().parse::<f32>().ok();
    if let (Some(w), Some(h)) = (attr("width").and_then(|w| num(&w)), attr("height").and_then(|h| num(&h))) {
        return Some((w.max(1.0) as u32, h.max(1.0) as u32));
    }
    let vb = attr("viewBox")?;
    let v: Vec<f32> = vb.split([' ', ',']).filter_map(|p| p.parse().ok()).collect();
    (v.len() == 4).then(|| (v[2].max(1.0) as u32, v[3].max(1.0) as u32))
}

pub fn ffmpeg() -> Option<PathBuf> {
    static FOUND: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    FOUND
        .get_or_init(|| {
            let ok = |p: &Path| {
                let mut c = Command::new(p);
                c.arg("-version");
                hide_window(&mut c);
                c.output().map(|o| o.status.success()).unwrap_or(false)
            };
            let name = PathBuf::from("ffmpeg");
            ok(&name).then_some(name)
        })
        .clone()
}

#[cfg(windows)]
fn hide_window(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}
#[cfg(not(windows))]
fn hide_window(_: &mut Command) {}

fn video_job(src: &Path, thumbs: &Path, id: &str) -> Result_ {
    let mut r = Result_ { thumb: None, width: 0, height: 0, duration: 0.0, palette: Vec::new(), failed: true };
    let Some(ff) = ffmpeg() else { return r };
    // Duration and size from ffmpeg's own banner (ffprobe may be missing).
    let mut probe = Command::new(&ff);
    probe.arg("-hide_banner").arg("-i").arg(src);
    hide_window(&mut probe);
    if let Ok(out) = probe.output() {
        let text = String::from_utf8_lossy(&out.stderr);
        if let Some(d) = text.split("Duration: ").nth(1) {
            let hms: Vec<f64> = d.split(',').next().unwrap_or("").split(':').filter_map(|p| p.trim().parse().ok()).collect();
            if hms.len() == 3 {
                r.duration = hms[0] * 3600.0 + hms[1] * 60.0 + hms[2];
            }
        }
        if let Some(line) = text.lines().find(|l| l.contains("Video:")) {
            for tok in line.split([',', ' ']) {
                if let Some((w, h)) = tok.split_once('x')
                    && let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>())
                    && w > 15
                    && h > 15
                {
                    r.width = w;
                    r.height = h;
                    break;
                }
            }
        }
    }
    let at = if r.duration > 0.0 { (r.duration * 0.15).min(1.5) } else { 0.5 };
    let name = format!("{id}.jpg");
    let out = thumbs.join(&name);
    let mut cmd = Command::new(&ff);
    cmd.args(["-y", "-loglevel", "error", "-ss", &format!("{at:.2}"), "-i"])
        .arg(src)
        .args(["-frames:v", "1", "-vf", &format!("scale='min({THUMB_MAX},iw)':-2"), "-q:v", "3"])
        .arg(&out);
    hide_window(&mut cmd);
    if cmd.status().map(|s| s.success()).unwrap_or(false) && out.exists() {
        if let Some(img) = open_image(&out) {
            r.palette = palette_of(&img);
            if r.width == 0 {
                (r.width, r.height) = img.dimensions();
            }
        }
        r.thumb = Some(name);
        r.failed = false;
    }
    r
}

/// Up to six dominant colours, by 4-bit-per-channel buckets merged by distance.
pub fn palette_of(img: &DynamicImage) -> Vec<Swatch> {
    let small = img.thumbnail(64, 64).to_rgba8();
    let mut buckets: std::collections::HashMap<u16, (u64, u64, u64, u64)> = std::collections::HashMap::new();
    let mut total = 0u64;
    for p in small.pixels() {
        let [r, g, b, a] = p.0;
        if a < 128 {
            continue;
        }
        let key = ((r as u16 >> 4) << 8) | ((g as u16 >> 4) << 4) | (b as u16 >> 4);
        let e = buckets.entry(key).or_default();
        e.0 += r as u64;
        e.1 += g as u64;
        e.2 += b as u64;
        e.3 += 1;
        total += 1;
    }
    if total == 0 {
        return Vec::new();
    }
    let mut v: Vec<([f32; 3], u64)> = buckets
        .values()
        .map(|&(r, g, b, n)| ([r as f32 / n as f32, g as f32 / n as f32, b as f32 / n as f32], n))
        .collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.1));
    let mut picked: Vec<([f32; 3], u64)> = Vec::new();
    for (c, n) in v {
        if let Some(p) = picked.iter_mut().find(|(pc, _)| dist(*pc, c) < 42.0) {
            p.1 += n;
        } else if picked.len() < 6 {
            picked.push((c, n));
        }
    }
    picked.sort_by_key(|e| std::cmp::Reverse(e.1));
    picked
        .into_iter()
        .filter(|(_, n)| *n as f32 / total as f32 > 0.015)
        .map(|(c, n)| Swatch {
            hex: format!("#{:02x}{:02x}{:02x}", c[0] as u8, c[1] as u8, c[2] as u8),
            ratio: n as f32 / total as f32,
        })
        .collect()
}

pub fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    // Weighted RGB distance ("redmean"), close enough to perceptual for swatches.
    let rm = (a[0] + b[0]) / 2.0;
    let dr = a[0] - b[0];
    let dg = a[1] - b[1];
    let db = a[2] - b[2];
    (((512.0 + rm) * dr * dr) / 256.0 + 4.0 * dg * dg + ((767.0 - rm) * db * db) / 256.0).sqrt()
}

pub fn parse_hex(hex: &str) -> Option<[f32; 3]> {
    let h = hex.trim().trim_start_matches('#');
    let h = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect::<String>() } else { h.to_string() };
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(&h, 16).ok()?;
    Some([((v >> 16) & 255) as f32, ((v >> 8) & 255) as f32, (v & 255) as f32])
}
