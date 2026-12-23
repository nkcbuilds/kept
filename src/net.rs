//! Outgoing HTTP: page metadata for bookmarks and downloads of images the extension or an agent
//! points at.

use std::io::Read;
use std::time::Duration;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36 Kept/0.2";
pub const MAX_DOWNLOAD: u64 = 512 * 1024 * 1024;

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .user_agent(UA)
        .redirects(8)
        .build()
}

#[derive(Debug, Default, Clone)]
pub struct Meta {
    pub title: String,
    pub description: String,
    pub image: String,
    pub icon: String,
    pub site: String,
}

pub struct Download {
    pub bytes: Vec<u8>,
    pub mime: String,
    pub filename: Option<String>,
}

pub fn download(url: &str, referer: Option<&str>) -> Result<Download, String> {
    if let Some(rest) = url.strip_prefix("data:") {
        let (head, data) = rest.split_once(',').ok_or("bad data URL")?;
        let mime = head.split(';').next().unwrap_or("").to_string();
        let bytes = if head.ends_with(";base64") {
            crate::server::b64_decode(data).ok_or("bad base64")?
        } else {
            data.as_bytes().to_vec()
        };
        return Ok(Download { bytes, mime, filename: None });
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("only http(s) URLs can be downloaded".into());
    }
    let mut req = agent().get(url).set("Accept", "image/avif,image/webp,image/*,video/*,*/*;q=0.8");
    if let Some(r) = referer.filter(|r| r.starts_with("http")) {
        req = req.set("Referer", r);
    }
    let resp = req.call().map_err(|e| e.to_string())?;
    let mime = resp.content_type().to_string();
    let filename = url
        .split(['?', '#'])
        .next()
        .and_then(|p| p.rsplit('/').next())
        .filter(|s| !s.is_empty() && s.contains('.'))
        .map(percent_decode);
    let mut bytes = Vec::new();
    resp.into_reader().take(MAX_DOWNLOAD).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(Download { bytes, mime, filename })
}

pub fn fetch_meta(url: &str) -> Result<Meta, String> {
    let resp = agent()
        .get(url)
        .set("Accept", "text/html,application/xhtml+xml;q=0.9,*/*;q=0.5")
        .call()
        .map_err(|e| e.to_string())?;
    let final_url = resp.get_url().to_string();
    let mut body = Vec::new();
    resp.into_reader().take(2 * 1024 * 1024).read_to_end(&mut body).map_err(|e| e.to_string())?;
    let html = String::from_utf8_lossy(&body);
    Ok(parse_meta(&html, &final_url))
}

pub fn parse_meta(html: &str, base: &str) -> Meta {
    let head_end = html.to_ascii_lowercase().find("</head>").unwrap_or(html.len().min(400_000));
    let head = &html[..head_end.min(html.len())];
    let mut m = Meta::default();
    for tag in tags(head, "meta") {
        let key = attr(tag, "property").or_else(|| attr(tag, "name")).unwrap_or_default().to_ascii_lowercase();
        let Some(content) = attr(tag, "content") else { continue };
        let content = decode_entities(&content);
        match key.as_str() {
            "og:title" | "twitter:title" if m.title.is_empty() => m.title = content,
            "og:description" | "twitter:description" | "description" if m.description.is_empty() => m.description = content,
            "og:image" | "og:image:url" | "twitter:image" | "twitter:image:src" if m.image.is_empty() => m.image = content,
            "og:site_name" if m.site.is_empty() => m.site = content,
            _ => {}
        }
    }
    if m.title.is_empty() {
        let lower = head.to_ascii_lowercase();
        if let Some(a) = lower.find("<title")
            && let Some(b) = lower[a..].find('>')
            && let Some(c) = lower[a + b..].find("</title>")
        {
            m.title = decode_entities(head[a + b + 1..a + b + c].trim());
        }
    }
    for tag in tags(head, "link") {
        let rel = attr(tag, "rel").unwrap_or_default().to_ascii_lowercase();
        if rel.split_whitespace().any(|r| r == "icon" || r == "apple-touch-icon")
            && let Some(href) = attr(tag, "href")
            && (m.icon.is_empty() || rel.contains("apple"))
        {
            m.icon = href;
        }
    }
    m.image = resolve(base, &m.image);
    m.icon = resolve(base, &m.icon);
    m
}

fn tags<'a>(html: &'a str, name: &str) -> Vec<&'a str> {
    let lower = html.to_ascii_lowercase();
    let needle = format!("<{name}");
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = lower[at..].find(&needle) {
        let start = at + i;
        let Some(end) = lower[start..].find('>') else { break };
        out.push(&html[start..start + end]);
        at = start + end;
    }
    out
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let before = lower[..at].chars().last().unwrap_or(' ');
        if !before.is_whitespace() {
            continue;
        }
        let rest = tag[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let q = rest.chars().next()?;
        if q == '"' || q == '\'' {
            let end = rest[1..].find(q)?;
            return Some(rest[1..1 + end].to_string());
        }
        let end = rest.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(rest.len());
        return Some(rest[..end].to_string());
    }
    None
}

pub fn resolve(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.is_empty() || href.starts_with("http://") || href.starts_with("https://") || href.starts_with("data:") {
        return href.to_string();
    }
    let scheme = base.split("://").next().unwrap_or("https");
    if href.starts_with("//") {
        return format!("{scheme}:{href}");
    }
    let after = base.split("://").nth(1).unwrap_or("");
    let host = after.split(['/', '?', '#']).next().unwrap_or("");
    let origin = format!("{scheme}://{host}");
    if href.starts_with('/') {
        return format!("{origin}{href}");
    }
    let path = after[host.len()..].split(['?', '#']).next().unwrap_or("/");
    let dir = path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    format!("{origin}{dir}/{href}")
}

fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_og_tags() {
        let html = r#"<html><head><title>Fallback</title>
            <meta property="og:title" content="Hello &amp; welcome">
            <meta name="description" content="A page">
            <meta property="og:image" content="/img/cover.png">
            <link rel="icon" href="favicon.ico"></head><body></body></html>"#;
        let m = parse_meta(html, "https://example.com/blog/post");
        assert_eq!(m.title, "Hello & welcome");
        assert_eq!(m.description, "A page");
        assert_eq!(m.image, "https://example.com/img/cover.png");
        assert_eq!(m.icon, "https://example.com/blog/favicon.ico");
    }
}
