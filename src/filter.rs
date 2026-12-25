//! Which items a view shows: sidebar sections, smart-folder rules, the search box and the filter
//! bar, plus sorting and the sidebar counts.

use std::collections::{HashMap, HashSet};

use crate::library::{Library, now_ms};
use crate::media::{dist_sq, parse_hex};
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
    /// Items whose file is in the library more than once, grouped.
    Duplicates,
    /// Pictures that look like this item, nearest first.
    Similar(String),
}

/// Most bits two difference hashes may differ in and still count as similar.
pub const SIMILAR_BITS: u32 = 12;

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
    /// API/MCP-only filters (not counted in the UI filter-bar pill badge).
    pub liked_only: bool,
    pub untagged_only: bool,
    pub uncategorized_only: bool,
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

// Compiled rules & queries --------------------------------------------------------------------

struct CompiledRule {
    field: RuleField,
    op: RuleOp,
    val_lower: String,
    num: Option<f64>,
    color: Option<[f32; 3]>,
}

struct CompiledSmart {
    match_all: bool,
    rules: Vec<CompiledRule>,
    needs_folder_paths: bool,
}

impl CompiledSmart {
    fn compile(s: &SmartFolder) -> CompiledSmart {
        let mut needs_folder_paths = false;
        let rules = s
            .rules
            .iter()
            .map(|r| {
                if r.field == RuleField::Folder {
                    needs_folder_paths = true;
                }
                let val_lower = r.value.trim().to_lowercase();
                let num = if r.field.numeric() { val_lower.parse::<f64>().ok() } else { None };
                let color = if r.field == RuleField::Color { parse_hex(&val_lower) } else { None };
                CompiledRule { field: r.field, op: r.op, val_lower, num, color }
            })
            .collect();
        CompiledSmart { match_all: s.match_all, rules, needs_folder_paths }
    }

    #[inline]
    fn matches(&self, it: &Item, now: i64, folder_paths: Option<&HashMap<&str, String>>) -> bool {
        if self.rules.is_empty() {
            return true;
        }
        if self.match_all {
            self.rules.iter().all(|r| r.matches(it, now, folder_paths))
        } else {
            self.rules.iter().any(|r| r.matches(it, now, folder_paths))
        }
    }
}

impl CompiledRule {
    #[inline]
    fn matches(&self, it: &Item, now: i64, folder_paths: Option<&HashMap<&str, String>>) -> bool {
        if self.field.numeric() {
            let Some(n) = self.num else { return true };
            let x: f64 = match self.field {
                RuleField::Rating => it.rating as f64,
                RuleField::Width => it.width as f64,
                RuleField::Height => it.height as f64,
                RuleField::Size => it.size as f64 / 1024.0,
                RuleField::AddedDays => (now - it.added) as f64 / 86_400_000.0,
                _ => 0.0,
            };
            return match self.op {
                RuleOp::Gte => x >= n,
                RuleOp::Lte => x <= n,
                RuleOp::Is => (x - n).abs() < 0.5,
                _ => true,
            };
        }
        if self.field == RuleField::Color {
            return match self.color {
                Some(c) => color_match_rgb(it, c, 60.0 * 60.0),
                None => true,
            };
        }
        let v = self.val_lower.as_str();
        match self.field {
            RuleField::Name => test_texts(self.op, v, std::iter::once(it.name.as_str())),
            RuleField::Tags => test_texts(self.op, v, it.tags.iter().map(|t| t.as_str())),
            RuleField::Kind => test_texts(self.op, v, std::iter::once(it.kind.label())),
            RuleField::Ext => test_texts(self.op, v, std::iter::once(it.ext.as_str())),
            RuleField::Url => test_texts(self.op, v, [it.url.as_str(), it.source_url.as_str()].into_iter()),
            RuleField::Note => test_texts(self.op, v, std::iter::once(it.note.as_str())),
            RuleField::Description => test_texts(self.op, v, std::iter::once(it.description.as_str())),
            RuleField::Folder => match folder_paths {
                Some(fp) => test_texts(self.op, v, it.folders.iter().filter_map(|f| fp.get(f.as_str()).map(String::as_str))),
                None => test_texts(self.op, v, std::iter::empty()),
            },
            _ => test_texts(self.op, v, std::iter::empty()),
        }
    }
}

fn build_folder_paths(lib: &Library) -> HashMap<&str, String> {
    lib.data.folders.iter().map(|f| (f.id.as_str(), lib.folder_path_name(&f.id))).collect()
}

pub fn matches_smart(lib: &Library, it: &Item, s: &SmartFolder) -> bool {
    let compiled = CompiledSmart::compile(s);
    let fp = compiled.needs_folder_paths.then(|| build_folder_paths(lib));
    compiled.matches(it, now_ms(), fp.as_ref())
}

#[inline]
fn test_texts<'a>(op: RuleOp, v: &str, mut texts: impl Iterator<Item = &'a str>) -> bool {
    let eq = |t: &str| {
        if t.is_ascii() && v.is_ascii() {
            t.eq_ignore_ascii_case(v)
        } else {
            t.to_lowercase() == v
        }
    };
    match op {
        RuleOp::Empty => texts.all(|t| t.is_empty()),
        RuleOp::NotEmpty => !texts.all(|t| t.is_empty()),
        RuleOp::Contains => texts.any(|t| ci_contains(t, v)),
        RuleOp::NotContains => !texts.any(|t| ci_contains(t, v)),
        RuleOp::Is => texts.any(eq),
        RuleOp::IsNot => !texts.any(eq),
        _ => true,
    }
}

/// Whether `hay` contains `needle_lower` (already lowercase), ignoring case, without
/// allocating when `hay` is ASCII. Jumps directly to matching first bytes.
#[inline]
pub fn ci_contains(hay: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if hay.is_ascii() && needle_lower.is_ascii() {
        let (h, n) = (hay.as_bytes(), needle_lower.as_bytes());
        let nlen = n.len();
        if h.len() < nlen {
            return false;
        }
        let b0 = n[0];
        let b0_up = b0.to_ascii_uppercase();
        let limit = h.len() - nlen;
        let mut i = 0;
        while i <= limit {
            let Some(off) = h[i..=limit].iter().position(|&b| b == b0 || b == b0_up) else {
                return false;
            };
            let pos = i + off;
            if nlen == 1 || h[pos + 1..pos + nlen].eq_ignore_ascii_case(&n[1..]) {
                return true;
            }
            i = pos + 1;
        }
        return false;
    }
    hay.to_lowercase().contains(needle_lower)
}

#[inline]
fn color_match_rgb(it: &Item, target: [f32; 3], tol_sq: f32) -> bool {
    it.palette.iter().any(|s| s.ratio > 0.04 && parse_hex(&s.hex).is_some_and(|p| dist_sq(p, target) < tol_sq))
}

enum Term {
    Kind(Kind, bool),
    Ext(String, bool),
    MinRating(u8),
    Flag(QueryFlag, bool),
    Tag(String, bool),
    Neg(String),
    Pos(String),
}

#[derive(Clone, Copy)]
enum QueryFlag {
    Liked,
    Untagged,
    Inbox,
    Notes,
    Url,
}

/// Split a query into tokens, keeping `"quoted phrases"` and `-"excluded phrases"` together.
fn tokenize_query(q: &str) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    let mut chars = q.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let mut neg = false;
        if c == '-' {
            let mut look = chars.clone();
            look.next();
            if look.peek().is_some_and(|&n| !n.is_whitespace()) {
                neg = true;
                chars.next();
            }
        }
        let mut tok = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            for ch in chars.by_ref() {
                if ch == '"' {
                    break;
                }
                tok.push(ch);
            }
        } else {
            while let Some(&ch) = chars.peek() {
                if ch.is_whitespace() {
                    break;
                }
                chars.next();
                tok.push(ch);
            }
        }
        if !tok.is_empty() {
            out.push((neg, tok));
        }
    }
    out
}

struct CompiledQuery {
    terms: Vec<Term>,
}

impl CompiledQuery {
    fn compile(query: &str) -> CompiledQuery {
        let q = query.trim();
        if q.is_empty() {
            return CompiledQuery { terms: Vec::new() };
        }
        let lower = q.to_lowercase();
        let mut cheap = Vec::new();
        let mut text = Vec::new();
        for (neg, tok) in tokenize_query(&lower) {
            if let Some(tag) = tok.strip_prefix('#').filter(|t| !t.is_empty()) {
                cheap.push(Term::Tag(tag.to_string(), !neg));
            } else if let Some(val) = tok.strip_prefix("type:").and_then(Kind::parse) {
                cheap.push(Term::Kind(val, !neg));
            } else if let Some(ext) = tok.strip_prefix("ext:").map(|e| e.trim_start_matches('.')).filter(|e| !e.is_empty()) {
                cheap.push(Term::Ext(ext.to_string(), !neg));
            } else if !neg
                && let Some(r) = tok.strip_prefix("rating:").and_then(|v| v.trim_end_matches('+').parse::<u8>().ok())
            {
                cheap.push(Term::MinRating(r.min(5)));
            } else if let Some(flag) = tok.strip_prefix("is:").and_then(|v| match v {
                "liked" | "like" | "heart" | "hearted" => Some(QueryFlag::Liked),
                "untagged" => Some(QueryFlag::Untagged),
                "inbox" | "uncategorized" => Some(QueryFlag::Inbox),
                "notes" | "noted" => Some(QueryFlag::Notes),
                "url" | "link" => Some(QueryFlag::Url),
                _ => None,
            }) {
                cheap.push(Term::Flag(flag, !neg));
            } else if neg {
                text.push(Term::Neg(tok));
            } else {
                text.push(Term::Pos(tok));
            }
        }
        // Evaluate O(1) structured predicates before multi-field substring scans.
        cheap.extend(text);
        CompiledQuery { terms: cheap }
    }

    #[inline]
    fn matches(&self, it: &Item) -> bool {
        if self.terms.is_empty() {
            return true;
        }
        let has = |w: &str| {
            ci_contains(&it.name, w)
                || it.tags.iter().any(|t| ci_contains(t, w))
                || (!it.description.is_empty() && ci_contains(&it.description, w))
                || (!it.note.is_empty() && ci_contains(&it.note, w))
                || (!it.url.is_empty() && ci_contains(&it.url, w))
                || (!it.site.is_empty() && ci_contains(&it.site, w))
                || (!it.ext.is_empty() && ci_contains(&it.ext, w))
                || (!it.content.is_empty() && ci_contains(&it.content, w))
                || it.ocr.as_deref().is_some_and(|t| !t.is_empty() && ci_contains(t, w))
        };
        self.terms.iter().all(|term| match term {
            Term::Kind(k, want) => (it.kind == *k) == *want,
            Term::Ext(e, want) => it.ext.eq_ignore_ascii_case(e) == *want,
            Term::MinRating(r) => it.rating >= *r,
            Term::Flag(f, want) => {
                let hit = match f {
                    QueryFlag::Liked => it.liked,
                    QueryFlag::Untagged => it.tags.is_empty(),
                    QueryFlag::Inbox => it.folders.is_empty(),
                    QueryFlag::Notes => !it.note.trim().is_empty(),
                    QueryFlag::Url => !it.url.trim().is_empty(),
                };
                hit == *want
            }
            Term::Tag(tag, want) => it.tags.iter().any(|t| t.starts_with(tag.as_str())) == *want,
            Term::Neg(neg) => !has(neg),
            Term::Pos(pos) => has(pos),
        })
    }
}

#[cfg(test)]
pub fn text_match(it: &Item, query: &str) -> bool {
    CompiledQuery::compile(query).matches(it)
}

struct CompiledFilters<'a> {
    f: &'a Filters,
    query: CompiledQuery,
    color: Option<[f32; 3]>,
    date_cutoff: Option<i64>,
}

impl<'a> CompiledFilters<'a> {
    fn compile(f: &'a Filters, now: i64) -> CompiledFilters<'a> {
        CompiledFilters {
            f,
            query: CompiledQuery::compile(&f.query),
            color: f.color.as_deref().and_then(parse_hex),
            date_cutoff: f.date.map(|d| now - d.days() * 86_400_000),
        }
    }

    #[inline]
    fn matches(&self, it: &Item) -> bool {
        let f = self.f;
        // Cheap O(1) checks first to reject non-matches before substring or palette scans.
        if f.liked_only && !it.liked {
            return false;
        }
        if f.untagged_only && !it.tags.is_empty() {
            return false;
        }
        if f.uncategorized_only && !it.folders.is_empty() {
            return false;
        }
        if f.min_rating > 0 && it.rating < f.min_rating {
            return false;
        }
        if !f.kinds.is_empty() && !f.kinds.contains(&it.kind) {
            return false;
        }
        if let Some(cutoff) = self.date_cutoff
            && it.added < cutoff
        {
            return false;
        }
        if let Some(s) = f.shape
            && !s.matches(it)
        {
            return false;
        }
        if f.has_notes && it.note.trim().is_empty() {
            return false;
        }
        if f.has_url && it.url.trim().is_empty() {
            return false;
        }
        if !f.exts.is_empty() && !f.exts.iter().any(|e| e.eq_ignore_ascii_case(&it.ext)) {
            return false;
        }
        if !f.tags.is_empty() && !f.tags.iter().all(|t| it.has_tag(t)) {
            return false;
        }
        if let Some(c) = self.color
            && !color_match_rgb(it, c, 48.0 * 48.0)
        {
            return false;
        }
        self.query.matches(it)
    }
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
    let now = now_ms();
    let recent_cutoff = now - 7 * 86_400_000;
    let cf = CompiledFilters::compile(f, now);
    let folder_set: HashSet<String> = match view {
        View::Folder(id) => lib.descendants(id).into_iter().collect(),
        _ => HashSet::new(),
    };
    let compiled_smart = match view {
        View::Smart(id) => lib.data.smart_folders.iter().find(|s| &s.id == id).map(CompiledSmart::compile),
        _ => None,
    };
    let folder_paths = compiled_smart.as_ref().filter(|s| s.needs_folder_paths).map(|_| build_folder_paths(lib));

    let items = &lib.data.items;
    let mut out: Vec<usize> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let in_v = match view {
            View::Trash => !it.is_live(),
            _ if !it.is_live() => false,
            View::All | View::AllTags | View::Duplicates | View::Similar(_) => true,
            View::Uncategorized => it.folders.is_empty(),
            View::Untagged => it.tags.is_empty(),
            View::Likes => it.liked,
            View::Recent => it.added > recent_cutoff,
            View::Folder(_) => it.folders.iter().any(|fid| folder_set.contains(fid)),
            View::Tag(t) => it.has_tag(t),
            View::Smart(_) => compiled_smart.as_ref().is_some_and(|s| s.matches(it, now, folder_paths.as_ref())),
        };
        if in_v && cf.matches(it) {
            out.push(i);
        }
    }
    match view {
        View::Duplicates => {
            let groups = duplicate_groups(items);
            out.retain(|&i| groups.get(items[i].hash.as_str()).is_some_and(|n| *n > 1));
            // Copies side by side, oldest first in each group.
            sort_indices(items, &mut out, sort);
            let first: HashMap<&str, usize> = out.iter().enumerate().rev().map(|(pos, &i)| (items[i].hash.as_str(), pos)).collect();
            out.sort_by_key(|&i| (first.get(items[i].hash.as_str()).copied().unwrap_or(0), items[i].added));
        }
        View::Similar(id) => {
            let Some(me) = lib.get(id) else { return Vec::new() };
            let Some(mine) = crate::media::parse_dhash(&me.dhash) else { return Vec::new() };
            let mut scored: Vec<(u32, usize)> = out
                .into_iter()
                .filter_map(|i| {
                    let h = crate::media::parse_dhash(&items[i].dhash)?;
                    let d = (mine ^ h).count_ones();
                    (d <= SIMILAR_BITS).then_some((d, i))
                })
                .collect();
            scored.sort_by_key(|&(d, i)| (d, std::cmp::Reverse(items[i].added)));
            out = scored.into_iter().map(|(_, i)| i).collect();
        }
        _ => sort_indices(items, &mut out, sort),
    }
    out
}

/// How many live items share each content hash.
pub fn duplicate_groups(items: &[Item]) -> HashMap<&str, usize> {
    let mut m: HashMap<&str, usize> = HashMap::new();
    for it in items.iter().filter(|i| i.is_live() && !i.hash.is_empty()) {
        *m.entry(it.hash.as_str()).or_default() += 1;
    }
    m
}

/// Zero-allocation ASCII case-insensitive ordering (falls back to `.to_lowercase()` only for
/// non-ASCII strings).
#[inline]
fn cmp_name_ci(a: &str, b: &str) -> std::cmp::Ordering {
    if a.is_ascii() && b.is_ascii() {
        for (x, y) in a.bytes().zip(b.bytes()) {
            let o = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
            if o != std::cmp::Ordering::Equal {
                return o;
            }
        }
        a.len().cmp(&b.len())
    } else {
        a.to_lowercase().cmp(&b.to_lowercase())
    }
}

/// First 16 bytes of `s` lowercased (ASCII) packed big-endian into a `u128` for 1-instruction
/// cache-resident comparison. Non-ASCII strings fall back to exact comparison on tie/prefix.
#[inline]
fn name_prefix(s: &str) -> u128 {
    let mut buf = [0u8; 16];
    let b = s.as_bytes();
    let n = b.len().min(16);
    for i in 0..n {
        buf[i] = b[i].to_ascii_lowercase();
    }
    u128::from_be_bytes(buf)
}

pub fn sort_indices(items: &[Item], v: &mut [usize], sort: Sort) {
    use std::cmp::Ordering;
    if v.len() <= 1 {
        return;
    }
    // For larger result sets, extract compact cache-resident keys so the O(N log N) sort
    // doesn't chase 400+ byte `Item` structs across RAM on every comparison.
    if v.len() > 256 {
        match sort.key {
            SortKey::Name => {
                let mut all_ascii = true;
                let mut keyed: Vec<(u128, usize)> = v
                    .iter()
                    .map(|&i| {
                        let name = &items[i].name;
                        all_ascii &= name.is_ascii();
                        (name_prefix(name), i)
                    })
                    .collect();
                let desc = sort.desc;
                keyed.sort_unstable_by(|&(pa, a), &(pb, b)| {
                    let o = if all_ascii && pa != pb {
                        pa.cmp(&pb)
                    } else {
                        cmp_name_ci(&items[a].name, &items[b].name)
                    };
                    let o = if desc { o.reverse() } else { o };
                    if o == Ordering::Equal { items[b].added.cmp(&items[a].added) } else { o }
                });
                for (dst, (_, i)) in v.iter_mut().zip(keyed) {
                    *dst = i;
                }
                return;
            }
            SortKey::Added | SortKey::Modified | SortKey::Rating | SortKey::Size | SortKey::Dimensions | SortKey::Random => {
                let mut keyed: Vec<(i64, i64, usize)> = v
                    .iter()
                    .map(|&i| {
                        let it = &items[i];
                        let k = match sort.key {
                            SortKey::Added => it.added,
                            SortKey::Modified => it.modified,
                            SortKey::Rating => it.rating as i64,
                            SortKey::Size => it.size as i64,
                            SortKey::Dimensions => (it.width as i64) * (it.height as i64),
                            SortKey::Random => hash(sort.seed, &it.id) as i64,
                            _ => 0,
                        };
                        let k = if sort.desc && sort.key != SortKey::Random { !k } else { k };
                        (k, !it.added, i)
                    })
                    .collect();
                keyed.sort_unstable();
                for (dst, (_, _, i)) in v.iter_mut().zip(keyed) {
                    *dst = i;
                }
                return;
            }
            SortKey::Kind => {}
        }
    }
    v.sort_unstable_by(|&a, &b| {
        let (x, y) = (&items[a], &items[b]);
        let o = match sort.key {
            SortKey::Added => x.added.cmp(&y.added),
            SortKey::Modified => x.modified.cmp(&y.modified),
            SortKey::Name => cmp_name_ci(&x.name, &y.name),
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
    pub kinds: [usize; 6],
    pub tags: usize,
    pub duplicates: usize,
    pub folders: HashMap<String, usize>,
    pub smart: HashMap<String, usize>,
}

pub fn counts(lib: &Library) -> Counts {
    let mut c = Counts::default();
    let now = now_ms();
    let recent_cutoff = now - 7 * 86_400_000;
    let compiled_smart: Vec<CompiledSmart> = lib.data.smart_folders.iter().map(CompiledSmart::compile).collect();
    let need_fp = compiled_smart.iter().any(|s| s.needs_folder_paths);
    let folder_paths = need_fp.then(|| build_folder_paths(lib));

    let mut tags: HashSet<&str> = HashSet::new();
    let mut folders: HashMap<&str, usize> = HashMap::with_capacity(lib.data.folders.len());
    let mut hashes: HashMap<&str, usize> = HashMap::with_capacity(lib.data.items.len());
    let mut smart = vec![0usize; compiled_smart.len()];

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
        let ki = match it.kind {
            Kind::Image => 0,
            Kind::Video => 1,
            Kind::Audio => 2,
            Kind::Link => 3,
            Kind::Note => 4,
            Kind::File => 5,
        };
        c.kinds[ki] += 1;
        if it.folders.is_empty() {
            c.uncategorized += 1;
        } else {
            for f in &it.folders {
                *folders.entry(f.as_str()).or_default() += 1;
            }
        }
        if it.tags.is_empty() {
            c.untagged += 1;
        } else {
            for t in &it.tags {
                tags.insert(t.as_str());
            }
        }
        if it.added > recent_cutoff {
            c.recent += 1;
        }
        if !it.hash.is_empty() {
            *hashes.entry(it.hash.as_str()).or_default() += 1;
        }
        for (n, sf) in smart.iter_mut().zip(&compiled_smart) {
            if sf.matches(it, now, folder_paths.as_ref()) {
                *n += 1;
            }
        }
    }
    c.folders = folders.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    c.tags = tags.len();
    c.duplicates = hashes.values().filter(|n| **n > 1).sum();
    for (sf, n) in lib.data.smart_folders.iter().zip(smart) {
        c.smart.insert(sf.id.clone(), n);
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_insensitive_contains() {
        assert!(ci_contains("Glass Hero Type", "hero"));
        assert!(ci_contains("CAFÉ menu", "café"));
        assert!(!ci_contains("Glass", "hero"));
        assert!(ci_contains("anything", ""));
        assert!(!ci_contains("ab", "abc"));
        assert!(ci_contains("abc", "c"));
        assert!(ci_contains("ABC", "abc"));
    }

    #[test]
    fn search_words() {
        let it = Item {
            kind: Kind::Image,
            name: "Landing Hero Section".into(),
            ext: "psd".into(),
            tags: vec!["dark".into(), "neon".into()],
            description: "Big type".into(),
            rating: 4,
            liked: true,
            ..Default::default()
        };
        assert!(text_match(&it, "hero type"));
        assert!(text_match(&it, "\"hero section\""));
        assert!(!text_match(&it, "\"section hero\""));
        assert!(text_match(&it, "#ne"));
        assert!(text_match(&it, "neon -#light"));
        assert!(!text_match(&it, "-#dark"));
        assert!(text_match(&it, "type:image ext:psd rating:4+ is:liked is:inbox"));
        assert!(!text_match(&it, "type:video"));
        assert!(!text_match(&it, "rating:5"));
        assert!(!text_match(&it, "-is:liked"));
        assert!(!text_match(&it, "hero -type"));
        assert!(!text_match(&it, "#light"));
        assert!(text_match(&it, "  "));
    }
}
