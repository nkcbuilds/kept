//! Which items a view shows: sidebar sections, smart-folder rules, the search box and the filter
//! bar, plus sorting and the sidebar counts.

use std::collections::HashMap;

use crate::library::{Library, now_ms};
use crate::media::{dist, parse_hex};
use crate::model::*;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum View {
    #[default]
    All,
    Uncategorized,
    Untagged,
    Recent,
    Likes,
    Trash,
    AllTags,
    Folder(String),
    Smart(String),
    Tag(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Landscape,
    Portrait,
    Square,
    Panorama,
}

impl Shape {
    pub const ALL: [Shape; 4] = [Shape::Landscape, Shape::Portrait, Shape::Square, Shape::Panorama];
    pub fn label(self) -> &'static str {
        match self {
            Shape::Landscape => "Landscape",
            Shape::Portrait => "Portrait",
            Shape::Square => "Square",
            Shape::Panorama => "Panorama",
        }
    }
    fn matches(self, it: &Item) -> bool {
        if it.width == 0 || it.height == 0 {
            return false;
        }
        let r = it.width as f32 / it.height as f32;
        match self {
            Shape::Square => (0.95..=1.05).contains(&r),
            Shape::Landscape => r > 1.05 && r < 2.2,
            Shape::Portrait => r < 0.95,
            Shape::Panorama => r >= 2.2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DateRange {
    Today,
    Week,
    Month,
    Year,
}

impl DateRange {
    pub const ALL: [DateRange; 4] = [DateRange::Today, DateRange::Week, DateRange::Month, DateRange::Year];
    pub fn label(self) -> &'static str {
        match self {
            DateRange::Today => "Today",
            DateRange::Week => "Last 7 days",
            DateRange::Month => "Last 30 days",
            DateRange::Year => "Last 12 months",
        }
    }
    fn days(self) -> i64 {
        match self {
            DateRange::Today => 1,
            DateRange::Week => 7,
            DateRange::Month => 30,
            DateRange::Year => 365,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filters {
    pub query: String,
    pub kinds: Vec<Kind>,
    pub exts: Vec<String>,
    pub tags: Vec<String>,
    pub min_rating: u8,
    pub color: Option<String>,
    pub shape: Option<Shape>,
    pub date: Option<DateRange>,
    pub has_notes: bool,
    pub has_url: bool,
}

impl Filters {
    /// Filter-bar conditions in use (the search box doesn't count).
    pub fn active(&self) -> usize {
        usize::from(!self.kinds.is_empty())
            + usize::from(!self.exts.is_empty())
            + usize::from(!self.tags.is_empty())
            + usize::from(self.min_rating > 0)
            + usize::from(self.color.is_some())
            + usize::from(self.shape.is_some())
            + usize::from(self.date.is_some())
            + usize::from(self.has_notes)
            + usize::from(self.has_url)
    }
    pub fn clear_bar(&mut self) {
        let q = std::mem::take(&mut self.query);
        *self = Filters { query: q, ..Default::default() };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum SortKey {
    #[default]
    Added,
    Modified,
    Name,
    Rating,
    Size,
    Dimensions,
    Kind,
    Random,
}

impl SortKey {
    pub const ALL: [SortKey; 8] = [
        SortKey::Added,
        SortKey::Modified,
        SortKey::Name,
        SortKey::Rating,
        SortKey::Size,
        SortKey::Dimensions,
        SortKey::Kind,
        SortKey::Random,
    ];
    pub fn label(self) -> &'static str {
        match self {
            SortKey::Added => "Date added",
            SortKey::Modified => "Date modified",
            SortKey::Name => "Name",
            SortKey::Rating => "Rating",
            SortKey::Size => "File size",
            SortKey::Dimensions => "Dimensions",
            SortKey::Kind => "Type",
            SortKey::Random => "Random",
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            SortKey::Added => "added",
            SortKey::Modified => "modified",
            SortKey::Name => "name",
            SortKey::Rating => "rating",
            SortKey::Size => "size",
            SortKey::Dimensions => "dimensions",
            SortKey::Kind => "kind",
            SortKey::Random => "random",
        }
    }
    pub fn from_id(s: &str) -> Option<SortKey> {
        SortKey::ALL.into_iter().find(|k| k.id() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Sort {
    pub key: SortKey,
    pub desc: bool,
    pub seed: u64,
}

impl Default for Sort {
    fn default() -> Self {
        Sort { key: SortKey::Added, desc: true, seed: 7 }
    }
}

pub fn in_view(lib: &Library, it: &Item, view: &View, folder_set: &[String]) -> bool {
    match view {
        View::Trash => !it.is_live(),
        _ if !it.is_live() => false,
        View::All | View::AllTags => true,
        View::Uncategorized => it.folders.is_empty(),
        View::Untagged => it.tags.is_empty(),
        View::Likes => it.liked,
        View::Recent => now_ms() - it.added < 7 * 86_400_000,
        View::Folder(_) => it.folders.iter().any(|f| folder_set.contains(f)),
        View::Tag(t) => it.has_tag(t),
        View::Smart(id) => lib
            .data
            .smart_folders
            .iter()
            .find(|s| &s.id == id)
            .is_some_and(|s| matches_smart(lib, it, s)),
    }
}

pub fn matches_smart(lib: &Library, it: &Item, s: &SmartFolder) -> bool {
    if s.rules.is_empty() {
        return true;
    }
    if s.match_all {
        s.rules.iter().all(|r| matches_rule(lib, it, r))
    } else {
        s.rules.iter().any(|r| matches_rule(lib, it, r))
    }
}

pub fn matches_rule(lib: &Library, it: &Item, r: &Rule) -> bool {
    let v = r.value.trim().to_lowercase();
    if r.field.numeric() {
        let x: f64 = match r.field {
            RuleField::Rating => it.rating as f64,
            RuleField::Width => it.width as f64,
            RuleField::Height => it.height as f64,
            RuleField::Size => it.size as f64 / 1024.0,
            RuleField::AddedDays => (now_ms() - it.added) as f64 / 86_400_000.0,
            _ => 0.0,
        };
        let Ok(n) = v.parse::<f64>() else { return true };
        return match r.op {
            RuleOp::Gte => x >= n,
            RuleOp::Lte => x <= n,
            RuleOp::Is => (x - n).abs() < 0.5,
            _ => true,
        };
    }
    if r.field == RuleField::Color {
        return color_match(it, &v, 60.0);
    }
    let texts: Vec<String> = match r.field {
        RuleField::Name => vec![it.name.to_lowercase()],
        RuleField::Tags => it.tags.clone(),
        RuleField::Kind => vec![it.kind.label().to_lowercase()],
        RuleField::Ext => vec![it.ext.to_lowercase()],
        RuleField::Url => vec![it.url.to_lowercase(), it.source_url.to_lowercase()],
        RuleField::Note => vec![it.note.to_lowercase()],
        RuleField::Description => vec![it.description.to_lowercase()],
        RuleField::Folder => it.folders.iter().map(|f| lib.folder_path_name(f).to_lowercase()).collect(),
        _ => vec![],
    };
    let empty = texts.iter().all(|t| t.is_empty());
    match r.op {
        RuleOp::Empty => empty,
        RuleOp::NotEmpty => !empty,
        RuleOp::Contains => texts.iter().any(|t| t.contains(&v)),
        RuleOp::NotContains => !texts.iter().any(|t| t.contains(&v)),
        RuleOp::Is => texts.contains(&v),
        RuleOp::IsNot => !texts.contains(&v),
        _ => true,
    }
}

pub fn color_match(it: &Item, hex: &str, tolerance: f32) -> bool {
    let Some(c) = parse_hex(hex) else { return true };
    it.palette.iter().any(|s| s.ratio > 0.04 && parse_hex(&s.hex).is_some_and(|p| dist(p, c) < tolerance))
}

pub fn text_match(it: &Item, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
        it.name, it.description, it.note, it.url, it.site, it.ext, it.content, it.tags.join(" ")
    )
    .to_lowercase();
    q.to_lowercase().split_whitespace().all(|w| {
        if let Some(tag) = w.strip_prefix('#') {
            it.tags.iter().any(|t| t.starts_with(tag))
        } else if let Some(neg) = w.strip_prefix('-').filter(|n| !n.is_empty()) {
            !hay.contains(neg)
        } else {
            hay.contains(w)
        }
    })
}

pub fn matches_filters(it: &Item, f: &Filters) -> bool {
    if !text_match(it, &f.query) {
        return false;
    }
    if !f.kinds.is_empty() && !f.kinds.contains(&it.kind) {
        return false;
    }
    if !f.exts.is_empty() && !f.exts.iter().any(|e| e.eq_ignore_ascii_case(&it.ext)) {
        return false;
    }
    if !f.tags.is_empty() && !f.tags.iter().all(|t| it.has_tag(t)) {
        return false;
    }
    if f.min_rating > 0 && it.rating < f.min_rating {
        return false;
    }
    if let Some(c) = &f.color
        && !color_match(it, c, 48.0)
    {
        return false;
    }
    if let Some(s) = f.shape
        && !s.matches(it)
    {
        return false;
    }
    if let Some(d) = f.date
        && now_ms() - it.added > d.days() * 86_400_000
    {
        return false;
    }
    if f.has_notes && it.note.trim().is_empty() {
        return false;
    }
    if f.has_url && it.url.trim().is_empty() {
        return false;
    }
    true
}

fn hash(seed: u64, s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ seed;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

/// Indices into `lib.data.items` for a view, filtered and sorted.
pub fn query(lib: &Library, view: &View, f: &Filters, sort: Sort) -> Vec<usize> {
    let folder_set = match view {
        View::Folder(id) => lib.descendants(id),
        _ => Vec::new(),
    };
    let items = &lib.data.items;
    let mut out: Vec<usize> = (0..items.len())
        .filter(|&i| in_view(lib, &items[i], view, &folder_set) && matches_filters(&items[i], f))
        .collect();
    sort_indices(items, &mut out, sort);
    out
}

pub fn sort_indices(items: &[Item], v: &mut [usize], sort: Sort) {
    use std::cmp::Ordering;
    v.sort_by(|&a, &b| {
        let (x, y) = (&items[a], &items[b]);
        let o = match sort.key {
            SortKey::Added => x.added.cmp(&y.added),
            SortKey::Modified => x.modified.cmp(&y.modified),
            SortKey::Name => x.name.to_lowercase().cmp(&y.name.to_lowercase()),
            SortKey::Rating => x.rating.cmp(&y.rating),
            SortKey::Size => x.size.cmp(&y.size),
            SortKey::Dimensions => (x.width as u64 * x.height as u64).cmp(&(y.width as u64 * y.height as u64)),
            SortKey::Kind => x.kind.label().cmp(y.kind.label()).then(x.ext.cmp(&y.ext)),
            SortKey::Random => hash(sort.seed, &x.id).cmp(&hash(sort.seed, &y.id)),
        };
        let o = if sort.desc && sort.key != SortKey::Random { o.reverse() } else { o };
        if o == Ordering::Equal { y.added.cmp(&x.added) } else { o }
    });
}

#[derive(Default, Clone, Debug)]
pub struct Counts {
    pub all: usize,
    pub uncategorized: usize,
    pub untagged: usize,
    pub recent: usize,
    pub trash: usize,
    pub liked: usize,
    pub size: u64,
    pub kinds: [usize; 5],
    pub tags: usize,
    pub folders: HashMap<String, usize>,
    pub smart: HashMap<String, usize>,
}

pub fn counts(lib: &Library) -> Counts {
    let mut c = Counts::default();
    let now = now_ms();
    let mut tags = std::collections::HashSet::new();
    for it in &lib.data.items {
        if !it.is_live() {
            c.trash += 1;
            continue;
        }
        c.all += 1;
        c.size += it.size;
        if it.liked {
            c.liked += 1;
        }
        if let Some(k) = crate::model::Kind::ALL.iter().position(|k| *k == it.kind) {
            c.kinds[k] += 1;
        }
        if it.folders.is_empty() {
            c.uncategorized += 1;
        }
        if it.tags.is_empty() {
            c.untagged += 1;
        }
        if now - it.added < 7 * 86_400_000 {
            c.recent += 1;
        }
        for t in &it.tags {
            tags.insert(t.as_str());
        }
        for f in &it.folders {
            *c.folders.entry(f.clone()).or_default() += 1;
        }
    }
    c.tags = tags.len();
    for s in &lib.data.smart_folders {
        let n = lib.data.items.iter().filter(|it| it.is_live() && matches_smart(lib, it, s)).count();
        c.smart.insert(s.id.clone(), n);
    }
    c
}
