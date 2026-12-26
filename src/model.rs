//! The library's data: items, folders and smart folders, as stored in `library.json`.
//!
//! Every field an agent may want is plain JSON, so tools can also read the file directly.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Image,
    Video,
    Link,
    Note,
    File,
    Audio,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Image => "Image",
            Kind::Video => "Video",
            Kind::Link => "Link",
            Kind::Note => "Note",
            Kind::File => "File",
            Kind::Audio => "Audio",
        }
    }
    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s.to_ascii_lowercase().as_str() {
            "image" | "images" => Kind::Image,
            "video" | "videos" => Kind::Video,
            "link" | "links" | "page" | "bookmark" => Kind::Link,
            "note" | "notes" | "text" => Kind::Note,
            "file" | "files" | "document" | "documents" => Kind::File,
            "audio" | "sound" | "music" => Kind::Audio,
            _ => return None,
        })
    }
    pub const ALL: [Kind; 6] = [Kind::Image, Kind::Video, Kind::Audio, Kind::Link, Kind::Note, Kind::File];
}

/// One colour of an item's palette: `hex` like `#a1b2c3`, `ratio` its share of the picture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Swatch {
    pub hex: String,
    pub ratio: f32,
}

fn is_false(b: &bool) -> bool {
    !*b
}
fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}
fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}
fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}
fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}
fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}
fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: String,
    pub kind: Kind,
    /// Display name (Eagle's "Name").
    pub name: String,
    /// Lowercase file extension without the dot (`png`, `mp4`, …); empty for links and notes.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ext: String,
    /// Path of the stored file, relative to the library folder (`files/<id>.<ext>`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Path of the generated thumbnail, relative to the library folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
    /// Where it came from: the page it was saved from, or the link itself.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// The direct media URL when saved from the web.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source_url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub site: String,
    /// Short description written for AI agents: what this is and why it was kept.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Personal notes (Eagle's "Notes"/annotation).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Body text for notes.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub content: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Folder ids; an item can sit in several folders.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<String>,
    /// 0 (unrated) to 5 stars.
    #[serde(skip_serializing_if = "is_zero_u8")]
    pub rating: u8,
    /// Hearted (the sidebar's Likes).
    #[serde(skip_serializing_if = "is_false")]
    pub liked: bool,
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub width: u32,
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub height: u32,
    /// File size in bytes.
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub size: u64,
    /// Seconds, for video.
    #[serde(skip_serializing_if = "is_zero_f64")]
    pub duration: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub palette: Vec<Swatch>,
    /// Milliseconds since the Unix epoch.
    pub added: i64,
    pub modified: i64,
    /// Set while the item sits in the trash.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted: Option<i64>,
    /// `extension`, `agent`, `drop`, `paste`, `import`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub origin: String,
    /// The thumbnail could not be made; the grid shows a placeholder.
    #[serde(skip_serializing_if = "is_false")]
    pub thumb_failed: bool,
    /// A large preview for Quick Look, for formats Kept can't draw itself (PSD, PDF, RAW…).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    /// Pages, for PDF and other documents.
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub pages: u32,
    /// Content hash of the stored file (xxh3-128, hex), for finding duplicates.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hash: String,
    /// Perceptual difference hash of the picture (64 bits, hex), for finding similar images.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub dhash: String,
    /// Comments pinned to areas of the picture.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
    /// The text in the picture, read by Windows' OCR (a line per line); `None` until it's been
    /// read, empty when there's none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ocr: Option<String>,
    /// For a video: a filmstrip of `STRIP_FRAMES` evenly spaced frames side by side
    /// (`thumbs/<id>.strip.jpg`), for scrubbing by hovering the tile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strip: Option<String>,
    /// When a model last described and tagged it (ms since the epoch), and which one.
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub ai_at: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ai_by: String,
}

/// How many frames a video's filmstrip holds.
pub const STRIP_FRAMES: u32 = 12;

/// How many frames across and down a video's filmstrip sheet has: more for a longer video.
pub fn sheet_shape(duration: f64) -> (u32, u32) {
    match duration {
        d if d < 10.0 => (6, 4),
        d if d < 60.0 => (8, 5),
        d if d < 300.0 => (8, 7),
        _ => (8, 8),
    }
}

/// The frames across and down in the filmstrip at `path`: a sheet says so in its name
/// (`.sheet8x5.jpg`); an older strip is one row of `STRIP_FRAMES`.
pub fn strip_grid(path: &str) -> (u32, u32) {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.split(".sheet")
        .nth(1)
        .and_then(|rest| rest.strip_suffix(".jpg"))
        .and_then(|shape| shape.split_once('x'))
        .and_then(|(c, r)| Some((c.parse().ok()?, r.parse().ok()?)))
        .filter(|&(c, r): &(u32, u32)| c > 0 && r > 0 && c * r <= 256)
        .unwrap_or((STRIP_FRAMES, 1))
}

/// A comment on an area of an item's picture. The rectangle is in fractions of the picture's
/// width and height, so it survives any display size; `w` and `h` of 0 mark a point.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Annotation {
    pub id: String,
    #[serde(skip_serializing_if = "is_zero_f32")]
    pub x: f32,
    #[serde(skip_serializing_if = "is_zero_f32")]
    pub y: f32,
    #[serde(skip_serializing_if = "is_zero_f32")]
    pub w: f32,
    #[serde(skip_serializing_if = "is_zero_f32")]
    pub h: f32,
    pub text: String,
    pub added: i64,
    /// For a video: the moment the comment is about, in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
}

impl Item {
    pub fn is_live(&self) -> bool {
        self.deleted.is_none()
    }
    pub fn aspect(&self) -> f32 {
        if self.width > 0 && self.height > 0 {
            (self.width as f32 / self.height as f32).clamp(0.2, 5.0)
        } else {
            match self.kind {
                Kind::Link => 16.0 / 10.0,
                Kind::Note => 5.0 / 4.0,
                Kind::Video => 16.0 / 9.0,
                _ => 1.0,
            }
        }
    }
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|t| t.eq_ignore_ascii_case(tag))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
    /// Tags added to everything put into this folder (Eagle's folder auto-tag).
    pub auto_tags: Vec<String>,
    pub description: String,
    /// Hex colour of the folder icon, empty for the default.
    pub color: String,
    /// The glyph on the collection's colour tile (`star`, `arrow`, `bolt`…), empty for one
    /// picked from the id.
    pub icon: String,
    pub expanded: bool,
    pub order: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RuleField {
    #[default]
    Name,
    Tags,
    Kind,
    Ext,
    Rating,
    Color,
    Url,
    Note,
    Description,
    Width,
    Height,
    Size,
    AddedDays,
    Folder,
}

impl RuleField {
    pub const ALL: [RuleField; 14] = [
        RuleField::Name,
        RuleField::Tags,
        RuleField::Kind,
        RuleField::Ext,
        RuleField::Rating,
        RuleField::Color,
        RuleField::Url,
        RuleField::Note,
        RuleField::Description,
        RuleField::Width,
        RuleField::Height,
        RuleField::Size,
        RuleField::AddedDays,
        RuleField::Folder,
    ];
    pub fn label(self) -> &'static str {
        match self {
            RuleField::Name => "Name",
            RuleField::Tags => "Tags",
            RuleField::Kind => "Type",
            RuleField::Ext => "Format",
            RuleField::Rating => "Rating",
            RuleField::Color => "Color",
            RuleField::Url => "URL",
            RuleField::Note => "Notes",
            RuleField::Description => "Description",
            RuleField::Width => "Width (px)",
            RuleField::Height => "Height (px)",
            RuleField::Size => "File size (KB)",
            RuleField::AddedDays => "Added (days ago)",
            RuleField::Folder => "Folder",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            RuleField::Name => "name",
            RuleField::Tags => "tags",
            RuleField::Kind => "kind",
            RuleField::Ext => "ext",
            RuleField::Rating => "rating",
            RuleField::Color => "color",
            RuleField::Url => "url",
            RuleField::Note => "note",
            RuleField::Description => "description",
            RuleField::Width => "width",
            RuleField::Height => "height",
            RuleField::Size => "size",
            RuleField::AddedDays => "added_days",
            RuleField::Folder => "folder",
        }
    }
    pub fn from_key(k: &str) -> Option<RuleField> {
        RuleField::ALL.into_iter().find(|f| f.key() == k)
    }
    pub fn numeric(self) -> bool {
        matches!(self, RuleField::Rating | RuleField::Width | RuleField::Height | RuleField::Size | RuleField::AddedDays)
    }
    pub fn ops(self) -> &'static [RuleOp] {
        if self.numeric() {
            &[RuleOp::Gte, RuleOp::Lte, RuleOp::Is]
        } else if self == RuleField::Color {
            &[RuleOp::Is]
        } else {
            &[RuleOp::Contains, RuleOp::NotContains, RuleOp::Is, RuleOp::IsNot, RuleOp::Empty, RuleOp::NotEmpty]
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RuleOp {
    #[default]
    Contains,
    NotContains,
    Is,
    IsNot,
    Empty,
    NotEmpty,
    Gte,
    Lte,
}

impl RuleOp {
    pub fn label(self) -> &'static str {
        match self {
            RuleOp::Contains => "contains",
            RuleOp::NotContains => "does not contain",
            RuleOp::Is => "is",
            RuleOp::IsNot => "is not",
            RuleOp::Empty => "is empty",
            RuleOp::NotEmpty => "is not empty",
            RuleOp::Gte => "at least",
            RuleOp::Lte => "at most",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            RuleOp::Contains => "contains",
            RuleOp::NotContains => "not_contains",
            RuleOp::Is => "is",
            RuleOp::IsNot => "is_not",
            RuleOp::Empty => "empty",
            RuleOp::NotEmpty => "not_empty",
            RuleOp::Gte => "gte",
            RuleOp::Lte => "lte",
        }
    }
    pub fn from_key(k: &str) -> Option<RuleOp> {
        [
            RuleOp::Contains,
            RuleOp::NotContains,
            RuleOp::Is,
            RuleOp::IsNot,
            RuleOp::Empty,
            RuleOp::NotEmpty,
            RuleOp::Gte,
            RuleOp::Lte,
        ]
        .into_iter()
        .find(|o| o.key() == k)
    }
    pub fn takes_value(self) -> bool {
        !matches!(self, RuleOp::Empty | RuleOp::NotEmpty)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub field: RuleField,
    pub op: RuleOp,
    pub value: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SmartFolder {
    pub id: String,
    pub name: String,
    /// `true`: every rule must match; `false`: any rule.
    pub match_all: bool,
    pub rules: Vec<Rule>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryData {
    pub version: u32,
    pub name: String,
    /// When the library was made, in ms since the epoch; 0 in libraries older than the field.
    pub created: i64,
    pub folders: Vec<Folder>,
    pub smart_folders: Vec<SmartFolder>,
    pub items: Vec<Item>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filmstrip_shapes() {
        assert_eq!(strip_grid("thumbs/AB12.sheet8x5.jpg"), (8, 5));
        assert_eq!(strip_grid("C:\\lib\\thumbs\\AB12.sheet6x4.jpg"), (6, 4));
        assert_eq!(strip_grid("thumbs/AB12.strip.jpg"), (STRIP_FRAMES, 1));
        assert_eq!(strip_grid("thumbs/AB12.sheet0x4.jpg"), (STRIP_FRAMES, 1));
        assert_eq!(sheet_shape(5.0), (6, 4));
        assert_eq!(sheet_shape(3600.0), (8, 8));
    }
}
