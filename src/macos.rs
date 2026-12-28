//! What Windows gives Kept through WIC, the shell, `Windows.Data.Pdf`, `Windows.Media.Ocr` and
//! the clipboard, on a Mac: pictures macOS reads (HEIC, AVIF, RAW) through ImageIO, Quick
//! Look's thumbnails, PDFKit's first page, Vision's text recognition and the pasteboard, all
//! through `kept-helper` (macos/kept-helper.swift, compiled by build.rs and carried inside
//! Kept), plus the system's own `screencapture`.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use image::{DynamicImage, RgbaImage};

static HELPER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/kept-helper"));

/// The helper, written out next to Kept's tools the first time it's needed (once per version).
fn helper() -> Option<&'static Path> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| {
        if HELPER.is_empty() {
            return None;
        }
        let dir = crate::os::data_base().join("helper");
        let path = dir.join(format!("kept-helper-{:016x}", xxhash_rust::xxh3::xxh3_64(HELPER)));
        if !path.is_file() {
            std::fs::create_dir_all(&dir).ok()?;
            // Old versions go; a new one is written beside them and moved into place.
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for e in rd.flatten() {
                    let _ = std::fs::remove_file(e.path());
                }
            }
            let part = path.with_extension("part");
            std::fs::write(&part, HELPER).ok()?;
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755)).ok()?;
            std::fs::rename(&part, &path).ok()?;
        }
        Some(path)
    })
    .as_deref()
}

/// Run the helper and return its output, or None when it failed or took longer than `limit`.
fn run(args: &[&std::ffi::OsStr], limit: Duration) -> Option<Vec<u8>> {
    let mut child = Command::new(helper()?).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = out.read_to_end(&mut v);
        v
    });
    let start = Instant::now();
    let ok = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st.success(),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let bytes = reader.join().ok()?;
    ok.then_some(bytes)
}

/// A picture from the helper (header, then premultiplied RGBA) and the header's two numbers.
fn picture(bytes: &[u8]) -> Option<(RgbaImage, u32, u32)> {
    let n = |i: usize| bytes.get(i * 4..i * 4 + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (w, h, a, b) = (n(0)?, n(1)?, n(2)?, n(3)?);
    let mut px = bytes.get(16..16 + w as usize * h as usize * 4)?.to_vec();
    // Straight alpha, as everything else in Kept.
    for p in px.chunks_exact_mut(4) {
        let al = p[3] as u32;
        if al != 0 && al != 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + al / 2) / al).min(255) as u8;
            }
        }
    }
    Some((RgbaImage::from_raw(w, h, px)?, a, b))
}

/// A picture macOS can read, upright, at most `max_side` on its longest side, with its full
/// upright size.
pub fn decode(path: &Path, max_side: u32) -> Option<(DynamicImage, (u32, u32))> {
    let out = run(&["decode".as_ref(), path.as_os_str(), max_side.to_string().as_ref()], Duration::from_secs(30))?;
    let (img, w, h) = picture(&out)?;
    Some((DynamicImage::ImageRgba8(img), (w, h)))
}

/// The thumbnail Quick Look shows for a file (fonts, PSD, Office, Keynote, 3D…), or the Finder's
/// `qlmanage` when the helper can't.
pub fn quicklook_thumbnail(path: &Path, size: u32) -> Option<RgbaImage> {
    if let Some((img, ..)) = run(&["thumb".as_ref(), path.as_os_str(), size.to_string().as_ref()], Duration::from_secs(25)).and_then(|b| picture(&b)) {
        return Some(img);
    }
    let dir = std::env::temp_dir().join(format!("kept-ql-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let ok = Command::new("qlmanage")
        .args(["-t", "-s", &size.to_string(), "-o"])
        .arg(&dir)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    let png = dir.join(format!("{}.png", path.file_name()?.to_string_lossy()));
    let img = ok.then(|| image::open(&png).ok()).flatten().map(|i| i.to_rgba8());
    let _ = std::fs::remove_file(&png);
    img
}

/// The first page of a PDF (or a PDF-compatible `.ai`), `width` wide on white, and the number of
/// pages.
pub fn pdf_first_page(path: &Path, width: u32) -> Option<(RgbaImage, u32)> {
    let (img, pages, _) = picture(&run(&["pdf".as_ref(), path.as_os_str(), width.to_string().as_ref()], Duration::from_secs(30))?)?;
    Some((img, pages))
}

/// Text recognition with Vision, offline, in the languages macOS knows.
pub mod ocr {
    use super::*;

    pub fn available() -> bool {
        super::helper().is_some()
    }

    pub fn recognize(img: &DynamicImage) -> Option<String> {
        // Vision reads files; a PNG in the temp folder, gone afterwards.
        let tmp = std::env::temp_dir().join(format!("kept-ocr-{}.png", std::process::id()));
        img.save(&tmp).ok()?;
        let out = run(&["ocr".as_ref(), tmp.as_os_str()], Duration::from_secs(60));
        let _ = std::fs::remove_file(&tmp);
        Some(String::from_utf8_lossy(&out?).trim().to_string())
    }
}

/// The screen and the pasteboard, as `wincapture` has them on Windows.
pub mod capture {
    use super::*;

    pub enum ClipboardPic {
        Png(Vec<u8>),
        #[allow(dead_code)]
        Rgba(RgbaImage),
    }

    /// The whole main screen, with `screencapture` (macOS asks for Screen Recording permission
    /// the first time).
    pub fn capture_screen() -> Option<RgbaImage> {
        let tmp = std::env::temp_dir().join(format!("kept-screen-{}.png", std::process::id()));
        let ok = Command::new("screencapture").args(["-x", "-t", "png"]).arg(&tmp).status().is_ok_and(|s| s.success());
        let img = ok.then(|| image::open(&tmp).ok()).flatten().map(|i| i.to_rgba8());
        let _ = std::fs::remove_file(&tmp);
        img
    }

    /// The pasteboard's change count, to notice a new copy.
    pub fn clipboard_sequence() -> u32 {
        run(&["clip-count".as_ref()], Duration::from_secs(5)).and_then(|b| String::from_utf8_lossy(&b).trim().parse().ok()).unwrap_or(0)
    }

    pub fn clipboard_pic() -> Option<ClipboardPic> {
        let png = run(&["clip-image".as_ref()], Duration::from_secs(10)).filter(|b| !b.is_empty())?;
        Some(ClipboardPic::Png(png))
    }

    pub fn clipboard_image() -> Option<RgbaImage> {
        match clipboard_pic()? {
            ClipboardPic::Png(b) => image::load_from_memory(&b).ok().map(|i| i.to_rgba8()),
            ClipboardPic::Rgba(img) => Some(img),
        }
    }

    /// macOS's own area capture (as ⇧⌘4 with Control): the selection lands on the pasteboard.
    pub fn start_area_snip() -> bool {
        Command::new("screencapture").args(["-i", "-c", "-x"]).stdin(Stdio::null()).spawn().is_ok()
    }
}

#[cfg(test)]
mod tests {
    //! These run on the macOS CI (Apple silicon): each one reaches a real framework through
    //! the helper.
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join("kept-macos-tests");
        let _ = std::fs::create_dir_all(&d);
        d.join(name)
    }

    /// A 640 × 400 picture with a gradient, saved as PNG.
    fn png(name: &str) -> PathBuf {
        let img = RgbaImage::from_fn(640, 400, |x, y| image::Rgba([(x / 3) as u8, (y / 2) as u8, 160, 255]));
        let p = tmp(name);
        img.save(&p).unwrap();
        p
    }

    fn sips(from: &Path, format: &str, to: &Path) {
        let ok = Command::new("sips").args(["-s", "format", format]).arg(from).arg("--out").arg(to).stdout(Stdio::null()).status().unwrap().success();
        assert!(ok, "sips couldn't make a {format}");
    }

    #[test]
    fn helper_is_built() {
        assert!(helper().is_some(), "kept-helper wasn't compiled (is swiftc there?)");
    }

    #[test]
    fn decodes_heic_upright_and_small() {
        let heic = tmp("pic.heic");
        sips(&png("for-heic.png"), "heic", &heic);
        let (img, full) = decode(&heic, 320).expect("ImageIO decode");
        assert_eq!(full, (640, 400));
        assert_eq!(img.width(), 320);
        assert_eq!(img.height(), 200);
    }

    #[test]
    fn renders_a_pdf_and_its_thumbnail() {
        let pdf = tmp("doc.pdf");
        sips(&png("for-pdf.png"), "pdf", &pdf);
        let (page, pages) = pdf_first_page(&pdf, 800).expect("PDFKit");
        assert_eq!(pages, 1);
        assert_eq!(page.width(), 800);
        assert!(page.height() > 300);
        let thumb = quicklook_thumbnail(&pdf, 256).expect("Quick Look thumbnail");
        assert!(thumb.width().max(thumb.height()) <= 256 && thumb.width() > 16);
    }

    #[test]
    fn reads_text_with_vision() {
        let font = ["/System/Library/Fonts/Supplemental/Arial.ttf", "/Library/Fonts/Arial.ttf"].iter().find_map(|p| std::fs::read(p).ok());
        let Some(font) = font else { return };
        let font = ab_glyph::FontVec::try_from_vec(font).unwrap();
        use ab_glyph::{Font, ScaleFont};
        let mut img = RgbaImage::from_pixel(900, 160, image::Rgba([255, 255, 255, 255]));
        let scaled = font.as_scaled(64.0);
        let mut x = 30.0;
        for c in "Kept reads this".chars() {
            let id = font.glyph_id(c);
            let g = id.with_scale_and_position(64.0, ab_glyph::point(x, 100.0));
            x += scaled.h_advance(id);
            if let Some(o) = font.outline_glyph(g) {
                let b = o.px_bounds();
                o.draw(|gx, gy, cov| {
                    let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                    if px >= 0 && py >= 0 && (px as u32) < img.width() && (py as u32) < img.height() {
                        let v = (255.0 * (1.0 - cov)) as u8;
                        img.put_pixel(px as u32, py as u32, image::Rgba([v, v, v, 255]));
                    }
                });
            }
        }
        let text = ocr::recognize(&DynamicImage::ImageRgba8(img)).expect("Vision");
        assert!(text.contains("Kept"), "read {text:?}");
    }

    #[test]
    fn pasteboard_picture_round_trip() {
        let p = png("for-clipboard.png");
        let before = capture::clipboard_sequence();
        let script = format!("set the clipboard to (read (POSIX file \"{}\") as «class PNGf»)", p.display());
        let ok = Command::new("osascript").args(["-e", &script]).status().is_ok_and(|s| s.success());
        if !ok {
            return; // no pasteboard in this session
        }
        assert_ne!(capture::clipboard_sequence(), before);
        let img = capture::clipboard_image().expect("a picture on the pasteboard");
        assert_eq!((img.width(), img.height()), (640, 400));
    }
}
