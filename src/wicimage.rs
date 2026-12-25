//! Pictures decoded, scaled and encoded by Windows Imaging Component.
//!
//! JPEG decodes straight at 1/2, 1/4 or 1/8 size in the DCT, then WIC's SIMD Fant scaler
//! finishes shrinking to the exact target size before pixels are copied into Rust. WIC also
//! provides Windows' installed codecs (WebP, PNG, HEIC, AVIF, JPEG XR, camera RAW extensions)
//! and a fast SIMD JPEG encoder for thumbnails and Quick Look previews.

use std::path::Path;

use image::{DynamicImage, GenericImageView, RgbaImage};
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat8bppGray, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat24bppRGB, GUID_WICPixelFormat32bppBGR, GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppRGBA,
    IWICBitmapFrameDecode, IWICBitmapSource, IWICBitmapSourceTransform, IWICImagingFactory, WICBitmapDitherTypeNone,
    WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICBitmapTransformRotate0,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::{PROPBAG2, PROPVARIANT};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{GUID, HSTRING, Interface, PWSTR};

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

/// Decode `src` shrunk to fit inside `min_side` on its longest side (or whole, if smaller).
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
        let base: IWICBitmapSource = match native_scaled(f, &frame, w, h, tw, th) {
            Some(s) => s,
            None => frame.cast().ok()?,
        };
        let (mut bw, mut bh) = (0, 0);
        base.GetSize(&mut bw, &mut bh).ok()?;
        // Finish shrinking inside WIC with its SIMD Fant scaler so only the final target size
        // is copied out into Rust (e.g. 720x480 instead of 1500x1000).
        let source: IWICBitmapSource = if bw > tw || bh > th {
            let scaler = f.CreateBitmapScaler().ok()?;
            scaler.Initialize(&base, tw, th, WICBitmapInterpolationModeFant).ok()?;
            scaler.cast().ok()?
        } else {
            base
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

/// Shrink an in-memory picture so its longest side is at most `max_side`, using WIC's SIMD Fant
/// scaler. Returns `None` if WIC isn't available or the format isn't 8-bit RGB/RGBA.
pub fn scale(img: &DynamicImage, max_side: u32) -> Option<DynamicImage> {
    let (w, h) = img.dimensions();
    let (tw, th) = fit(w, h, max_side);
    if (tw, th) == (w, h) {
        return None;
    }
    let (fmt, stride, pixels): (GUID, u32, &[u8]) = match img {
        DynamicImage::ImageRgba8(b) => (GUID_WICPixelFormat32bppRGBA, w * 4, b.as_raw()),
        DynamicImage::ImageRgb8(b) => (GUID_WICPixelFormat24bppRGB, w * 3, b.as_raw()),
        _ => return None,
    };
    FACTORY.with(|f| unsafe {
        let f = f.as_ref()?;
        let bmp = f.CreateBitmapFromMemory(w, h, &fmt, stride, pixels).ok()?;
        let scaler = f.CreateBitmapScaler().ok()?;
        scaler.Initialize(&bmp, tw, th, WICBitmapInterpolationModeFant).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut buf = vec![0u8; tw as usize * th as usize * 4];
        conv.CopyPixels(std::ptr::null(), tw * 4, &mut buf).ok()?;
        Some(DynamicImage::ImageRgba8(RgbaImage::from_raw(tw, th, buf)?))
    })
}

/// Encode an 8-bit RGB/RGBA picture straight to a JPEG file using WIC's SIMD JPEG encoder,
/// avoiding a separate RGB conversion copy in Rust.
pub fn encode_jpeg(img: &DynamicImage, quality: f32, path: &Path) -> bool {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return false;
    }
    let (src_fmt, stride, pixels): (GUID, u32, &[u8]) = match img {
        DynamicImage::ImageRgba8(b) => (GUID_WICPixelFormat32bppRGBA, w * 4, b.as_raw()),
        DynamicImage::ImageRgb8(b) => (GUID_WICPixelFormat24bppRGB, w * 3, b.as_raw()),
        _ => return false,
    };
    FACTORY.with(|f| unsafe {
        let Some(f) = f.as_ref() else { return false };
        let Ok(bmp) = f.CreateBitmapFromMemory(w, h, &src_fmt, stride, pixels) else { return false };
        let Ok(conv) = f.CreateFormatConverter() else { return false };
        if conv.Initialize(&bmp, &GUID_WICPixelFormat24bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).is_err() {
            return false;
        }
        let Ok(stream) = f.CreateStream() else { return false };
        if stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0).is_err() {
            return false;
        }
        let Ok(encoder) = f.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null()) else { return false };
        if encoder.Initialize(&stream, WICBitmapEncoderNoCache).is_err() {
            return false;
        }
        let mut frame = None;
        let mut props = None;
        if encoder.CreateNewFrame(&mut frame, &mut props).is_err() {
            return false;
        }
        let Some(frame) = frame else { return false };
        if let Some(ref p) = props {
            let mut name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
            let bag = PROPBAG2 { pstrName: PWSTR(name.as_mut_ptr()), ..Default::default() };
            let val = VARIANT::from(quality.clamp(0.1, 1.0));
            let _ = p.Write(1, &bag, &val);
        }
        if frame.Initialize(props.as_ref()).is_err() {
            return false;
        }
        if frame.SetSize(w, h).is_err() {
            return false;
        }
        let mut dst_fmt = GUID_WICPixelFormat24bppBGR;
        if frame.SetPixelFormat(&mut dst_fmt).is_err() {
            return false;
        }
        if frame.WriteSource(&conv, std::ptr::null()).is_err() {
            return false;
        }
        frame.Commit().is_ok() && encoder.Commit().is_ok()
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
