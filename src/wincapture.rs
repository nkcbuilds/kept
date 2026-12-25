//! Screen capture and the clipboard, for Kept's global shortcuts: the whole screen with GDI,
//! an area through Windows' own snipping overlay (its picture lands on the clipboard), and
//! reading a picture off the clipboard.

use image::RgbaImage;
use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};
use windows::core::w;

/// Every monitor, as one picture.
pub fn capture_screen() -> Option<RgbaImage> {
    unsafe {
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        if w <= 0 || h <= 0 {
            return None;
        }
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp.into());
        let ok = BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY | CAPTUREBLT).is_ok();
        SelectObject(mem, old);
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        let img = if ok { crate::winmedia::bitmap_rgba(bmp) } else { None };
        let _ = DeleteObject(bmp.into());
        // GDI leaves alpha at 0 for the desktop; make it opaque.
        img.map(|mut i| {
            for p in i.pixels_mut() {
                p.0[3] = 255;
            }
            i
        })
    }
}

/// Changes every time anything is copied.
pub fn clipboard_sequence() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

/// An image read off the clipboard: already-encoded PNG bytes when the source app provided
/// them (zero decode / re-encode cost), or raw RGBA pixels from a DIB.
pub enum ClipboardPic {
    Png(Vec<u8>),
    Rgba(RgbaImage),
}

/// The picture on the clipboard, keeping raw PNG bytes intact when available.
pub fn clipboard_pic() -> Option<ClipboardPic> {
    unsafe {
        OpenClipboard(None).ok()?;
        let png = RegisterClipboardFormatW(w!("PNG"));
        let out = (|| {
            if png != 0
                && IsClipboardFormatAvailable(png).is_ok()
                && let Some(bytes) = global_bytes(GetClipboardData(png).ok()?)
                && bytes.starts_with(b"\x89PNG")
            {
                return Some(ClipboardPic::Png(bytes));
            }
            const CF_DIB: u32 = 8;
            let bytes = global_bytes(GetClipboardData(CF_DIB).ok()?)?;
            dib_rgba(&bytes).map(ClipboardPic::Rgba)
        })();
        let _ = CloseClipboard();
        out
    }
}

/// The picture on the clipboard: its PNG when an app put one there (keeps transparency),
/// else the device-independent bitmap.
pub fn clipboard_image() -> Option<RgbaImage> {
    match clipboard_pic()? {
        ClipboardPic::Png(bytes) => image::load_from_memory(&bytes).ok().map(|i| i.to_rgba8()),
        ClipboardPic::Rgba(img) => Some(img),
    }
}

unsafe fn global_bytes(h: HANDLE) -> Option<Vec<u8>> {
    unsafe {
        let g = HGLOBAL(h.0);
        let p = GlobalLock(g) as *const u8;
        if p.is_null() {
            return None;
        }
        let n = GlobalSize(g);
        let v = std::slice::from_raw_parts(p, n).to_vec();
        let _ = GlobalUnlock(g);
        Some(v)
    }
}

/// A packed DIB (`BITMAPINFOHEADER` then pixels), 24 or 32 bits per pixel.
fn dib_rgba(b: &[u8]) -> Option<RgbaImage> {
    let u32_at = |o: usize| b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
    let hdr = u32_at(0)? as usize;
    let w = u32_at(4)? as i32;
    let h = u32_at(8)? as i32;
    let bpp = u16::from_le_bytes([*b.get(14)?, *b.get(15)?]) as usize;
    let compression = u32_at(16)?;
    let colors = u32_at(32).unwrap_or(0) as usize;
    if w <= 0 || h == 0 || !(bpp == 24 || bpp == 32) {
        return None;
    }
    let masks = if compression == 3 && hdr == 40 { 12 } else { 0 };
    let start = hdr + masks + colors * 4;
    let (w, top_down, h) = (w as usize, h < 0, h.unsigned_abs() as usize);
    let stride = (w * bpp).div_ceil(32) * 4;
    let mut out = vec![0u8; w * h * 4];
    let mut any_alpha = false;
    for y in 0..h {
        let src_row = if top_down { y } else { h - 1 - y };
        let row = b.get(start + src_row * stride..start + src_row * stride + w * bpp / 8)?;
        for x in 0..w {
            let px = &row[x * bpp / 8..];
            let o = (y * w + x) * 4;
            out[o] = px[2];
            out[o + 1] = px[1];
            out[o + 2] = px[0];
            out[o + 3] = if bpp == 32 { px[3] } else { 255 };
            any_alpha |= bpp == 32 && px[3] != 0;
        }
    }
    if !any_alpha {
        for p in out.as_chunks_mut::<4>().0 {
            p[3] = 255;
        }
    }
    RgbaImage::from_raw(w as u32, h as u32, out)
}

/// Open Windows' snipping overlay; what the person snips goes to the clipboard.
pub fn start_area_snip() -> bool {
    std::process::Command::new("explorer.exe").arg("ms-screenclip:").spawn().is_ok()
}
