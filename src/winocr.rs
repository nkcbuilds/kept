//! Text in pictures, read by the OCR engine built into Windows (`Windows.Media.Ocr`): offline,
//! nothing to download, in the languages of the user's Windows profile.

use image::{DynamicImage, GenericImageView};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

thread_local! {
    static ENGINE: Option<OcrEngine> = OcrEngine::TryCreateFromUserProfileLanguages().ok();
}

/// Whether Windows has an OCR language installed for this user.
pub fn available() -> bool {
    ENGINE.with(|e| e.is_some())
}

/// The text in a picture, a line per line it found; `None` if Windows can't read it.
pub fn recognize(img: &DynamicImage) -> Option<String> {
    crate::winmedia::com();
    ENGINE.with(|engine| {
        let engine = engine.as_ref()?;
        let max = OcrEngine::MaxImageDimension().unwrap_or(4000).max(1000) as f32;
        let (w, h) = img.dimensions();
        if w < 8 || h < 8 {
            return Some(String::new());
        }
        // Small screenshots read better a little larger; the engine has a size limit.
        let longest = w.max(h) as f32;
        let k = if longest < 1000.0 { (2.0f32).min(max / longest) } else { (max / longest).min(1.0) };
        let scaled;
        let src = if (k - 1.0).abs() > 0.01 {
            scaled = img.resize((w as f32 * k).round() as u32, (h as f32 * k).round() as u32, image::imageops::FilterType::CatmullRom);
            &scaled
        } else {
            img
        };
        let rgba = src.to_rgba8();
        let (bw, bh) = rgba.dimensions();
        let mut bgra = rgba.into_raw();
        for p in bgra.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        let writer = DataWriter::new().ok()?;
        writer.WriteBytes(&bgra).ok()?;
        let buffer = writer.DetachBuffer().ok()?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, bw as i32, bh as i32).ok()?;
        let result = engine.RecognizeAsync(&bitmap).ok()?.join().ok()?;
        let lines = result.Lines().ok()?;
        let mut out = Vec::new();
        for line in lines {
            if let Ok(t) = line.Text() {
                let t = t.to_string_lossy();
                if readable(t.trim()) {
                    out.push(t.trim().to_string());
                }
            }
        }
        Some(out.join("\n"))
    })
}

/// Whether a line looks like text rather than noise read off texture or art: mostly letters and
/// digits, with at least a short word in it.
fn readable(line: &str) -> bool {
    let chars: Vec<char> = line.chars().filter(|c| !c.is_whitespace()).collect();
    if chars.is_empty() {
        return false;
    }
    let alnum = chars.iter().filter(|c| c.is_alphanumeric()).count();
    let word = line.split(|c: char| !c.is_alphanumeric()).any(|w| w.chars().count() >= 3 && w.chars().any(char::is_alphabetic));
    let number = line.chars().filter(|c| c.is_ascii_digit()).count() >= 2;
    alnum * 10 >= chars.len() * 7 && (word || number)
}

#[cfg(test)]
mod tests {
    use super::readable;

    #[test]
    fn keeps_text_drops_noise() {
        assert!(readable("Invite to Project"));
        assert!(readable("12.6 MB of 12.6 MB"));
        assert!(readable("juma@alignui.com"));
        assert!(!readable("Pr%»:•,• poecy"));
        assert!(!readable("o"));
        assert!(!readable("x"));
    }
}
