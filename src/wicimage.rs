//! Pictures decoded by Windows Imaging Component. JPEG decodes straight at a half, a quarter or
//! an eighth of its size (the codec scales in the DCT), so a 24-megapixel photo costs a fraction
//! of a full decode. WIC also brings the codecs Windows has installed: HEIC, AVIF, JPEG XR and
//! camera RAW with Microsoft's extensions.

use std::path::Path;

use image::{DynamicImage, RgbaImage};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat8bppGray, GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppBGR, GUID_WICPixelFormat32bppBGRA,
    GUID_WICPixelFormat32bppRGBA, IWICBitmapFrameDecode, IWICBitmapSource, IWICBitmapSourceTransform, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICBitmapTransformRotate0, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{GUID, HSTRING, Interface};

thread_local! {
    static FACTORY: Option<IWICImagingFactory> = unsafe {
        crate::winmedia::com();
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()
    };
}

pub enum Source<'a> {
    File(&'a Path),
    Bytes(&'a [u8]),
}

/// A decoded picture, turned upright by its EXIF orientation, and the full upright size.
pub struct Decoded {
    pub img: DynamicImage,
    pub full: (u32, u32),
}

/// Decode `src` at no less than `min_side` pixels on its longest side (or whole, if smaller).
pub fn decode(src: Source, min_side: u32) -> Option<Decoded> {
    FACTORY.with(|f| unsafe {
        let f = f.as_ref()?;
        let decoder = match src {
            Source::File(p) => f.CreateDecoderFromFilename(&HSTRING::from(p.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?,
            Source::Bytes(b) => {
                let stream = f.CreateStream().ok()?;
                stream.InitializeFromMemory(b).ok()?;
                f.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?
            }
        };
        let frame = decoder.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        let (tw, th) = fit(w, h, min_side);
        let source: IWICBitmapSource = match native_scaled(f, &frame, w, h, tw, th) {
            Some(s) => s,
            None if (tw, th) != (w, h) => {
                let scaler = f.CreateBitmapScaler().ok()?;
                scaler.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant).ok()?;
                scaler.cast().ok()?
            }
            None => frame.cast().ok()?,
        };
        let (mut ow, mut oh) = (0, 0);
        source.GetSize(&mut ow, &mut oh).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&source, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut buf = vec![0u8; ow as usize * oh as usize * 4];
        conv.CopyPixels(std::ptr::null(), ow * 4, &mut buf).ok()?;
        let mut img = DynamicImage::ImageRgba8(RgbaImage::from_raw(ow, oh, buf)?);
        let orientation = exif_orientation(&frame).and_then(image::metadata::Orientation::from_exif);
        let mut full = (w, h);
        if let Some(o) = orientation {
            img.apply_orientation(o);
            if img.width() != ow {
                full = (h, w);
            }
        }
        Some(Decoded { img, full })
    })
}

/// The size `w`×`h` shrinks to so its longest side is `side` (unchanged if already smaller).
fn fit(w: u32, h: u32, side: u32) -> (u32, u32) {
    if w.max(h) <= side {
        return (w, h);
    }
    if w >= h {
        (side, ((h as u64 * side as u64) / w as u64).max(1) as u32)
    } else {
        (((w as u64 * side as u64) / h as u64).max(1) as u32, side)
    }
}

/// The codec's own scaled decode (JPEG's DCT scaling) at the smallest size still covering
/// `tw`×`th`, when it has one.
unsafe fn native_scaled(f: &IWICImagingFactory, frame: &IWICBitmapFrameDecode, w: u32, h: u32, tw: u32, th: u32) -> Option<IWICBitmapSource> {
    unsafe {
        let t: IWICBitmapSourceTransform = frame.cast().ok()?;
        let d = [8u32, 4, 2].into_iter().find(|d| w.div_ceil(*d) >= tw && h.div_ceil(*d) >= th)?;
        let (mut cw, mut ch) = (w.div_ceil(d), h.div_ceil(d));
        t.GetClosestSize(&mut cw, &mut ch).ok()?;
        if cw < tw || ch < th || cw >= w {
            return None;
        }
        let mut fmt: GUID = GUID_WICPixelFormat24bppBGR;
        t.GetClosestPixelFormat(&mut fmt).ok()?;
        let bpp = if fmt == GUID_WICPixelFormat24bppBGR {
            3
        } else if fmt == GUID_WICPixelFormat32bppBGR || fmt == GUID_WICPixelFormat32bppBGRA {
            4
        } else if fmt == GUID_WICPixelFormat8bppGray {
            1
        } else {
            return None;
        };
        let stride = (cw * bpp).div_ceil(4) * 4;
        let mut buf = vec![0u8; stride as usize * ch as usize];
        t.CopyPixels(std::ptr::null(), cw, ch, &fmt, WICBitmapTransformRotate0, stride, &mut buf).ok()?;
        let bmp = f.CreateBitmapFromMemory(cw, ch, &fmt, stride, &buf).ok()?;
        bmp.cast().ok()
    }
}

/// The EXIF orientation tag (1–8), from a JPEG's or a TIFF's metadata.
unsafe fn exif_orientation(frame: &IWICBitmapFrameDecode) -> Option<u8> {
    unsafe {
        let q = frame.GetMetadataQueryReader().ok()?;
        for name in ["/app1/ifd/{ushort=274}", "/ifd/{ushort=274}"] {
            let mut v = PROPVARIANT::default();
            if q.GetMetadataByName(&HSTRING::from(name), &mut v).is_ok()
                && let Ok(o) = u16::try_from(&v)
            {
                return u8::try_from(o).ok();
            }
        }
        None
    }
}
