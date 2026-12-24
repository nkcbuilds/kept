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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: String,
    pub kind: Kind,
    /// Display name (Eagle's "Name").
    pub name: String,
    /// Lowercase file extension without the dot (`png`, `mp4`, …); empty for links and notes.
    pub ext: String,
    /// Path of the stored file, relative to the library folder (`files/<id>.<ext>`).
    pub file: Option<String>,
    /// Path of the generated thumbnail, relative to the library folder.
    pub thumb: Option<String>,
    /// Where it came from: the page it was saved from, or the link itself.
    pub url: String,
    /// The direct media URL when saved from the web.
    pub source_url: String,
    pub site: String,
    /// Short description written for AI agents: what this is and why it was kept.
    pub description: String,
    /// Personal notes (Eagle's "Notes"/annotation).
    pub note: String,
    /// Body text for notes.
    pub content: String,
    pub tags: Vec<String>,
    /// Folder ids; an item can sit in several folders.
    pub folders: Vec<String>,
    /// 0 (unrated) to 5 stars.
    pub rating: u8,
    /// Hearted (the sidebar's Likes).
    pub liked: bool,
    pub width: u32,
    pub height: u32,
    /// File size in bytes.
    pub size: u64,
    /// Seconds, for video.
    pub duration: f64,
    pub palette: Vec<Swatch>,
    /// Milliseconds since the Unix epoch.
    pub added: i64,
    pub modified: i64,
    /// Set while the item sits in the trash.
    pub deleted: Option<i64>,
    /// `extension`, `agent`, `drop`, `paste`, `import`.
    pub origin: String,
    /// The thumbnail could not be made; the grid shows a placeholder.
    pub thumb_failed: bool,
    /// A large preview for Quick Look, for formats Kept can't draw itself (PSD, PDF, RAW…).
    pub preview: Option<String>,
    /// Pages, for PDF and other documents.
    pub pages: u32,
    /// Content hash of the stored file (xxh3-128, hex), for finding duplicates.
    pub hash: String,
    /// Perceptual difference hash of the picture (64 bits, hex), for finding similar images.
    pub dhash: String,
    /// Comments pinned to areas of the picture.
    pub annotations: Vec<Annotation>,
}

/// A comment on an area of an item's picture. The rectangle is in fractions of the picture's
/// width and height, so it survives any display size; `w` and `h` of 0 mark a point.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Annotation {
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub text: String,
    pub added: i64,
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
