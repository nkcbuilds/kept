//! The full-size version of a picture or video that was saved small.
//!
//! Sites show small copies: X serves `name=small`, Pinterest `236x`, Next.js `/_next/image?w=640`,
//! vibrant.design a 640 px hover loop. The same CDN usually keeps the original a URL away. These
//! rules (the same as the extension's `quality.js`) guess where; a guess counts only if it
//! downloads as the right kind of file and is bigger than what's already saved.

use url::Url;

use crate::library::Store;
use crate::model::Kind;
use crate::net;

const SIZE_PARAMS: [&str; 16] = ["w", "h", "width", "height", "fit", "crop", "resize", "dpr", "q", "quality", "auto", "fm", "scale-down-to", "max-w", "max-h", "compress"];

/// Better versions of an image URL, best first (the URL itself is not included).
pub fn better_image_urls(src: &str) -> Vec<String> {
    let Ok(u) = Url::parse(src) else { return Vec::new() };
    if !matches!(u.scheme(), "http" | "https") {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: String| {
        if s != src && !out.contains(&s) {
            out.push(s);
        }
    };
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    let path = u.path().to_string();
    let origin = format!("{}://{}", u.scheme(), u.host_str().unwrap_or(""));
    let with_param = |k: &str, v: &str| {
        let mut c = u.clone();
        let pairs: Vec<(String, String)> = c.query_pairs().filter(|(a, _)| a != k).map(|(a, b)| (a.into_owned(), b.into_owned())).collect();
        {
            let mut q = c.query_pairs_mut();
            q.clear();
            for (a, b) in &pairs {
                q.append_pair(a, b);
            }
            q.append_pair(k, v);
        }
        c.to_string()
    };
    let swap_first_segment = |to: &str| {
        let mut parts: Vec<&str> = path.splitn(3, '/').collect(); // "", first, rest
        if parts.len() == 3 {
            parts[1] = to;
        }
        format!("{origin}{}", parts.join("/"))
    };

    // X / Twitter: ?name=small|medium|large|orig.
    if host == "pbs.twimg.com" && ["/media/", "/ext_tw_video_thumb/", "/amplify_video_thumb/", "/tweet_video_thumb/"].iter().any(|p| path.starts_with(p)) {
        add(with_param("name", "orig"));
        add(with_param("name", "4096x4096"));
        add(with_param("name", "large"));
    }
    // Pinterest: /236x/… → /originals/…
    if host == "i.pinimg.com" && path.split('/').nth(1).is_some_and(|s| s.contains('x') && s.chars().next().is_some_and(|c| c.is_ascii_digit())) {
        add(swap_first_segment("originals"));
        add(swap_first_segment("736x"));
    }
    // Behance project modules: /max_808/… → /source/…
    if host.ends_with("behance.net")
        && let Some(i) = path.find("/project_modules/")
    {
        let rest = &path[i + "/project_modules/".len()..];
        if let Some(j) = rest.find('/') {
            for size in ["source", "fs", "max_3840", "2800_opt_1", "1400_opt_1"] {
                add(format!("{origin}{}/project_modules/{size}{}", &path[..i], &rest[j..]));
            }
        }
    }
    // Medium: /v2/resize:fit:700/… → /v2/…
    if host == "miro.medium.com"
        && let Some(i) = path.find("/resize:")
        && let Some(j) = path[i + 1..].find('/')
    {
        add(format!("{origin}{}{}", &path[..i], &path[i + 1 + j..]));
    }
    // Next.js / Vercel / Nuxt image optimisers: the original is in ?url=.
    let optimiser = path.ends_with("/_next/image") || path.ends_with("/_vercel/image") || path.ends_with("/_ipx/image");
    if optimiser
        && let Some((_, inner)) = u.query_pairs().find(|(k, _)| k == "url")
        && let Ok(full) = u.join(&inner)
    {
        add(full.to_string());
    }
    // Cloudflare image resizing: /cdn-cgi/image/<options>/<source>
    if let Some(rest) = path.strip_prefix("/cdn-cgi/image/")
        && let Some(j) = rest.find('/')
    {
        let inner = &rest[j + 1..];
        if inner.starts_with("http") {
            add(inner.to_string());
        } else if let Ok(full) = u.join(&format!("/{inner}")) {
            add(full.to_string());
        }
    }
    // Cloudinary: drop transformation segments (w_400,c_fill/) after /upload/.
    if host.contains("cloudinary")
        && let Some(i) = path.find("/upload/")
    {
        // A transformation is comma-separated `x_…` parts: one to three letters, then `_`.
        let transform = |seg: &str| seg.split(',').all(|p| p.find('_').is_some_and(|k| (1..=3).contains(&k) && p[..k].chars().all(|c| c.is_ascii_lowercase())));
        let segs: Vec<&str> = path[i + 8..].split('/').collect();
        let keep: Vec<&str> = segs.iter().copied().skip_while(|s| transform(s)).collect();
        if keep.len() < segs.len() && !keep.is_empty() {
            add(format!("{origin}{}/upload/{}", &path[..i], keep.join("/")));
        }
    }
    // imgix-style query resizing (imgix, Unsplash, Sanity, Contentful, Shopify, Framer, Dribbble, Jetpack).
    if u.query_pairs().any(|(k, _)| SIZE_PARAMS.contains(&k.to_ascii_lowercase().as_str())) {
        let mut c = u.clone();
        let pairs: Vec<(String, String)> = u.query_pairs().filter(|(k, _)| !SIZE_PARAMS.contains(&k.to_ascii_lowercase().as_str())).map(|(a, b)| (a.into_owned(), b.into_owned())).collect();
        if pairs.is_empty() {
            c.set_query(None);
        } else {
            let mut q = c.query_pairs_mut();
            q.clear();
            for (a, b) in &pairs {
                q.append_pair(a, b);
            }
        }
        add(c.to_string());
    }
    // Squarespace ?format=500w
    if u.query_pairs().any(|(k, v)| k == "format" && v.ends_with('w') && v[..v.len() - 1].chars().all(|c| c.is_ascii_digit())) {
        add(with_param("format", "2500w"));
    }
    // Size suffixes on the file name: Webflow "-p-500", WordPress "-300x200", Shopify "_400x".
    if let Some(bare) = strip_size_suffix(&path) {
        let q = u.query().map(|q| format!("?{q}")).unwrap_or_default();
        add(format!("{origin}{bare}{q}"));
    }
    out
}

/// `/a/shot-300x200.jpg` → `/a/shot.jpg`, and the same for "-p-500" and "_400x".
fn strip_size_suffix(path: &str) -> Option<String> {
    let (dir, file) = path.rsplit_once('/')?;
    let (stem, ext) = file.rsplit_once('.')?;
    let digits = |s: &str| !s.is_empty() && s.len() <= 4 && s.chars().all(|c| c.is_ascii_digit());
    let cut = if let Some(i) = stem.rfind("-p-").filter(|&i| digits(&stem[i + 3..])) {
        Some(i)
    } else if let Some(i) = stem.rfind('-').filter(|&i| stem[i + 1..].split_once('x').is_some_and(|(a, b)| digits(a) && digits(b))) {
        Some(i)
    } else {
        stem.rfind('_').filter(|&i| {
            let s = stem[i + 1..].trim_end_matches("@2x").trim_end_matches("@3x");
            s.split_once('x').is_some_and(|(a, b)| (digits(a) || a.is_empty()) && (digits(b) || b.is_empty()) && !(a.is_empty() && b.is_empty()))
        })
    }?;
    (cut > 0).then(|| format!("{dir}/{}.{ext}", &stem[..cut]))
}

/// A preview loop or small rendition's file name.
fn weak_video_name(file: &str) -> bool {
    let stem = file.rsplit_once('.').map(|(s, _)| s).unwrap_or(file).to_ascii_lowercase();
    stem.split(['_', '-', '.']).any(|w| matches!(w, "hover" | "preview" | "teaser" | "thumb" | "small" | "low" | "mobile" | "tiny" | "sd" | "240p" | "360p" | "480p" | "240" | "360" | "480"))
}

/// Full renditions to look for next to a preview loop, best first.
pub fn better_video_urls(src: &str) -> Vec<String> {
    let Ok(u) = Url::parse(src) else { return Vec::new() };
    let file = u.path().rsplit('/').next().unwrap_or("").to_string();
    if !weak_video_name(&file) {
        return Vec::new();
    }
    let ext = file.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).filter(|e| ["mp4", "webm", "mov", "m4v"].contains(&e.as_str())).unwrap_or_else(|| "mp4".into());
    let mut out = Vec::new();
    let mut add = |name: String| {
        let Ok(c) = u.join(&name) else { return };
        let mut c = c;
        c.set_query(u.query());
        let s = c.to_string();
        if s != src && !out.contains(&s) {
            out.push(s);
        }
    };
    for r in ["2160p", "1440p", "1080p", "720p"] {
        add(format!("{r}.{ext}"));
    }
    for n in ["source", "original", "full", "hd", "high"] {
        add(format!("{n}.{ext}"));
    }
    out
}

/// What a download is, if it's a picture: its pixel size.
fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()
}

/// What `upgrade` did.
pub enum Upgraded {
    /// A bigger file replaced the saved one: its pixel size, when known.
    Bigger(Option<(u32, u32)>),
    /// Nothing bigger was found; the saved file is the best there is.
    AlreadyBest,
}

/// Look for the full-size version of an item saved from the web and put it in place of the
/// saved file (same item, previews rebuilt). Runs off the UI thread: it downloads.
pub fn upgrade(store: &Store, id: &str) -> Result<Upgraded, String> {
    let (kind, src, page, size, dims) = {
        let lib = store.lock();
        let it = lib.get(id).ok_or("That item is gone.")?;
        (it.kind, it.source_url.clone(), it.url.clone(), it.size, (it.width, it.height))
    };
    if !src.starts_with("http") {
        return Err("Kept doesn't know where this came from, so it can't look for a bigger copy.".into());
    }
    let referer = Some(page.as_str()).filter(|p| p.starts_with("http"));
    let tries = match kind {
        Kind::Image => better_image_urls(&src),
        Kind::Video => better_video_urls(&src),
        _ => Vec::new(),
    };
    for url in tries {
        let Ok(d) = net::download(&url, referer) else { continue };
        if d.bytes.is_empty() {
            continue;
        }
        let better = match kind {
            Kind::Image => image_size(&d.bytes).filter(|&(w, h)| (w as u64) * (h as u64) > (dims.0 as u64) * (dims.1 as u64)).map(Some),
            _ => (d.mime.starts_with("video/") || d.mime.contains("octet-stream") || d.mime.is_empty()).then_some(None).filter(|_| d.bytes.len() as u64 > size),
        };
        let Some(px) = better else { continue };
        store.edit(|lib| lib.replace_file(id, &d.bytes, Some(&d.mime), &url)).map_err(|e| e.to_string())?;
        store.process(id);
        return Ok(Upgraded::Bigger(px));
    }
    Ok(Upgraded::AlreadyBest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_rules() {
        let first = |u: &str| better_image_urls(u).into_iter().next().unwrap_or_default();
        assert_eq!(first("https://pbs.twimg.com/media/HUSICa3WUAAhA0u?format=jpg&name=small"), "https://pbs.twimg.com/media/HUSICa3WUAAhA0u?format=jpg&name=orig");
        assert_eq!(first("https://i.pinimg.com/236x/ab/cd/ef/x.jpg"), "https://i.pinimg.com/originals/ab/cd/ef/x.jpg");
        assert_eq!(first("https://site.com/_next/image?url=%2Fimg%2Fhero.png&w=640&q=75"), "https://site.com/img/hero.png");
        assert_eq!(first("https://images.unsplash.com/photo-1?w=400&q=80&auto=format"), "https://images.unsplash.com/photo-1");
        assert_eq!(first("https://x.com/wp-content/uploads/shot-300x200.jpg"), "https://x.com/wp-content/uploads/shot.jpg");
        assert_eq!(first("https://res.cloudinary.com/demo/image/upload/w_400,c_fill/v123/sample.jpg"), "https://res.cloudinary.com/demo/image/upload/v123/sample.jpg");
        assert!(better_image_urls("https://plain.com/a/photo.jpg").is_empty());
    }

    #[test]
    fn video_rules() {
        let v = better_video_urls("https://cdn.vibrant.design/videos/w5bacz0/card/hover.mp4?v=77b2297d7d16");
        assert_eq!(v[1], "https://cdn.vibrant.design/videos/w5bacz0/card/1440p.mp4?v=77b2297d7d16");
        assert!(better_video_urls("https://cdn.vibrant.design/videos/w5bacz0/card/1440p.mp4").is_empty());
    }
}
