//! The media worker: builds thumbnails and previews, reads dimensions and extracts colour
//! palettes and hashes off the UI thread. Video goes through Windows' own decoders (with `ffmpeg`
//! as a fallback when it is on PATH); PSD, RAW, PDF, zip-based design files and audio have
//! readers here; anything else gets the thumbnail Explorer (or Quick Look, on a Mac) would show.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;

use image::{DynamicImage, GenericImageView, ImageReader};

use crate::library::Store;
use crate::model::{Kind, Swatch};

pub const THUMB_MAX: u32 = 720;
/// Longest side of the large preview Quick Look shows for formats it can't draw itself.
pub const PREVIEW_MAX: u32 = 2048;

/// Tell the window about a finished item. During a burst (an import, the backlog after an
/// Eagle import) results go out together every 150 ms: each one makes a big library re-run its
/// query and counts, which would otherwise happen on every frame.
fn publish(store: &Store) {
    if !store.media_done() {
        store.lock().touch();
        store.changed();
    }
}

pub fn start(store: &Store) {
    let epoch = store.bump_generation();
    crate::ai::watch(store);
    start_ocr(store, epoch);
    let (tx, rx) = mpsc::channel::<String>();
    store.set_media_queue(tx);
    let (ptx, prx) = mpsc::channel::<()>();
    store.set_media_done(ptx);
    {
        let store = store.clone();
        std::thread::Builder::new()
            .name("kept-media-publish".into())
            .spawn(move || {
                // Blocks (no CPU) until a result arrives, then gathers what follows for a moment.
                while prx.recv().is_ok() {
                    std::thread::sleep(std::time::Duration::from_millis(150));
                    while prx.try_recv().is_ok() {}
                    if store.generation() != epoch {
                        return;
                    }
                    store.lock().touch();
                    store.changed();
                }
            })
            .ok();
    }
    // Workers share the queue: as many as the machine has cores to spare, leaving two for the
    // window and the rest of the system, between two and six.
    // `KEPT_MEDIA_WORKERS` sets the number, for measuring.
    let spare = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).saturating_sub(2).clamp(2, 6);
    let workers = std::env::var("KEPT_MEDIA_WORKERS").ok().and_then(|v| v.parse::<usize>().ok()).filter(|n| (1..=32).contains(n)).unwrap_or(spare);
    let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
    for n in 0..workers {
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
                    if store.generation() != epoch {
                        return;
                    }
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
            .filter(|it| {
                (it.file.is_some() && it.thumb.is_none() && !it.thumb_failed && it.kind != Kind::Note)
                    // 3D models saved before Kept drew its own thumbnails.
                    || (it.file.is_some() && crate::model3d::is_model(&it.ext) && !it.thumb.as_deref().is_some_and(|t| t.contains(".m3d.")))
            })
            .map(|it| it.id.clone())
            .collect()
    };
    for id in pending {
        store.process(&id);
    }
    // Content and picture hashes for items added before Kept kept them, at low priority.
    let store = store.clone();
    std::thread::Builder::new()
        .name("kept-hashes".into())
        .spawn(move || backfill_hashes(&store, epoch))
        .ok();
}

fn backfill_hashes(store: &Store, epoch: u64) {
    // Wait briefly so initial UI paint / startup never contends with the 100k-item scan.
    for _ in 0..6 {
        if store.generation() != epoch {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    if store.generation() != epoch {
        return;
    }
    let todo: Vec<(String, Option<PathBuf>, Option<PathBuf>, bool, bool)> = {
        let lib = store.lock();
        lib.data
            .items
            .iter()
            .filter(|it| (it.file.is_some() && it.hash.is_empty()) || (it.dhash.is_empty() && it.thumb.is_some()))
            .map(|it| {
                let thumb = lib.thumb_path(it);
                (it.id.clone(), lib.file_path(it), thumb, it.hash.is_empty(), it.dhash.is_empty())
            })
            .collect()
    };
    // Hashes change nothing on screen except the Duplicates count, so tell the UI in batches
    // every couple of seconds rather than once per item: a per-item bump would requery a big
    // library on every frame while this runs.
    let mut pending = 0usize;
    let mut last = std::time::Instant::now();
    let flush = |pending: &mut usize| {
        if *pending > 0 && store.generation() == epoch {
            store.lock().touch();
            store.changed();
            *pending = 0;
        }
    };
    for (id, file, thumb, need_hash, need_dhash) in todo {
        if store.generation() != epoch {
            return;
        }
        let hash = if need_hash { file.as_deref().and_then(|f| file_hash(f).ok()) } else { None };
        let dhash = if need_dhash { thumb.as_deref().and_then(open_image).map(|i| dhash_of(&i)) } else { None };
        if hash.is_none() && dhash.is_none() {
            continue;
        }
        if store.generation() != epoch {
            return;
        }
        {
            let mut lib = store.lock();
            if let Some(h) = &hash {
                lib.note_hash(&id, h);
            }
            if let Some(it) = lib.get_mut(&id)
                && let Some(d) = dhash
            {
                it.dhash = d;
            }
        }
        pending += 1;
        if last.elapsed() > std::time::Duration::from_secs(2) {
            flush(&mut pending);
            last = std::time::Instant::now();
        }
    }
    flush(&mut pending);
}

/// xxh3-128 of a file's bytes, as hex.
pub fn file_hash(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = xxhash_rust::xxh3::Xxh3::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:032x}", h.digest128()))
}

pub fn bytes_hash(bytes: &[u8]) -> String {
    format!("{:032x}", xxhash_rust::xxh3::xxh3_128(bytes))
}

/// A 64-bit difference hash: each bit says whether a pixel of a 9×8 grey thumbnail is brighter
/// than its right neighbour. Near-identical pictures differ in a few bits.
pub fn dhash_of(img: &DynamicImage) -> String {
    let g = img.resize_exact(9, 8, image::imageops::FilterType::Triangle).to_luma8();
    // A flat picture (a blank canvas, a 1×1 placeholder) hashes to all zeros, which sits a few
    // bits from any simple image; leave it out of "similar" instead. "-" marks it as done so
    // the backfill doesn't try again.
    let (lo, hi) = g.pixels().fold((255u8, 0u8), |(lo, hi), p| (lo.min(p.0[0]), hi.max(p.0[0])));
    if img.width() < 8 || img.height() < 8 || hi.saturating_sub(lo) < 10 {
        return "-".to_string();
    }
    let mut bits = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            bits = (bits << 1) | u64::from(g.get_pixel(x, y).0[0] > g.get_pixel(x + 1, y).0[0]);
        }
    }
    format!("{bits:016x}")
}

/// Parse a non-flat 64-bit difference hash from hex.
#[inline]
pub fn parse_dhash(s: &str) -> Option<u64> {
    if s.len() != 16 {
        return None;
    }
    let v = u64::from_str_radix(s, 16).ok()?;
    (v != 0).then_some(v)
}

/// Bits that differ between two difference hashes; `None` when either is missing.
pub fn dhash_distance(a: &str, b: &str) -> Option<u32> {
    let (a, b) = (parse_dhash(a)?, parse_dhash(b)?);
    Some((a ^ b).count_ones())
}

#[derive(Default)]
struct Result_ {
    thumb: Option<String>,
    preview: Option<String>,
    width: u32,
    height: u32,
    duration: f64,
    pages: u32,
    palette: Vec<Swatch>,
    dhash: String,
    failed: bool,
}

impl Result_ {
    fn failed() -> Result_ {
        Result_ { failed: true, ..Default::default() }
    }
}

pub fn process(store: &Store, id: &str) {
    let (kind, ext, file, thumb_src, root, need_hash) = {
        let lib = store.lock();
        let Some(it) = lib.get(id) else { return };
        (
            it.kind,
            it.ext.clone(),
            lib.file_path(it),
            it.thumb.as_ref().filter(|t| t.contains(".src.")).map(|t| lib.abs(t)),
            lib.root.clone(),
            it.hash.is_empty() && it.file.is_some(),
        )
    };
    let thumbs = root.join("thumbs");
    let started = std::time::Instant::now();
    let r = match (kind, file.as_deref(), thumb_src) {
        // A link or page screenshot: shrink it and take its palette.
        (_, _, Some(src)) => image_job(&src, "", &thumbs, id, false),
        (Kind::Image, Some(f), _) if ext == "svg" => svg_job(f),
        // Kept's own readers first: PSD skips the layers, and RAW takes the camera's full-size
        // preview (a generic TIFF reader would find only the tiny thumbnail in front of it).
        (Kind::Image, Some(f), _) if matches!(ext.as_str(), "psd" | "psb") || RAW_EXTS.contains(&ext.as_str()) => document_job(f, &ext, &thumbs, id),
        (Kind::Image, Some(f), _) => {
            let r = image_job(f, &ext, &thumbs, id, true);
            if r.failed { document_job(f, &ext, &thumbs, id) } else { r }
        }
        (Kind::Video, Some(f), _) => video_job(f, &thumbs, id),
        (Kind::Audio, Some(f), _) => audio_job(f, &thumbs, id),
        (Kind::File, Some(f), _) => document_job(f, &ext, &thumbs, id),
        _ => return,
    };
    let worked = started.elapsed();
    let hash = if need_hash { file.as_deref().and_then(|f| file_hash(f).ok()) } else { None };
    if timing() {
        let hashed = started.elapsed() - worked;
        eprintln!("media {:>7.1} ms  hash {:>6.1} ms  {ext:<5} {}x{}{}", worked.as_secs_f64() * 1e3, hashed.as_secs_f64() * 1e3, r.width, r.height, if r.failed { "  FAILED" } else { "" });
    }
    {
        let mut lib = store.lock();
        if let Some(h) = &hash {
            lib.note_hash(id, h);
        }
        let rel = r.thumb.as_ref().map(|p| format!("thumbs/{p}"));
        if let Some(it) = lib.get_mut(id) {
            if let Some(rel) = rel {
                it.thumb = Some(rel);
            }
            if let Some(p) = &r.preview {
                it.preview = Some(format!("thumbs/{p}"));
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
            if r.pages > 0 {
                it.pages = r.pages;
            }
            if !r.palette.is_empty() {
                it.palette = r.palette;
            }
            if !r.dhash.is_empty() {
                it.dhash = r.dhash;
            }
            it.thumb_failed = r.failed;
        }
    }
    publish(store);
}

/// `KEPT_TIMING` logs how long each item took.
pub fn timing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KEPT_TIMING").is_some())
}

/// Decode a picture, upright by its EXIF orientation.
fn open_image(path: &Path) -> Option<DynamicImage> {
    let mut reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    reader.no_limits();
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = image::ImageDecoder::orientation(&mut decoder).ok();
    let mut img = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    Some(img)
}

/// Formats Windows decodes and scales faster than Kept's own readers: JPEG shrinks while it
/// decodes, WebP and PNG use WIC's SIMD decoder + Fant scaler, and HEIC, AVIF and JPEG XR need
/// Windows' codecs anyway.
const WIC_FIRST: [&str; 14] = ["jpg", "jpeg", "jpe", "jfif", "png", "bmp", "webp", "heic", "heif", "hif", "avif", "jxr", "wdp", "hdp"];

/// A picture for a thumbnail, at least `min_side` on its longest side when it is that big,
/// upright, with its full upright size.
fn open_picture(path: &Path, ext: &str, min_side: u32) -> Option<(DynamicImage, (u32, u32))> {
    #[cfg(windows)]
    let wic = || crate::wicimage::decode(crate::wicimage::Source::File(path), min_side).map(|d| (d.img, d.full));
    // ImageIO, for what Kept's readers don't know (HEIC, AVIF, RAW…).
    #[cfg(target_os = "macos")]
    let wic = || crate::macos::decode(path, min_side);
    #[cfg(not(any(windows, target_os = "macos")))]
    let wic = || None;
    let own = || open_image(path).map(|i| {
        let dims = i.dimensions();
        (i, dims)
    });
    if cfg!(windows) && WIC_FIRST.contains(&ext) { wic().or_else(own) } else { own().or_else(wic) }
}

/// Shrink `img` so its longest side is at most `max`, using WIC's SIMD Fant scaler on Windows.
fn shrink(img: &DynamicImage, max: u32) -> DynamicImage {
    #[cfg(windows)]
    if let Some(scaled) = crate::wicimage::scale(img, max) {
        return scaled;
    }
    img.thumbnail(max, max)
}

/// Whether `img` actually uses transparency (any pixel with alpha < 250), without cloning.
fn has_real_alpha(img: &DynamicImage) -> bool {
    if !img.color().has_alpha() {
        return false;
    }
    if let Some(rgba) = img.as_rgba8() {
        return rgba.as_raw().chunks_exact(4).any(|p| p[3] < 250);
    }
    img.to_rgba8().as_raw().chunks_exact(4).any(|p| p[3] < 250)
}

/// Write `img` (shrunk to `max` on its longest side) as `<stem>.jpg`, or `.png` when it has
/// real transparency. Returns the file name.
fn write_image(img: &DynamicImage, dir: &Path, stem: &str, max: u32) -> Option<String> {
    let (w, h) = img.dimensions();
    let owned = (w.max(h) > max).then(|| shrink(img, max));
    let small = owned.as_ref().unwrap_or(img);
    let has_alpha = has_real_alpha(small);
    let name = if has_alpha { format!("{stem}.png") } else { format!("{stem}.jpg") };
    let out = dir.join(&name);
    let saved = if has_alpha {
        match small.as_rgba8() {
            Some(rgba) => rgba.save(&out).is_ok(),
            None => small.to_rgba8().save(&out).is_ok(),
        }
    } else {
        #[cfg(windows)]
        // 92: clean edges on type and UI shots, which designers look at closely.
        let wic_ok = crate::wicimage::encode_jpeg(small, 0.92, &out);
        #[cfg(not(windows))]
        let wic_ok = false;
        wic_ok || {
            let rgb = small.to_rgb8();
            std::fs::File::create(&out)
                .ok()
                .map(std::io::BufWriter::new)
                .and_then(|mut f| image::codecs::jpeg::JpegEncoder::new_with_quality(&mut f, 92).encode_image(&rgb).ok())
                .is_some()
        }
    };
    saved.then_some(name)
}

fn image_job(src: &Path, ext: &str, thumbs: &Path, id: &str, original: bool) -> Result_ {
    let Some((img, (w, h))) = open_picture(src, ext, THUMB_MAX) else {
        return Result_ { failed: original, ..Default::default() };
    };
    // A decoder that shrinks while decoding hands back `<= THUMB_MAX` already.
    let small = if img.width().max(img.height()) > THUMB_MAX { shrink(&img, THUMB_MAX) } else { img };
    let thumb = write_image(&small, thumbs, id, THUMB_MAX);
    Result_ {
        failed: thumb.is_none() && original,
        thumb,
        width: w,
        height: h,
        palette: palette_of(&small),
        dhash: dhash_of(&small),
        ..Default::default()
    }
}

/// A picture Kept made from a file it can't show directly: keep a thumbnail and, for Quick
/// Look, a large preview.
fn picture_result(img: DynamicImage, thumbs: &Path, id: &str, dims: Option<(u32, u32)>) -> Result_ {
    let (w, h) = dims.unwrap_or_else(|| img.dimensions());
    let big = if img.width().max(img.height()) > PREVIEW_MAX { shrink(&img, PREVIEW_MAX) } else { img };
    let preview = (big.width().max(big.height()) > THUMB_MAX).then(|| write_image(&big, thumbs, &format!("{id}.preview"), PREVIEW_MAX)).flatten();
    let small = if big.width().max(big.height()) > THUMB_MAX { shrink(&big, THUMB_MAX) } else { big };
    let thumb = write_image(&small, thumbs, id, THUMB_MAX);
    Result_ {
        failed: thumb.is_none(),
        thumb,
        preview,
        width: w,
        height: h,
        palette: palette_of(&small),
        dhash: dhash_of(&small),
        ..Default::default()
    }
}

/// Design files, documents, RAW photos, fonts and anything else: Kept's own readers first, then
/// whatever Windows can preview.
fn document_job(src: &Path, ext: &str, thumbs: &Path, id: &str) -> Result_ {
    match ext {
        "psd" | "psb" => {
            if let Some((img, dims)) = crate::psdread::composite(src, PREVIEW_MAX).map(|(i, d)| (DynamicImage::ImageRgba8(i), d)).or_else(|| psd_image(src)) {
                return picture_result(img, thumbs, id, Some(dims));
            }
        }
        "pdf" | "ai" => {
            if let Some((img, pages)) = pdf_first_page(src, PREVIEW_MAX) {
                let mut r = picture_result(DynamicImage::ImageRgba8(img), thumbs, id, None);
                r.pages = pages;
                return r;
            }
        }
        e if RAW_EXTS.contains(&e) => {
            if let Some((img, dims)) = raw_preview(src) {
                return picture_result(img, thumbs, id, dims);
            }
        }
        e if crate::model3d::is_model(e) => {
            // Drawn by Kept itself, from the same angle Quick Look opens at. The thumbnail's
            // name marks it as Kept's own, so older ones (from Windows) are made again.
            if let Some((img, _)) = crate::model3d::thumbnail(src, e, 1024) {
                let mut r = picture_result(DynamicImage::ImageRgba8(img), thumbs, &format!("{id}.m3d"), None);
                (r.width, r.height) = (0, 0);
                return r;
            }
        }
        "ttf" | "otf" | "ttc" => {
            if let Some(img) = font_specimen(src) {
                let mut r = picture_result(img, thumbs, id, None);
                (r.width, r.height) = (0, 0);
                return r;
            }
        }
        e if ZIP_PREVIEW_EXTS.contains(&e) => {
            if let Some(img) = zip_preview(src) {
                return picture_result(img, thumbs, id, None);
            }
        }
        _ => {}
    }
    if let Some(img) = system_thumbnail(src, PREVIEW_MAX) {
        // Shell thumbnails of documents are a picture of the file, not its pixels: keep its
        // shape for the grid but don't claim it as the file's dimensions.
        let mut r = picture_result(DynamicImage::ImageRgba8(img), thumbs, id, None);
        if !matches!(crate::library::kind_for_ext(ext), Kind::Image) {
            r.width = 0;
            r.height = 0;
        }
        return r;
    }
    Result_::failed()
}

pub const RAW_EXTS: [&str; 14] = ["cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "dng", "orf", "rw2", "raf", "pef", "srw"];
pub const ZIP_PREVIEW_EXTS: [&str; 14] = ["sketch", "kra", "ora", "xd", "procreate", "key", "pages", "numbers", "docx", "pptx", "xlsx", "3mf", "epub", "afdesign"];

fn psd_image(src: &Path) -> Option<(DynamicImage, (u32, u32))> {
    let bytes = std::fs::read(src).ok()?;
    let psd = std::panic::catch_unwind(|| psd::Psd::from_bytes(&bytes).ok()).ok().flatten()?;
    let (w, h) = (psd.width(), psd.height());
    let rgba = std::panic::catch_unwind(|| psd.rgba()).ok()?;
    let img = image::RgbaImage::from_raw(w, h, rgba)?;
    Some((DynamicImage::ImageRgba8(img), (w, h)))
}

/// The biggest JPEG a RAW file carries for previews, upright, decoded no bigger than Quick Look
/// needs. With it, the photo's own size when the file says (TIFF-based RAW formats do).
fn raw_preview(src: &Path) -> Option<(DynamicImage, Option<(u32, u32)>)> {
    let bytes = std::fs::read(src).ok()?;
    let mut best: Option<(u64, usize, (u32, u32))> = None;
    let mut tried = 0;
    // Look for JPEG starts (FF D8 FF Cx..FE).
    let mut i = 0;
    while let Some(k) = bytes[i..].iter().position(|b| *b == 0xFF) {
        let at = i + k;
        if at + 4 >= bytes.len() || tried >= 64 {
            break;
        }
        if bytes[at + 1] == 0xD8 && bytes[at + 2] == 0xFF && matches!(bytes[at + 3], 0xC0..=0xFE) {
            tried += 1;
            if let Some((w, h)) = jpeg_size(&bytes[at..]) {
                let area = w as u64 * h as u64;
                if area > 160 * 120 && best.is_none_or(|(a, _, _)| area > a) {
                    best = Some((area, at, (w, h)));
                }
            }
        }
        i = at + 1;
    }
    let (_, at, (w, h)) = best?;
    #[cfg(windows)]
    let decoded = crate::wicimage::decode(crate::wicimage::Source::Bytes(&bytes[at..]), PREVIEW_MAX).map(|d| d.img);
    #[cfg(not(windows))]
    let decoded = None;
    let mut img = decoded.or_else(|| image::load_from_memory_with_format(&bytes[at..], image::ImageFormat::Jpeg).ok())?;
    // The embedded JPEG usually carries no orientation; the RAW's own TIFF header does.
    let mut full = (w, h);
    if let Some(o) = tiff_orientation(&bytes).and_then(image::metadata::Orientation::from_exif) {
        img.apply_orientation(o);
        if (5..=8).contains(&o.to_exif()) {
            full = (h, w);
        }
    }
    Some((img, Some(full)))
}

/// A JPEG's size from its frame header, without decoding anything.
fn jpeg_size(b: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    while i + 9 < b.len() {
        if b[i] != 0xFF {
            return None;
        }
        let m = b[i + 1];
        if m == 0xFF {
            i += 1;
            continue;
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        // SOF0..SOF15, except DHT (C4), JPG (C8) and DAC (CC).
        if (0xC0..=0xCF).contains(&m) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
            let h = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
            let w = u16::from_be_bytes([b[i + 7], b[i + 8]]) as u32;
            return (w > 0 && h > 0).then_some((w, h));
        }
        if m == 0xDA || len < 2 {
            return None;
        }
        i += 2 + len;
    }
    None
}

/// The orientation tag (274) in the first IFD of a TIFF-based file (NEF, CR2, ARW, DNG, ORF,
/// RW2, PEF and others).
fn tiff_orientation(b: &[u8]) -> Option<u8> {
    let le = match b.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |o: usize| b.get(o..o + 2).map(|s| if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) });
    let u32_at = |o: usize| b.get(o..o + 4).map(|s| if le { u32::from_le_bytes([s[0], s[1], s[2], s[3]]) } else { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) });
    let ifd = u32_at(4)? as usize;
    let n = u16_at(ifd)? as usize;
    (0..n.min(512)).find_map(|e| {
        let at = ifd + 2 + e * 12;
        (u16_at(at)? == 274).then(|| u16_at(at + 8)).flatten().and_then(|v| u8::try_from(v).ok()).filter(|v| (1..=8).contains(v))
    })
}

/// The preview picture inside a zip-based file (Sketch, Krita, Keynote, Office…).
fn zip_preview(src: &Path) -> Option<DynamicImage> {
    let f = std::fs::File::open(src).ok()?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).ok()?;
    let mut best: Option<(u64, usize)> = None;
    for i in 0..z.len() {
        let Ok(e) = z.by_index(i) else { continue };
        let name = e.name().to_ascii_lowercase();
        let pic = name.ends_with(".png") || name.ends_with(".jpg") || name.ends_with(".jpeg");
        let hinted = ["preview", "thumbnail", "mergedimage", "quicklook"].iter().any(|k| name.contains(k));
        if pic && hinted && best.is_none_or(|(n, _)| e.size() > n) {
            best = Some((e.size(), i));
        }
    }
    let (_, i) = best?;
    let mut e = z.by_index(i).ok()?;
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut e, &mut buf).ok()?;
    image::load_from_memory(&buf).ok()
}

/// A specimen card for a font file: a large "Aa", the family name and a pangram.
fn font_specimen(src: &Path) -> Option<DynamicImage> {
    use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
    let bytes = std::fs::read(src).ok()?;
    let font = FontRef::try_from_slice_and_index(&bytes, 0).ok()?;
    let face = ttf_parser::Face::parse(&bytes, 0).ok()?;
    let family = face
        .names()
        .into_iter()
        .filter(|n| n.name_id == ttf_parser::name_id::FULL_NAME || n.name_id == ttf_parser::name_id::FAMILY)
        .find_map(|n| n.to_string())
        .unwrap_or_else(|| src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
    let (w, h) = (720u32, 720u32);
    let mut img = image::RgbaImage::from_pixel(w, h, image::Rgba([0xf5, 0xf4, 0xf0, 255]));
    let mut draw = |text: &str, px: f32, x: f32, baseline: f32, rgb: [u8; 3], max_w: f32| {
        let sf = font.as_scaled(PxScale::from(px));
        let mut pen = x;
        let mut prev = None;
        for ch in text.chars() {
            let gid = sf.glyph_id(ch);
            if let Some(p) = prev {
                pen += sf.kern(p, gid);
            }
            let adv = sf.h_advance(gid);
            if pen + adv > x + max_w {
                break;
            }
            let g = gid.with_scale_and_position(PxScale::from(px), ab_glyph::point(pen, baseline));
            if let Some(o) = font.outline_glyph(g) {
                let b = o.px_bounds();
                o.draw(|gx, gy, c| {
                    let (px_, py_) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                    if px_ >= 0 && py_ >= 0 && (px_ as u32) < w && (py_ as u32) < h {
                        let d = img.get_pixel_mut(px_ as u32, py_ as u32);
                        for k in 0..3 {
                            d.0[k] = (d.0[k] as f32 * (1.0 - c) + rgb[k] as f32 * c) as u8;
                        }
                    }
                });
            }
            pen += adv;
            prev = Some(gid);
        }
    };
    draw("Aa", 300.0, 56.0, 390.0, [0x16, 0x16, 0x16], 620.0);
    draw(&family, 40.0, 60.0, 520.0, [0x16, 0x16, 0x16], 600.0);
    draw("The quick brown fox jumps", 30.0, 60.0, 590.0, [0x6a, 0x6a, 0x66], 600.0);
    draw("ABCDEFGHIJKLM 0123456789", 30.0, 60.0, 636.0, [0x6a, 0x6a, 0x66], 600.0);
    Some(DynamicImage::ImageRgba8(img))
}

fn svg_job(src: &Path) -> Result_ {
    // Rune rasterises SVG itself; read the intrinsic size for layout.
    let text = std::fs::read_to_string(src).unwrap_or_default();
    let (w, h) = svg_size(&text).unwrap_or((512, 512));
    Result_ { width: w, height: h, ..Default::default() }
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

/// A video's filmstrip for scrubbing: evenly spaced frames, 320 px wide each, in a grid of
/// `cols` × `rows` (the shape is in its name, `<id>.sheet<cols>x<rows>.jpg`). Longer videos
/// get more frames, so a pointer moving across a tile (or Quick Look's timeline) steps through
/// them in small, even steps. Windows decodes them, reading the file once; ffmpeg is the
/// fallback for files Windows can't open.
pub fn make_strip(src: &Path, duration: f64, thumbs: &Path, id: &str) -> Option<String> {
    if duration <= 0.0 {
        return None;
    }
    let (cols, rows) = crate::model::sheet_shape(duration);
    let n = cols * rows;
    let times: Vec<f64> = (0..n).map(|i| duration * (i as f64 + 0.5) / n as f64).collect();
    let frames = sheet_frames_rune(src, &times).or_else(|| sheet_frames_ffmpeg(src, &times))?;
    let (fw, fh) = frames[0].dimensions();
    let mut sheet = image::RgbImage::new(fw * cols, fh * rows);
    for (i, f) in frames.iter().enumerate().take(n as usize) {
        let f = if f.dimensions() == (fw, fh) { f.clone() } else { image::imageops::resize(f, fw, fh, image::imageops::FilterType::Triangle) };
        let (c, r) = (i as u32 % cols, i as u32 / cols);
        image::imageops::replace(&mut sheet, &f, (c * fw) as i64, (r * fh) as i64);
    }
    let name = format!("{id}.sheet{cols}x{rows}.jpg");
    let file = std::fs::File::create(thumbs.join(&name)).ok()?;
    image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(file), 84).encode_image(&sheet).ok()?;
    // The old one-row strip, if this video had one.
    let _ = std::fs::remove_file(thumbs.join(format!("{id}.strip.jpg")));
    Some(format!("thumbs/{name}"))
}

/// The frames at `times`, decoded by Windows in one pass over the file. Exact frames, not the
/// nearest keyframes: on a clip with keyframes seconds apart those would repeat.
fn sheet_frames_rune(src: &Path, times: &[f64]) -> Option<Vec<image::RgbImage>> {
    let batch = rune::Thumbnails::request(rune::MediaSource::from(src.to_path_buf()))
        .times(times.iter().copied())
        .max_size(320)
        .precision(rune::ThumbnailPrecision::Exact)
        .start();
    batch.wait();
    let mut out = Vec::with_capacity(times.len());
    let mut last: Option<image::RgbImage> = None;
    for f in batch.frames() {
        // A frame that didn't decode (past a damaged spot) repeats the one before it.
        let img = f.pixels().to_rgba().and_then(|(w, h, rgba)| image::RgbaImage::from_raw(w, h, rgba)).map(|i| DynamicImage::ImageRgba8(i).to_rgb8());
        match img.or_else(|| last.clone()) {
            Some(i) => {
                last = Some(i.clone());
                out.push(i);
            }
            None => return None,
        }
    }
    // Most of the frames, or it's no use.
    (out.len() == times.len() && batch.frames().iter().filter(|f| f.error().is_none()).count() * 2 >= times.len()).then_some(out)
}

/// The frames at `times` with ffmpeg, one fast seek each.
fn sheet_frames_ffmpeg(src: &Path, times: &[f64]) -> Option<Vec<image::RgbImage>> {
    let ff = ffmpeg()?;
    let mut out = Vec::with_capacity(times.len());
    for t in times {
        let mut c = Command::new(&ff);
        c.args(["-hide_banner", "-loglevel", "error", "-ss", &format!("{t:.3}"), "-i"]).arg(src).args(["-frames:v", "1", "-vf", "scale=320:-2", "-f", "image2pipe", "-vcodec", "png", "-"]);
        hide_window(&mut c);
        let o = c.output().ok()?;
        match image::load_from_memory(&o.stdout).ok().map(|i| i.to_rgb8()).or_else(|| out.last().cloned()) {
            Some(i) => out.push(i),
            None => return None,
        }
    }
    Some(out)
}

/// The thumbnail the system would show for a file: Explorer's on Windows, Quick Look's on a Mac.
fn system_thumbnail(src: &Path, size: u32) -> Option<image::RgbaImage> {
    #[cfg(windows)]
    return crate::winmedia::shell_thumbnail(src, size);
    #[cfg(target_os = "macos")]
    return crate::macos::quicklook_thumbnail(src, size);
    #[allow(unreachable_code)]
    {
        let _ = (src, size);
        None
    }
}

/// A PDF's first page (`width` wide) and its number of pages, from the system's PDF renderer.
fn pdf_first_page(src: &Path, width: u32) -> Option<(image::RgbaImage, u32)> {
    #[cfg(windows)]
    return crate::winmedia::pdf_first_page(src, width);
    #[cfg(target_os = "macos")]
    return crate::macos::pdf_first_page(src, width);
    #[allow(unreachable_code)]
    {
        let _ = (src, width);
        None
    }
}

/// Whether the system can read text in pictures.
fn ocr_available() -> bool {
    #[cfg(windows)]
    return crate::winocr::available();
    #[cfg(target_os = "macos")]
    return crate::macos::ocr::available();
    #[allow(unreachable_code)]
    false
}

fn ocr_read(img: &DynamicImage) -> Option<String> {
    #[cfg(windows)]
    return crate::winocr::recognize(img);
    #[cfg(target_os = "macos")]
    return crate::macos::ocr::recognize(img);
    #[allow(unreachable_code)]
    {
        let _ = img;
        None
    }
}

/// Read the text in pictures that haven't been read yet, and make filmstrips for videos that
/// have none, one at a time on a thread of its own (so imports never wait), newest first.
/// Stops when the library changes.
fn start_ocr(store: &Store, epoch: u64) {
    let store = store.clone();
    std::thread::Builder::new()
        .name("kept-ocr".into())
        .spawn(move || {
            #[cfg(windows)]
            crate::winmedia::com();
            let ocr = ocr_available(); // false on Windows without an OCR language in the profile
            loop {
                if store.generation() != epoch {
                    return;
                }
                // Videos without a filmstrip first: they're few, and scrubbing shows at once.
                let video: Option<(String, PathBuf, f64, PathBuf)> = {
                    let lib = store.lock();
                    lib.data
                        .items
                        .iter()
                        // None yet, or the old one-row strip (or an old failure, from when only
                        // ffmpeg made them): made again as a sheet.
                        .filter(|it| it.kind == Kind::Video && it.deleted.is_none() && it.duration > 0.0 && it.thumb.is_some())
                        .filter(|it| it.strip.as_deref().is_none_or(|p| p.is_empty() || p.ends_with(".strip.jpg")))
                        .max_by_key(|it| it.added)
                        .and_then(|it| Some((it.id.clone(), lib.file_path(it)?, it.duration, lib.root.join("thumbs"))))
                };
                if let Some((id, src, dur, thumbs)) = video {
                    // "-" marks a video nothing could read, so it isn't tried again.
                    let strip = make_strip(&src, dur, &thumbs, &id).unwrap_or_else(|| "-".to_string());
                    store.edit(|lib| {
                        if let Some(it) = lib.get_mut(&id) {
                            it.strip = Some(strip);
                        }
                    });
                    continue;
                }
                if !ocr {
                    std::thread::sleep(std::time::Duration::from_secs(5));
                    continue;
                }
                // The next few pictures that are ready (previewed) and not read yet.
                let batch: Vec<(String, PathBuf)> = {
                    let lib = store.lock();
                    let mut v: Vec<(i64, String, PathBuf)> = lib
                        .data
                        .items
                        .iter()
                        .filter(|it| it.kind == Kind::Image && it.ocr.is_none() && it.deleted.is_none() && it.thumb.is_some() && it.ext != "svg")
                        .filter_map(|it| {
                            let src = it.preview.as_deref().map(|p| lib.abs(p)).or_else(|| lib.file_path(it).filter(|_| crate::library::draws_natively(&it.ext)))?;
                            Some((it.added, it.id.clone(), src))
                        })
                        .collect();
                    v.sort_by_key(|(added, ..)| std::cmp::Reverse(*added));
                    v.into_iter().take(24).map(|(_, id, p)| (id, p)).collect()
                };
                if batch.is_empty() {
                    std::thread::sleep(std::time::Duration::from_secs(5));
                    continue;
                }
                for (id, src) in batch {
                    if store.generation() != epoch {
                        return;
                    }
                    let text = image::open(&src).ok().and_then(|img| ocr_read(&img)).unwrap_or_default();
                    store.edit(|lib| {
                        if let Some(it) = lib.get_mut(&id) {
                            it.ocr = Some(text);
                        }
                    });
                    // Leave the machine to the user between pictures.
                    std::thread::sleep(std::time::Duration::from_millis(60));
                }
            }
        })
        .ok();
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
            // Kept's tools folder, PATH or winget (tools::find), else a bare `ffmpeg`.
            crate::tools::find("ffmpeg").filter(|p| ok(p)).or_else(|| {
                let name = PathBuf::from("ffmpeg");
                ok(&name).then_some(name)
            })
        })
        .clone()
}

#[cfg(windows)]
fn hide_window(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    // An empty input: Kept has no console to hand on, and ffmpeg reads its input for keys.
    c.stdin(std::process::Stdio::null());
}
#[cfg(not(windows))]
fn hide_window(c: &mut Command) {
    c.stdin(std::process::Stdio::null());
}

fn video_job(src: &Path, thumbs: &Path, id: &str) -> Result_ {
    // Windows' own decoders (Media Foundation) through Rune first; ffmpeg, then the shell, for
    // containers Windows can't open.
    if let Some(r) = video_rune(src, thumbs, id) {
        return r;
    }
    if let Some(r) = video_ffmpeg(src, thumbs, id) {
        return r;
    }
    if let Some(img) = system_thumbnail(src, THUMB_MAX) {
        let mut r = picture_result(DynamicImage::ImageRgba8(img), thumbs, id, None);
        r.preview = None;
        return r;
    }
    Result_::failed()
}

fn video_rune(src: &Path, thumbs: &Path, id: &str) -> Option<Result_> {
    let info = rune::probe_media(rune::MediaSource::from(src.to_path_buf())).ok()?;
    let duration = info.duration.unwrap_or(0.0);
    let at = if duration > 0.0 { (duration * 0.15).min(1.5) } else { 0.5 };
    let strip = rune::Thumbnails::request(rune::MediaSource::from(src.to_path_buf()))
        .at(at)
        .max_size(THUMB_MAX)
        .precision(rune::ThumbnailPrecision::NearestKeyframe)
        .start();
    strip.wait();
    let (w, h, rgba) = strip.frame(0)?.pixels().to_rgba()?;
    let img = DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, rgba)?);
    let thumb = write_image(&img, thumbs, id, THUMB_MAX)?;
    let (nw, nh) = info.natural_size.unwrap_or((w, h));
    Some(Result_ {
        thumb: Some(thumb),
        width: nw,
        height: nh,
        duration,
        palette: palette_of(&img),
        dhash: dhash_of(&img),
        ..Default::default()
    })
}

fn video_ffmpeg(src: &Path, thumbs: &Path, id: &str) -> Option<Result_> {
    let ff = ffmpeg()?;
    let mut r = Result_::default();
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
    if !(cmd.status().map(|s| s.success()).unwrap_or(false) && out.exists()) {
        return None;
    }
    if let Some(img) = open_image(&out) {
        r.palette = palette_of(&img);
        r.dhash = dhash_of(&img);
        if r.width == 0 {
            (r.width, r.height) = img.dimensions();
        }
    }
    r.thumb = Some(name);
    Some(r)
}

/// Audio: a waveform picture and the length.
fn audio_job(src: &Path, thumbs: &Path, id: &str) -> Result_ {
    let too_big = std::fs::metadata(src).map(|m| m.len() > 80 << 20).unwrap_or(true);
    let clip = if too_big { None } else { rune::AudioClip::from_file(src).ok() };
    let Some(clip) = clip else {
        if let Some(img) = system_thumbnail(src, THUMB_MAX) {
            let mut r = picture_result(DynamicImage::ImageRgba8(img), thumbs, id, None);
            (r.width, r.height, r.preview) = (0, 0, None);
            return r;
        }
        return Result_::failed();
    };
    let ch = clip.channels().max(1) as usize;
    let samples = clip.samples();
    let frames = samples.len() / ch;
    const BARS: usize = 60;
    let mut peaks = vec![0f32; BARS];
    if frames > 0 {
        for (b, peak) in peaks.iter_mut().enumerate() {
            let (a, z) = (b * frames / BARS, ((b + 1) * frames / BARS).max(b * frames / BARS + 1).min(frames));
            let mut sum = 0f32;
            let step = ((z - a) / 2048).max(1);
            let mut n = 0;
            for f in (a..z).step_by(step) {
                let v = samples[f * ch].abs();
                sum += v * v;
                n += 1;
            }
            *peak = (sum / n.max(1) as f32).sqrt();
        }
    }
    let max = peaks.iter().cloned().fold(0.0001f32, f32::max);
    let (w, h) = (720u32, 360u32);
    let mut img = image::RgbaImage::from_pixel(w, h, image::Rgba([0x1d, 0x1d, 0x1f, 255]));
    let pitch = w as f32 / BARS as f32;
    let bar_w = (pitch * 0.62).max(3.0);
    for (b, p) in peaks.iter().enumerate() {
        let k = (p / max).powf(0.7);
        let bh = (k * h as f32 * 0.62).max(6.0);
        let x0 = (b as f32 * pitch + (pitch - bar_w) / 2.0) as u32;
        let y0 = ((h as f32 - bh) / 2.0) as u32;
        let t = b as f32 / BARS as f32;
        // Kept's amber, fading toward the right.
        let col = image::Rgba([0xff, (0xc4 as f32 - 40.0 * t) as u8, (0x2e as f32 * (1.0 - t)) as u8, 255]);
        for y in y0..(y0 + bh as u32).min(h) {
            for x in x0..(x0 + bar_w as u32).min(w) {
                img.put_pixel(x, y, col);
            }
        }
    }
    let img = DynamicImage::ImageRgba8(img);
    let thumb = write_image(&img, thumbs, id, THUMB_MAX);
    Result_ {
        failed: thumb.is_none(),
        thumb,
        duration: clip.duration().as_secs_f64(),
        ..Default::default()
    }
}

/// Up to six dominant colours, by 4-bit-per-channel buckets merged by distance.
/// Stride-samples directly from the thumbnail into a fixed 4096-entry table (no HashMap, no
/// intermediate 64×64 resize allocation).
pub fn palette_of(img: &DynamicImage) -> Vec<Swatch> {
    let mut buckets = vec![(0u32, 0u32, 0u32, 0u32); 4096];
    let mut total = 0u64;
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let step_x = (w as usize / 64).max(1);
    let step_y = (h as usize / 64).max(1);
    let mut add = |r: u8, g: u8, b: u8, a: u8| {
        if a < 128 {
            return;
        }
        let key = (((r as usize) >> 4) << 8) | (((g as usize) >> 4) << 4) | ((b as usize) >> 4);
        let e = &mut buckets[key];
        e.0 += r as u32;
        e.1 += g as u32;
        e.2 += b as u32;
        e.3 += 1;
        total += 1;
    };
    if let Some(rgba) = img.as_rgba8() {
        let raw = rgba.as_raw();
        let stride = w as usize * 4;
        for y in (0..h as usize).step_by(step_y) {
            let row = &raw[y * stride..(y + 1) * stride];
            for x in (0..w as usize).step_by(step_x) {
                let o = x * 4;
                add(row[o], row[o + 1], row[o + 2], row[o + 3]);
            }
        }
    } else if let Some(rgb) = img.as_rgb8() {
        let raw = rgb.as_raw();
        let stride = w as usize * 3;
        for y in (0..h as usize).step_by(step_y) {
            let row = &raw[y * stride..(y + 1) * stride];
            for x in (0..w as usize).step_by(step_x) {
                let o = x * 3;
                add(row[o], row[o + 1], row[o + 2], 255);
            }
        }
    } else {
        let small = img.thumbnail(64, 64).to_rgba8();
        for p in small.pixels() {
            add(p.0[0], p.0[1], p.0[2], p.0[3]);
        }
    }
    if total == 0 {
        return Vec::new();
    }
    let mut v: Vec<([f32; 3], u64)> = buckets
        .into_iter()
        .filter(|&(_, _, _, n)| n > 0)
        .map(|(r, g, b, n)| ([r as f32 / n as f32, g as f32 / n as f32, b as f32 / n as f32], n as u64))
        .collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.1));
    let mut picked: Vec<([f32; 3], u64)> = Vec::new();
    for (c, n) in v {
        if let Some(p) = picked.iter_mut().find(|(pc, _)| dist_sq(*pc, c) < 42.0 * 42.0) {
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

/// Squared weighted RGB distance ("redmean"), avoiding `sqrt()` in hot colour-filter loops.
#[inline]
pub fn dist_sq(a: [f32; 3], b: [f32; 3]) -> f32 {
    let rm = (a[0] + b[0]) * 0.5;
    let dr = a[0] - b[0];
    let dg = a[1] - b[1];
    let db = a[2] - b[2];
    ((512.0 + rm) * dr * dr) * (1.0 / 256.0) + 4.0 * dg * dg + ((767.0 - rm) * db * db) * (1.0 / 256.0)
}

#[inline]
fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Zero-allocation hex colour parser (`#rrggbb`, `rrggbb`, `#rgb`, `rgb`).
#[inline]
pub fn parse_hex(hex: &str) -> Option<[f32; 3]> {
    let b = hex.trim().trim_start_matches('#').as_bytes();
    match b.len() {
        6 => {
            let r = (hex_nibble(b[0])? << 4) | hex_nibble(b[1])?;
            let g = (hex_nibble(b[2])? << 4) | hex_nibble(b[3])?;
            let bl = (hex_nibble(b[4])? << 4) | hex_nibble(b[5])?;
            Some([r as f32, g as f32, bl as f32])
        }
        3 => {
            let r = hex_nibble(b[0])?;
            let g = hex_nibble(b[1])?;
            let bl = hex_nibble(b[2])?;
            Some([((r << 4) | r) as f32, ((g << 4) | g) as f32, ((bl << 4) | bl) as f32])
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn similarity_hash() {
        let mut img = image::RgbaImage::new(64, 40);
        for (x, _, p) in img.enumerate_pixels_mut() {
            let v = if (x / 8) % 2 == 0 { 30 } else { 220 };
            *p = image::Rgba([v, v, v, 255]);
        }
        let a = dhash_of(&DynamicImage::ImageRgba8(img.clone()));
        let b = dhash_of(&DynamicImage::ImageRgba8(image::imageops::resize(&img, 32, 20, image::imageops::FilterType::Triangle)));
        assert!(dhash_distance(&a, &b).is_some_and(|d| d <= 6), "{a} vs {b}");
        // A flat picture gets no hash, so it matches nothing.
        let flat = dhash_of(&DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(64, 40, image::Rgba([0, 255, 0, 255]))));
        assert_eq!(flat, "-");
        assert_eq!(dhash_distance(&a, &flat), None);
    }

    #[test]
    fn hex_and_palette() {
        assert_eq!(parse_hex("#2687ff"), Some([38.0, 135.0, 255.0]));
        assert_eq!(parse_hex("f0a"), Some([255.0, 0.0, 170.0]));
        assert_eq!(parse_hex("xyz"), None);
        assert_eq!(dist_sq([10.0, 20.0, 30.0], [10.0, 20.0, 30.0]), 0.0);

        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(128, 128, image::Rgba([0x26, 0x87, 0xff, 255])));
        let pal = palette_of(&img);
        assert_eq!(pal.len(), 1);
        assert_eq!(pal[0].hex, "#2687ff");
    }

    #[cfg(windows)]
    #[test]
    fn wic_scale_and_encode_jpeg() {
        let mut img = image::RgbaImage::new(640, 480);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = image::Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255]);
        }
        let dyn_img = DynamicImage::ImageRgba8(img);
        let scaled = crate::wicimage::scale(&dyn_img, 160).expect("wic scale");
        assert_eq!(scaled.dimensions(), (160, 120));

        let path = std::env::temp_dir().join(format!("kept-wic-test-{}.jpg", crate::library::new_id()));
        assert!(crate::wicimage::encode_jpeg(&scaled, 0.86, &path));
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(crate::library::sniff_ext(&bytes), "jpg");
        let decoded = image::load_from_memory(&bytes).unwrap();
        assert_eq!(decoded.dimensions(), (160, 120));
    }
}
