//! Previews Windows makes for Kept: the shell's thumbnail handlers (fonts, RAW photos, Office
//! files, 3D models, and anything with an installed handler, such as PSD or AI with Adobe's)
//! and Windows' own PDF renderer (`Windows.Data.Pdf`), which also reads PDF-compatible `.ai`.

use std::path::Path;

use image::RgbaImage;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDIBits, GetObjectW, HBITMAP,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY};
use windows::core::HSTRING;

thread_local! {
    static COM: () = unsafe {
        // Shell thumbnail handlers expect a single-threaded apartment; the media threads are ours.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    };
}

/// Set up COM on this thread (once), for the shell and for WIC.
pub fn com() {
    COM.with(|_| {});
}

/// The thumbnail Explorer would show for `path`, at least `size` pixels on its longest side
/// when the handler can make one that big. `None` when no handler makes a real thumbnail
/// (Kept never takes the generic file-type icon).
pub fn shell_thumbnail(path: &Path, size: u32) -> Option<RgbaImage> {
    COM.with(|_| {});
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None).ok()?;
        let flags = SIIGBF(SIIGBF_THUMBNAILONLY.0 | SIIGBF_BIGGERSIZEOK.0);
        let hbmp = factory.GetImage(SIZE { cx: size as i32, cy: size as i32 }, flags).ok()?;
        let out = bitmap_rgba(hbmp);
        let _ = DeleteObject(hbmp.into());
        out
    }
}

pub(crate) unsafe fn bitmap_rgba(hbmp: HBITMAP) -> Option<RgbaImage> {
    unsafe {
        let mut bm = BITMAP::default();
        if GetObjectW(hbmp.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut BITMAP as *mut _)) == 0 {
            return None;
        }
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let n = GetDIBits(dc, hbmp, 0, h as u32, Some(buf.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        if n == 0 {
            return None;
        }
        // BGRA, premultiplied when the handler used alpha at all.
        let any_alpha = buf.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
        for p in buf.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            if !any_alpha {
                p[3] = 255;
            } else if p[3] > 0 && p[3] < 255 {
                for c in 0..3 {
                    p[c] = ((p[c] as u32 * 255) / p[3] as u32).min(255) as u8;
                }
            }
        }
        RgbaImage::from_raw(w as u32, h as u32, buf)
    }
}

/// The first page of a PDF (or PDF-compatible file) rendered `width` pixels wide, and the page
/// count.
pub fn pdf_first_page(path: &Path, width: u32) -> Option<(RgbaImage, u32)> {
    // WinRT's blocking waits belong in the multithreaded apartment; give it a thread of its own.
    std::thread::scope(|sc| {
        sc.spawn(|| {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            pdf_inner(path, width)
        })
        .join()
        .ok()
        .flatten()
    })
}

fn pdf_inner(path: &Path, width: u32) -> Option<(RgbaImage, u32)> {
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};

    let abs = std::fs::canonicalize(path).ok()?;
    let abs = abs.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(abs)).ok()?.join().ok()?;
    let doc = PdfDocument::LoadFromFileAsync(&file).ok()?.join().ok()?;
    let pages = doc.PageCount().ok()?;
    let page = doc.GetPage(0).ok()?;
    let size = page.Size().ok()?;
    if size.Width <= 0.0 || size.Height <= 0.0 {
        return None;
    }
    let w = width.max(16);
    let h = ((w as f32) * size.Height / size.Width).round().max(1.0) as u32;
    let opts = PdfPageRenderOptions::new().ok()?;
    opts.SetDestinationWidth(w).ok()?;
    opts.SetDestinationHeight(h).ok()?;
    let stream = InMemoryRandomAccessStream::new().ok()?;
    page.RenderWithOptionsToStreamAsync(&stream, &opts).ok()?.join().ok()?;
    let n = stream.Size().ok()? as u32;
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    reader.LoadAsync(n).ok()?.join().ok()?;
    let mut buf = vec![0u8; n as usize];
    reader.ReadBytes(&mut buf).ok()?;
    let img = image::load_from_memory(&buf).ok()?.to_rgba8();
    Some((img, pages))
}
