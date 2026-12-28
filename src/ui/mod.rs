//! The Kept window: sidebar, toolbar and filter bar, the justified grid, the inspector, Quick
//! Look and dialogs.

mod actions;
mod grid;
pub mod icons;
mod inspector;
mod overlay;
mod sidebar;
pub mod theme;
mod toolbar;
pub mod viewer3d;
mod widgets;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::{
    App, AppHandle, AppSpec, ClipboardContent, Cx, El, Image, ImageCache, KeyEvent, Player, TextEdit, Titlebar, Tx,
    Waker, col, row,
};

use crate::filter::{self, Counts, Filters, Sort, SortKey, View};
use crate::library::{AddOpts, Library, Store};
use crate::model::Kind;
use crate::settings::Settings;
use crate::{media, ops, server};

pub use grid::GridModel;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layout {
    Justified,
    Grid,
    Masonry,
    List,
}

impl Layout {
    pub fn id(self) -> &'static str {
        match self {
            Layout::Justified => "justified",
            Layout::Grid => "grid",
            Layout::Masonry => "masonry",
            Layout::List => "list",
        }
    }
    pub fn from_id(s: &str) -> Layout {
        match s {
            "grid" => Layout::Grid,
            "masonry" => Layout::Masonry,
            "list" => Layout::List,
            _ => Layout::Justified,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Note,
    Desc,
    Url,
    Content,
    Tag,
    Search,
}

/// The inspector's editable fields, loaded from the selected item.
#[derive(Default)]
pub struct InspectorFields {
    pub id: Option<String>,
    pub name: TextEdit,
    pub note: TextEdit,
    pub desc: TextEdit,
    pub url: TextEdit,
    pub content: TextEdit,
    pub tag: TextEdit,
}

pub enum Modal {
    AddLink { url: TextEdit, name: TextEdit, desc: TextEdit },
    NewNote { name: TextEdit, body: TextEdit },
    Folder { id: Option<String>, parent: Option<String>, name: TextEdit, tags: TextEdit, desc: TextEdit },
    Smart { id: Option<String>, name: TextEdit, match_all: bool, rules: Vec<RuleDraft> },
    RenameTag { from: String, to: TextEdit },
    BatchRename { pattern: TextEdit },
    /// A settings tab: one of the `tab` constants.
    Settings { tab: u8 },
    Confirm { title: String, body: String, action: ConfirmAction },
}

/// The settings tabs, in the order the dialog shows them.
pub mod tab {
    pub const GENERAL: u8 = 0;
    pub const CAPTURE: u8 = 1;
    pub const PLUGINS: u8 = 2;
    pub const EXTENSION: u8 = 3;
    pub const AGENTS: u8 = 4;
    pub const AI: u8 = 5;
    pub const ABOUT: u8 = 6;
    pub const NAMES: [&str; 7] = ["General", "Capture", "Plugins", "Extension", "Agents", "AI", "About"];
}

#[derive(Clone)]
pub enum ConfirmAction {
    EmptyTrash,
    DeleteForever(Vec<String>),
    DeleteFolder(String),
    DeleteSmart(String),
    DeleteTag(String),
}

pub struct RuleDraft {
    pub field: crate::model::RuleField,
    pub op: crate::model::RuleOp,
    pub value: TextEdit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Popover {
    Color,
    Zoom,
}

pub struct QuickLook {
    pub id: String,
    pub player: Option<Player>,
    /// The comments panel is open: drag on the picture to mark an area.
    pub comments: bool,
    /// The area being marked, in fractions of the picture: x, y, w, h.
    pub draft: Option<[f32; 4]>,
    pub note: TextEdit,
    /// Zoom over the fitted size: 1 shows the whole picture.
    pub zoom: f32,
    /// How far the picture's centre sits from the stage's centre, in points.
    pub pan: [f32; 2],
    /// `pan` when the current drag began.
    pub pan_from: [f32; 2],
    /// The stage and fitted picture from the last frame, for keyboard zoom: stage w, h, fitted
    /// w, h, and the fitted scale (fitted / actual pixels).
    pub geom: std::cell::Cell<[f32; 5]>,
    /// The original file has been asked for (zoomed past the preview once): keep it.
    pub sharp: std::cell::Cell<bool>,
    /// A 3D model's mesh and camera.
    pub model: RefCell<Model3d>,
    /// A video's or a sound's timeline.
    pub video: VideoUi,
}

/// Quick Look's timeline under a video or a sound. The playhead and the time follow playback
/// through live values, so a playing video moves them without building the view again.
pub struct VideoUi {
    /// Where a drag on the timeline has the playhead, in seconds.
    pub scrub: Option<f64>,
    /// It was playing when the drag began: it plays on when the drag ends.
    pub was_playing: bool,
    /// When the last fast seek went out during a drag.
    pub last_fast: Option<std::time::Instant>,
    /// Where the pointer is over the timeline, as a fraction of it.
    pub hover: Option<f32>,
    /// The timeline's width and the clip's length, from the last view.
    pub track_w: std::cell::Cell<f32>,
    pub duration: std::cell::Cell<f64>,
    pub fill: rune::Live<f32>,
    pub knob: rune::Live<[f32; 2]>,
    pub time: rune::LiveText,
    /// Playing at the last poll: the play button changes with it.
    pub last_playing: bool,
}

impl Default for VideoUi {
    fn default() -> VideoUi {
        VideoUi {
            scrub: None,
            was_playing: false,
            last_fast: None,
            hover: None,
            track_w: std::cell::Cell::new(0.0),
            duration: std::cell::Cell::new(0.0),
            fill: rune::Live::new(0.0),
            knob: rune::Live::new([0.0; 2]),
            time: rune::LiveText::new("0:00".to_string()),
            last_playing: false,
        }
    }
}

impl VideoUi {
    pub const KNOB: f32 = 12.0;

    /// The clip's length: the player's once it knows, else the library's.
    pub fn length(&self, p: &Player) -> f64 {
        p.duration().filter(|d| *d > 0.0).unwrap_or(self.duration.get())
    }

    /// Where the playhead is: the drag's, else the frame on screen.
    pub fn at(&self, p: &Player) -> f64 {
        self.scrub.unwrap_or_else(|| p.presented_time().unwrap_or_else(|| p.time()))
    }

    /// Moves the live playhead and time to where playback is.
    pub fn sync(&self, p: &Player) {
        let (d, t) = (self.length(p), self.at(p));
        let f = if d > 0.0 { (t / d).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let w = self.track_w.get();
        self.fill.set(f * w);
        self.knob.set([f * w - Self::KNOB / 2.0, 0.0]);
        self.time.set(clock(t.max(0.0)));
    }
}

/// `1:05`, `1:02:03`.
pub fn clock(d: f64) -> String {
    let t = d.floor() as u64;
    if t >= 3600 { format!("{}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) }
}

/// The playhead moves while a video plays or a seek lands: wake about 30 times a second then,
/// and not at all otherwise.
fn poll(s: &mut State, _: f64, tx: &mut Tx) -> bool {
    let Some(q) = s.quick.as_mut() else { return false };
    let Some(p) = q.player.clone() else { return false };
    let playing = p.is_playing();
    if playing || p.is_seeking() {
        tx.wake_after(std::time::Duration::from_millis(33));
    }
    q.video.sync(&p);
    let changed = playing != q.video.last_playing;
    q.video.last_playing = playing;
    changed
}

/// A 3D model open in Quick Look.
#[derive(Default)]
pub struct Model3d {
    /// Read on a worker; `None` until it lands.
    pub mesh: Option<Arc<crate::model3d::Mesh>>,
    pub error: Option<String>,
    pub loading: bool,
    pub cam: crate::model3d::Camera,
    /// Where the camera starts, and returns to with R or a double-click.
    pub home: crate::model3d::Camera,
    /// `cam` when the current drag began.
    pub from: crate::model3d::Camera,
    pub wire: bool,
}

impl QuickLook {
    pub fn new(id: String, player: Option<Player>) -> QuickLook {
        QuickLook { id, player, comments: false, draft: None, note: TextEdit::default(), zoom: 1.0, pan: [0.0; 2], pan_from: [0.0; 2], geom: std::cell::Cell::new([0.0; 5]), sharp: std::cell::Cell::new(false), model: RefCell::default(), video: VideoUi::default() }
    }

    /// The most a picture zooms: 8× its actual pixels, and never less than 4× the fitted size.
    pub fn max_zoom(&self) -> f32 {
        let k = self.geom.get()[4];
        if k > 0.0 { (8.0 / k).max(4.0) } else { 4.0 }
    }

    /// Zoom to `z`, keeping the point (`cx`, `cy`) on the stage still under the pointer.
    pub fn zoom_at(&mut self, z: f32, cx: f32, cy: f32) {
        let [sw, sh, ..] = self.geom.get();
        let z = z.clamp(1.0, self.max_zoom());
        let (rx, ry) = (cx - sw / 2.0, cy - sh / 2.0);
        let f = z / self.zoom;
        self.pan = [rx - (rx - self.pan[0]) * f, ry - (ry - self.pan[1]) * f];
        self.zoom = z;
        self.clamp_pan();
    }

    /// Zoom by `factor` around the stage's centre (keys and the zoom bar).
    pub fn zoom_by(&mut self, factor: f32) {
        let [sw, sh, ..] = self.geom.get();
        self.zoom_at(self.zoom * factor, sw / 2.0, sh / 2.0);
    }

    /// Back to the whole picture.
    pub fn fit(&mut self) {
        self.zoom = 1.0;
        self.pan = [0.0; 2];
    }

    /// Actual pixels at a point; 200% for a picture that's already shown at about its own size,
    /// where 100% would hardly change anything.
    pub fn actual_at(&mut self, cx: f32, cy: f32) {
        let k = self.geom.get()[4];
        let z = if k > 0.0 && k < 0.66 { 1.0 / k } else if k > 0.0 { 2.0 / k } else { 2.0 };
        self.zoom_at(z, cx, cy);
    }

    /// Keep the picture covering the stage: no panning past its edges, and centred on an axis
    /// where it's smaller than the stage.
    pub fn clamp_pan(&mut self) {
        let [sw, sh, dw, dh, _] = self.geom.get();
        let lim = |shown: f32, stage: f32| ((shown - stage) / 2.0).max(0.0);
        let (lx, ly) = (lim(dw * self.zoom, sw), lim(dh * self.zoom, sh));
        self.pan = [self.pan[0].clamp(-lx, lx), self.pan[1].clamp(-ly, ly)];
    }
}

/// Where looking for a new version of Kept stands.
#[derive(Clone, Debug, Default)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(crate::install::Release),
    Installing,
    /// Installed; restart to use this version.
    Ready(String),
    Failed(String),
}

pub struct Toast {
    pub seq: u64,
    pub text: String,
}

/// Lightweight summary of a multi-item selection for the inspector, avoiding cloning every
/// selected `Item` on each frame (critical after Ctrl+A on a large library).
#[derive(Clone, Debug, Default)]
pub struct MultiSummary {
    pub count: usize,
    pub total_size: u64,
    pub all_trashed: bool,
    pub common_tags: Vec<String>,
    pub previews: Vec<(Kind, Option<PathBuf>)>,
}

/// Derived data the view rebuilds when the library or the view settings change.
#[derive(Default)]
pub struct Cache {
    pub key: Option<(u64, View, Filters, Sort)>,
    pub list: Rc<Vec<String>>,
    pub indices: Rc<Vec<usize>>,
    pub counts_rev: Option<u64>,
    pub counts: Rc<Counts>,
    pub tags_rev: Option<u64>,
    pub tag_counts: Rc<Vec<(String, usize)>>,
    pub grid_key: Option<(u64, u32, u32, Layout, usize)>,
    pub grid: Option<Rc<GridModel>>,
    pub multi_key: Option<(u64, u64, usize)>,
    pub multi: Option<Rc<MultiSummary>>,
    pub sel_set_key: Option<(u64, usize)>,
    pub sel_set: HashSet<String>,
    pub ctx_key: Option<(u64, usize, View, String)>,
}

pub struct State {
    pub store: Store,
    pub rev: u64,
    pub settings: Settings,
    pub view: View,
    pub filters: Filters,
    pub sort: Sort,
    pub layout: Layout,
    pub thumb: f32,
    pub show_filter_bar: bool,
    pub show_inspector: bool,
    pub show_sidebar: bool,
    pub selection: Vec<String>,
    pub selection_rev: u64,
    /// Most recently trashed item ids, for Ctrl+Z undo.
    pub last_trashed: Vec<String>,
    pub anchor: Option<String>,
    pub search: TextEdit,
    pub search_open: bool,
    pub ins: InspectorFields,
    pub focused: Option<Field>,
    pub modal: Option<Modal>,
    pub popover: Option<Popover>,
    /// The open pop-up or context menu, drawn by [`overlay::menu`].
    pub menu: Option<rune::PopupMenuRequest>,
    pub hex: TextEdit,
    pub quick: Option<QuickLook>,
    /// The video tile being scrubbed by hovering: its id, the filmstrip frame and the position
    /// across it (0 to 1).
    pub scrub: Option<(String, u32, f32)>,
    /// Bumped to draw the whole window again once it has settled after opening (see `settle`).
    pub settle: u8,
    pub toasts: Vec<Toast>,
    pub toast_seq: u64,
    pub drop_hover: bool,
    pub drop_folder: Option<String>,
    pub images: Option<ImageCache>,
    pub waker: Option<Waker>,
    pub handle: Option<AppHandle<State>>,
    pub cache: RefCell<Cache>,
    /// Image handles the view asked for, with `(image, last_used_frame, est_bytes)`.
    /// Large Quick Look handles are dropped promptly; grid thumbnails are evicted by memory
    /// budget so RAM/VRAM stays bounded.
    pub handles: RefCell<HashMap<(PathBuf, u32), (Image, u64, usize)>>,
    pub frame: std::cell::Cell<u64>,
    /// Device pixels per point, for sizing decodes.
    pub scale: std::cell::Cell<f32>,
    /// Whether Kept starts with Windows; `None` until the registry has been read.
    pub login: Option<bool>,
    pub plugins: Vec<crate::plugins::Plugin>,
    pub update: UpdateState,
    /// The update card in the corner: open when a new release turns up, until Later or ×.
    pub update_card: bool,
    /// How much of an update's download has arrived, 0 to 1.
    pub update_progress: f32,
    /// Global shortcuts registered with Windows, to take back when they're turned off.
    pub shortcut_ids: Vec<rune::ShortcutId>,
    /// Settings › AI.
    pub ai: AiUi,
}

/// Settings › AI: its fields, what each provider says about itself, and a trial run.
#[derive(Default)]
pub struct AiUi {
    pub url: TextEdit,
    /// A key being typed, before it goes to Credential Manager.
    pub key: TextEdit,
    /// Each provider's id with whether it's ready and a few words on it.
    pub status: HashMap<String, (bool, String)>,
    pub checking: bool,
    /// Each provider's models, as it last listed them, or why it couldn't.
    pub models: HashMap<String, Result<Vec<crate::ai::ModelInfo>, String>>,
    /// Providers whose list is being fetched.
    pub loading: std::collections::HashSet<String>,
    /// A long model list shown in full rather than its first few.
    pub all_models: bool,
    pub trial: Trial,
    /// Signing in to Codex from Settings.
    pub login: Login,
}

#[derive(Default)]
pub enum Login {
    #[default]
    None,
    /// Started; the number is the sign-in's, so a cancelled one's last word is ignored.
    Starting(u64),
    /// Waiting for the browser.
    Browser(u64, String),
    /// Waiting for the code to be typed on OpenAI's page.
    Code { id: u64, url: String, code: String },
    Failed(String),
}

impl Login {
    pub fn id(&self) -> Option<u64> {
        match self {
            Login::Starting(id) | Login::Browser(id, _) | Login::Code { id, .. } => Some(*id),
            _ => None,
        }
    }
}

#[derive(Default)]
pub enum Trial {
    #[default]
    None,
    Running(String),
    Done { name: String, s: crate::ai::Suggestion, secs: f32 },
    Failed(String),
}

impl State {
    /// A new release is waiting to be installed or restarted into.
    pub fn update_pending(&self) -> bool {
        matches!(self.update, UpdateState::Available(_) | UpdateState::Ready(_))
    }

    fn new(store: Store) -> State {
        let settings = Settings::load();
        let layout = Layout::from_id(&settings.layout);
        let sort = Sort {
            key: SortKey::from_id(&settings.sort).unwrap_or(SortKey::Added),
            desc: settings.sort_desc,
            seed: 7,
        };
        let mut s = State {
            store,
            rev: 0,
            // 120 was the old default (small); settings that never moved off it start at large.
            thumb: if settings.thumb_size == 120.0 { 240.0 } else { settings.thumb_size.clamp(70.0, 520.0) },
            show_inspector: settings.show_inspector,
            settings,
            view: View::All,
            filters: Filters::default(),
            sort,
            layout,
            show_filter_bar: false,
            show_sidebar: true,
            selection: Vec::new(),
            selection_rev: 0,
            last_trashed: Vec::new(),
            anchor: None,
            search: TextEdit::default(),
            search_open: false,
            ins: InspectorFields::default(),
            focused: None,
            modal: None,
            popover: None,
            menu: None,
            hex: TextEdit::default(),
            scrub: None,
            settle: 0,
            quick: None,
            toasts: Vec::new(),
            toast_seq: 0,
            drop_hover: false,
            drop_folder: None,
            images: None,
            waker: None,
            handle: None,
            cache: RefCell::new(Cache::default()),
            handles: RefCell::new(HashMap::new()),
            frame: std::cell::Cell::new(0),
            scale: std::cell::Cell::new(1.0),
            login: None,
            plugins: crate::plugins::list(),
            update: UpdateState::Idle,
            update_card: false,
            update_progress: 0.0,
            shortcut_ids: Vec::new(),
            ai: AiUi::default(),
        };
        crate::ai::configure(&s.settings.ai);
        actions::ai_load_fields(&mut s);
        if !rune::is_headless() {
            // The Firefox copy of the extension, kept in step with this Kept.
            std::thread::spawn(|| {
                let _ = crate::install::firefox_extension_dir();
            });
        }
        s.rev = s.store.lock().rev;
        s
    }

    /// The visible item ids, their library indices, and the sidebar counts.
    pub fn list_with_indices(&self) -> (Rc<Vec<String>>, Rc<Vec<usize>>, Rc<Counts>) {
        let lib = self.store.lock();
        let key = (lib.rev, self.view.clone(), self.filters.clone(), self.sort);
        let mut c = self.cache.borrow_mut();
        let timing = crate::media::timing();
        if c.key.as_ref() != Some(&key) {
            let t = std::time::Instant::now();
            let idx = filter::query(&lib, &self.view, &self.filters, self.sort);
            c.list = Rc::new(idx.iter().map(|&i| lib.data.items[i].id.clone()).collect());
            c.indices = Rc::new(idx);
            c.key = Some(key);
            if timing {
                eprintln!("kept: query {} items in {:?}", c.list.len(), t.elapsed());
            }
        }
        if c.counts_rev != Some(lib.rev) {
            let t = std::time::Instant::now();
            c.counts = Rc::new(filter::counts(&lib));
            c.counts_rev = Some(lib.rev);
            if timing {
                eprintln!("kept: counts in {:?}", t.elapsed());
            }
        }
        (c.list.clone(), c.indices.clone(), c.counts.clone())
    }

    /// The visible item ids, in order, and the sidebar counts.
    pub fn list(&self) -> (Rc<Vec<String>>, Rc<Counts>) {
        let (list, _, counts) = self.list_with_indices();
        (list, counts)
    }

    /// Cached sorted `(tag, count)` list, rebuilt only when the library changes.
    pub fn tag_counts(&self) -> Rc<Vec<(String, usize)>> {
        let lib = self.store.lock();
        let mut c = self.cache.borrow_mut();
        if c.tags_rev != Some(lib.rev) {
            c.tag_counts = Rc::new(lib.tag_counts());
            c.tags_rev = Some(lib.rev);
        }
        c.tag_counts.clone()
    }

    /// O(1) membership check for large selections (linear scan for <= 8 items).
    pub fn is_selected(&self, id: &str) -> bool {
        let n = self.selection.len();
        if n == 0 {
            return false;
        }
        if n <= 8 {
            return self.selection.iter().any(|x| x == id);
        }
        let mut c = self.cache.borrow_mut();
        let key = (self.selection_rev, n);
        if c.sel_set_key != Some(key) {
            c.sel_set = self.selection.iter().cloned().collect();
            c.sel_set_key = Some(key);
        }
        c.sel_set.contains(id)
    }

    pub fn selection_changed(&mut self) {
        self.selection_rev = self.selection_rev.wrapping_add(1);
    }

    pub fn clear_caches(&mut self) {
        *self.cache.borrow_mut() = Cache::default();
        self.handles.borrow_mut().clear();
    }

    /// Mirror the active view, search and selection into `Store` so agents calling
    /// `get_current_context` / `GET /api/context` see what the user has open.
    fn sync_ui_context(&self) {
        let key = (self.selection_rev, self.selection.len(), self.view.clone(), self.filters.query.clone());
        let mut c = self.cache.borrow_mut();
        if c.ctx_key.as_ref() == Some(&key) {
            return;
        }
        c.ctx_key = Some(key);
        drop(c);
        let view_kind = match &self.view {
            View::All => "all".into(),
            View::Uncategorized => "inbox".into(),
            View::Untagged => "untagged".into(),
            View::Recent => "recent".into(),
            View::Likes => "likes".into(),
            View::Trash => "trash".into(),
            View::AllTags => "tags".into(),
            View::Folder(id) => format!("folder:{id}"),
            View::Smart(id) => format!("smart:{id}"),
            View::Tag(t) => format!("tag:{t}"),
            View::Duplicates => "duplicates".into(),
            View::Similar(id) => format!("similar:{id}"),
        };
        let view_label = toolbar::view_title(self);
        self.store.set_ui_context(crate::library::UiContext {
            view: view_kind,
            view_label,
            search: self.filters.query.clone(),
            selection: self.selection.iter().take(50).cloned().collect(),
            window_open: true,
        });
    }

    /// An image handle for a file, decoded off the UI thread at `max_pt` points (times the
    /// display scale) on its longest side, or at full size for 0.
    pub fn image(&self, path: &std::path::Path, max_pt: u32) -> Option<Image> {
        let cache = self.images.as_ref()?;
        let frame = self.frame.get();
        let scale = self.scale.get();
        let est_bytes = if max_pt == 0 {
            16 * 1024 * 1024
        } else {
            let px = ((max_pt as f32 * scale).round() as usize).clamp(32, 4096);
            px * px * 4
        };
        let mut h = self.handles.borrow_mut();
        let key = (path.to_path_buf(), max_pt);
        let e = h.entry(key).or_insert_with(|| {
            let img = if max_pt == 0 { cache.file(path, 512.0, 2.0) } else { cache.file_scaled(path, max_pt as f32, scale) };
            (img, frame, est_bytes)
        });
        e.1 = frame;
        Some(e.0.clone())
    }

    /// A video's filmstrip sheet at its own size (they're at most 2560 px wide). Sheets stay
    /// decoded after the pointer leaves the tile, like thumbnails, so coming back scrubs at once.
    pub fn sheet_image(&self, path: &std::path::Path) -> Option<Image> {
        let scale = self.scale.get().max(1.0);
        self.image(path, (2600.0 / scale).ceil() as u32)
    }

    /// Drop full-size Quick Look handles immediately (called when Quick Look closes).
    pub fn evict_large_images(&self) {
        self.handles.borrow_mut().retain(|(p, max_pt), _| (*max_pt > 0 && *max_pt <= 800) || is_sheet(p));
    }

    /// Called once per view build: drop large handles promptly and keep grid thumbnails inside
    /// a memory budget so scrolling a huge library never bloats RAM/VRAM.
    fn sweep_images(&self) {
        const BUDGET_BYTES: usize = 140 * 1024 * 1024;
        const MAX_HANDLES: usize = 320;
        let frame = self.frame.get() + 1;
        self.frame.set(frame);
        let mut h = self.handles.borrow_mut();
        // Large Quick Look / full-size decodes free as soon as they're off-screen.
        h.retain(|(p, max_pt), (_, used, _)| {
            if (*max_pt == 0 || *max_pt > 800) && !is_sheet(p) {
                frame.saturating_sub(*used) < 2
            } else {
                true
            }
        });
        let total_bytes: usize = h.values().map(|(_, _, b)| *b).sum();
        if total_bytes > BUDGET_BYTES || h.len() > MAX_HANDLES {
            // Evict least-recently-used off-screen thumbnails until back under budget.
            let mut candidates: Vec<((PathBuf, u32), u64, usize)> = h
                .iter()
                .filter(|(_, (_, used, _))| frame.saturating_sub(*used) >= 2)
                .map(|(k, (_, used, b))| (k.clone(), *used, *b))
                .collect();
            candidates.sort_by_key(|(_, used, _)| *used);
            let mut cur_bytes = total_bytes;
            let mut cur_len = h.len();
            for (k, _, b) in candidates {
                if cur_bytes <= BUDGET_BYTES * 3 / 4 && cur_len <= MAX_HANDLES * 3 / 4 {
                    break;
                }
                if h.remove(&k).is_some() {
                    cur_bytes = cur_bytes.saturating_sub(b);
                    cur_len = cur_len.saturating_sub(1);
                }
            }
        }
    }

    pub fn toast(&mut self, text: impl Into<String>, tx: &mut Tx) {
        self.toast_seq += 1;
        let seq = self.toast_seq;
        self.toasts.push(Toast { seq, text: text.into() });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
        if let Some(h) = self.handle.clone() {
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(2600));
                h.update(move |s: &mut State, _| s.toasts.retain(|t| t.seq != seq));
            });
        }
        let _ = tx;
    }

    pub fn set_view(&mut self, v: View) {
        self.view = v;
        self.selection.clear();
        self.selection_changed();
        self.anchor = None;
        self.load_inspector();
    }

    pub fn select_only(&mut self, id: &str) {
        self.selection = vec![id.to_string()];
        self.selection_changed();
        self.anchor = Some(id.to_string());
        self.load_inspector();
    }

    /// Fill the inspector's fields from the (single) selected item.
    pub fn load_inspector(&mut self) {
        let id = if self.selection.len() == 1 { self.selection.first().cloned() } else { None };
        if id == self.ins.id {
            return;
        }
        self.ins.id = id.clone();
        let lib = self.store.lock();
        let it = id.as_deref().and_then(|i| lib.get(i));
        let get = |f: fn(&crate::model::Item) -> &String| it.map(|it| f(it).clone()).unwrap_or_default();
        self.ins.name.replace_text(get(|i| &i.name));
        self.ins.note.replace_text(get(|i| &i.note));
        self.ins.desc.replace_text(get(|i| &i.description));
        self.ins.url.replace_text(get(|i| &i.url));
        self.ins.content.replace_text(get(|i| &i.content));
        self.ins.tag.clear();
    }

    /// The library changed elsewhere (API, media worker): refresh fields not being edited.
    fn refresh_inspector(&mut self) {
        let Some(id) = self.ins.id.clone() else { return };
        let lib = self.store.lock();
        let Some(it) = lib.get(&id) else {
            drop(lib);
            self.selection.retain(|s| s != &id);
            self.selection_changed();
            self.ins.id = None;
            return;
        };
        let focused = self.focused;
        let sync = |edit: &mut TextEdit, value: &str, field: Field| {
            if focused != Some(field) && edit.text != value {
                edit.replace_text(value.to_string());
            }
        };
        sync(&mut self.ins.name, &it.name, Field::Name);
        sync(&mut self.ins.note, &it.note, Field::Note);
        sync(&mut self.ins.desc, &it.description, Field::Desc);
        sync(&mut self.ins.url, &it.url, Field::Url);
        sync(&mut self.ins.content, &it.content, Field::Content);
    }

    fn on_store_changed(&mut self) {
        self.rev = self.store.lock().rev;
        self.refresh_inspector();
    }

    pub fn current_folder(&self) -> Option<String> {
        match &self.view {
            View::Folder(id) => Some(id.clone()),
            _ => None,
        }
    }

    /// Options for things added from the window: into the open folder, tagged with the open tag.
    pub fn add_opts(&self, origin: &str) -> AddOpts {
        let mut o = AddOpts { origin: origin.into(), allow_duplicate: !self.settings.skip_duplicates, ..Default::default() };
        if let Some(f) = self.current_folder() {
            o.folders.push(f);
        }
        if let View::Tag(t) = &self.view {
            o.tags.push(t.clone());
        }
        o
    }

    pub fn save_settings(&mut self) {
        crate::ai::configure(&self.settings.ai);
        if rune::is_headless() {
            return; // snapshots and scenes never touch the user's settings
        }
        self.settings.thumb_size = self.thumb;
        self.settings.layout = self.layout.id().into();
        self.settings.show_inspector = self.show_inspector;
        self.settings.sort = self.sort.key.id().into();
        self.settings.sort_desc = self.sort.desc;
        self.settings.save();
    }

    /// Import files or folders dropped on the window or picked in a dialog, off the UI thread.
    pub fn import(&mut self, paths: Vec<PathBuf>, opts: AddOpts, tx: &mut Tx) {
        if paths.is_empty() {
            return;
        }
        let store = self.store.clone();
        let handle = self.handle.clone();
        self.toast(format!("Importing {}…", if paths.len() == 1 { "1 item".into() } else { format!("{} items", paths.len()) }), tx);
        std::thread::spawn(move || {
            let before = store.lock().dup_hits;
            let ids = ops::import_paths(&store, &paths, &opts);
            let reused = (store.lock().dup_hits - before) as usize;
            if let Some(h) = handle {
                h.update(move |s: &mut State, tx| {
                    let n = ids.len();
                    if n > 0 {
                        s.selection = ids.clone();
                        s.selection_changed();
                        s.anchor = ids.last().cloned();
                        s.load_inspector();
                    }
                    let added = n.saturating_sub(reused);
                    let mut msg = if added == 1 { "Added 1 item".to_string() } else { format!("Added {added} items") };
                    if reused > 0 {
                        msg = if added == 0 {
                            if reused == 1 { "Already in your library".to_string() } else { format!("All {reused} are already in your library") }
                        } else {
                            format!("{msg} · {reused} already here")
                        };
                    }
                    s.toast(msg, tx);
                });
            }
        });
    }

    /// Ctrl+V: images, files, links or text from the clipboard.
    pub fn paste(&mut self, c: &ClipboardContent, tx: &mut Tx) {
        let opts = self.add_opts("paste");
        if !c.files().is_empty() {
            let files = c.files().to_vec();
            self.import(files, opts, tx);
            return;
        }
        if let Some(img) = c.image() {
            let png = img.png().to_vec();
            let r = self.store.add_bytes(&png, Some("Pasted image.png"), Some("image/png"), &opts);
            if let Ok(id) = r {
                self.store.process(&id);
                self.select_only(&id);
                self.toast("Pasted image", tx);
            }
            return;
        }
        let text = c.url().map(str::to_string).unwrap_or_else(|| c.text().trim().to_string());
        if text.is_empty() {
            return;
        }
        if (text.starts_with("http://") || text.starts_with("https://")) && !text.contains(char::is_whitespace) {
            let id = self.store.edit(|lib| lib.add_link(&text, &opts));
            ops::enrich_link(&self.store, &id, None);
            self.select_only(&id);
            self.toast("Saved link", tx);
        } else {
            let id = self.store.edit(|lib| lib.add_note(&text, &opts));
            self.select_only(&id);
            self.toast("Saved note", tx);
        }
    }

    pub fn first_selected_item(&self) -> Option<crate::model::Item> {
        let id = self.selection.first()?;
        self.store.lock().get(id).cloned()
    }

    /// Cached summary for multi-selection in the inspector (zero full-item cloning).
    pub fn multi_summary(&self) -> Rc<MultiSummary> {
        let lib = self.store.lock();
        let key = (lib.rev, self.selection_rev, self.selection.len());
        let mut c = self.cache.borrow_mut();
        if c.multi_key == Some(key)
            && let Some(m) = &c.multi
        {
            return m.clone();
        }
        let mut count = 0usize;
        let mut total_size = 0u64;
        let mut all_trashed = true;
        let mut common_tags: Option<Vec<String>> = None;
        let mut previews = Vec::with_capacity(4);
        for id in &self.selection {
            let Some(it) = lib.get(id) else { continue };
            count += 1;
            total_size += it.size;
            if it.deleted.is_none() {
                all_trashed = false;
            }
            match &mut common_tags {
                None => common_tags = Some(it.tags.clone()),
                Some(tags) if !tags.is_empty() => tags.retain(|t| it.has_tag(t)),
                _ => {}
            }
            if previews.len() < 4 {
                let thumb = lib.thumb_path(it).filter(|p| !p.to_string_lossy().contains(".src."));
                previews.push((it.kind, thumb));
            }
        }
        let summary = Rc::new(MultiSummary {
            count,
            total_size,
            all_trashed: count > 0 && all_trashed,
            common_tags: common_tags.unwrap_or_default(),
            previews,
        });
        c.multi = Some(summary.clone());
        c.multi_key = Some(key);
        summary
    }
}

pub fn open_store() -> Store {
    let settings = Settings::load();
    let path = settings.library_path();
    let lib = Library::open(&path).unwrap_or_else(|e| {
        eprintln!("kept: cannot open {}: {e}; using a temporary library", path.display());
        let tmp = std::env::temp_dir().join("Kept Library");
        Library::open(&tmp).expect("temporary library")
    });
    Store::new(lib)
}

fn init_state() -> State {
    State::new(open_store())
}

fn setup(s: &mut State, waker: Waker) {
    s.images = Some(ImageCache::new(waker.clone()));
    s.waker = Some(waker);
    // No DWM transitions on Kept's window: their crossfade can leave the old frame on screen.
    #[cfg(windows)]
    if !rune::is_headless() {
        crate::winwindow::install();
    }
}

/// A video's filmstrip sheet (`<id>.sheet8x5.jpg`).
fn is_sheet(p: &std::path::Path) -> bool {
    p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains(".sheet"))
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let scale = cx.env().scale.max(1.0);
    if (s.scale.get() - scale).abs() > 0.01 {
        s.scale.set(scale);
        s.handles.borrow_mut().clear();
    }
    s.sweep_images();
    s.sync_ui_context();
    #[cfg(windows)]
    if !rune::is_headless() {
        crate::winwindow::ensure();
    }
    let (list, indices, counts) = s.list_with_indices();
    let main = col()
        .key("main")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .fill(theme::bg())
        .child(toolbar::toolbar(s, cx, &list, &counts))
        .children(s.show_filter_bar.then(|| toolbar::filter_bar(s)))
        .child(grid::grid(s, cx, &list, &indices));
    let mut body = row().key("body").w_full().grow(1.0).min_h(0.0);
    if s.show_sidebar {
        body = body.child(sidebar::sidebar(s, cx, &counts));
    }
    body = body.child(main);
    if s.show_inspector {
        body = body.child(inspector::inspector(s, cx));
    }
    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(theme::bg())
        .child(body)
        .on_drop_files(|s: &mut State, files, tx| {
            s.drop_hover = false;
            let opts = s.add_opts("drop");
            s.import(files.to_vec(), opts, tx);
        })
        .on_drop_hover(|s: &mut State, over, _| s.drop_hover = over)
        .on_paste_content(|s: &mut State, c, tx| s.paste(c, tx));
    // A speck nobody can see, changed by `settle` so that frame has something to draw.
    root = root.child(rune::el().key("settle").absolute(0.0, 0.0).size(1.0, 1.0).fill(rune::Color::srgba(0x00000001 + u32::from(s.settle & 1))).inert());
    for layer in overlay::layers(s, cx) {
        root = root.child(layer);
    }
    root
}

fn on_key(s: &mut State, k: &KeyEvent, tx: &mut Tx) -> bool {
    actions::on_key(s, k, tx)
}

/// A filled-in library and selection for headless snapshots (`--scene`).
fn scene_ai_status(s: &mut State) {
    for (id, ok, what) in [
        ("claude-code", true, "Signed in"),
        ("codex", false, "Not signed in"),
        ("anthropic", false, "Needs a key"),
        ("openai", false, "Needs a key"),
        ("gemini", false, "Needs a key"),
        ("local", false, "Not running"),
    ] {
        s.ai.status.insert(id.into(), (ok, what.into()));
    }
}

fn scene_selected(s: &mut State) {
    let (list, _) = s.list();
    if let Some(id) = list.iter().find(|id| s.store.lock().get(id).is_some_and(|it| it.kind == Kind::Image)).cloned() {
        s.select_only(&id);
    }
}

fn scene_kind(s: &mut State, kind: Kind) {
    let (list, _) = s.list();
    if let Some(id) = list.iter().find(|id| s.store.lock().get(id).is_some_and(|it| it.kind == kind)).cloned() {
        s.select_only(&id);
    }
}

fn scene_quick(s: &mut State, pick: fn(&crate::model::Item) -> bool) {
    let id = s.store.lock().data.items.iter().find(|it| pick(it)).map(|it| it.id.clone());
    if let Some(id) = id {
        s.select_only(&id);
        actions::open_quick(s, &id);
    }
}

pub fn run() {
    let headless = rune::is_headless();
    // A separate profile (`KEPT_CONFIG_DIR`, for trying things out) runs beside the everyday
    // Kept instead of handing over to it.
    let instance = match std::env::var("KEPT_CONFIG_DIR") {
        Ok(d) if !d.is_empty() => {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            d.to_lowercase().hash(&mut h);
            format!("cool.kept.app.{:016x}", h.finish())
        }
        _ => "cool.kept.app".to_string(),
    };
    if !headless && !rune::single_instance(&instance) {
        return;
    }
    // Started by Windows at sign-in: stay in the tray until the icon is clicked.
    let hidden = std::env::args().any(|a| a == crate::tray::HIDDEN_FLAG);
    #[cfg(windows)]
    if !headless {
        rune::set_app_icon_resource(1); // assets/kept.ico, embedded by build.rs
    }
    let spec = AppSpec::<State> {
        setup: Some(setup),
        on_key: Some(on_key),
        poll: Some(poll),
        min_size: Some((900.0, 560.0)),
        scenes: &[
            ("default", |_| {}),
            ("selected", scene_selected),
            ("filters", |s| {
                s.show_filter_bar = true;
                s.filters.min_rating = 0;
                scene_selected(s);
            }),
            ("grid", |s| {
                s.layout = Layout::Grid;
                scene_selected(s);
            }),
            ("quicklook", |s| {
                scene_selected(s);
                if let Some(id) = s.selection.first().cloned() {
                    s.quick = Some(QuickLook::new(id, None));
                }
            }),
            ("quicklook-zoomed", |s| {
                scene_selected(s);
                if let Some(id) = s.selection.first().cloned() {
                    let mut q = QuickLook::new(id, None);
                    q.zoom = 4.0;
                    s.quick = Some(q);
                }
            }),
            ("comments", |s| {
                // An item that already has comments, or else the first picture with two made up.
                let commented = s.store.lock().data.items.iter().find(|it| !it.annotations.is_empty()).map(|it| it.id.clone());
                if let Some(id) = commented {
                    s.select_only(&id);
                    let mut q = QuickLook::new(id, None);
                    q.comments = true;
                    s.quick = Some(q);
                    return;
                }
                scene_selected(s);
                if let Some(id) = s.selection.first().cloned() {
                    s.store.edit(|lib| {
                        if let Some(it) = lib.get_mut(&id) {
                            it.annotations = vec![
                                crate::model::Annotation { id: "a1".into(), x: 0.08, y: 0.1, w: 0.3, h: 0.25, text: "Love this type pairing".into(), added: 0, time: None },
                                crate::model::Annotation { id: "a2".into(), x: 0.6, y: 0.55, w: 0.0, h: 0.0, text: "Button colour for the launch page".into(), added: 0, time: None },
                            ];
                        }
                    });
                    let mut q = QuickLook::new(id, None);
                    q.comments = true;
                    s.quick = Some(q);
                }
            }),
            ("tags", |s| s.set_view(View::AllTags)),
            ("masonry", |s| {
                s.layout = Layout::Masonry;
                scene_selected(s);
            }),
            ("list", |s| {
                s.layout = Layout::List;
                scene_selected(s);
            }),
            ("settings-capture", |s| s.modal = Some(Modal::Settings { tab: tab::CAPTURE })),
            ("settings-plugins", |s| s.modal = Some(Modal::Settings { tab: tab::PLUGINS })),
            ("settings-about", |s| s.modal = Some(Modal::Settings { tab: tab::ABOUT })),
            ("rename", |s| {
                let (list, _) = s.list();
                s.selection = list.iter().take(3).cloned().collect();
                s.modal = Some(Modal::BatchRename { pattern: TextEdit::new("Moodboard {n}") });
            }),
            ("settings", |s| {
                s.login = Some(true);
                s.modal = Some(Modal::Settings { tab: tab::GENERAL });
            }),
            ("settings-extension", |s| s.modal = Some(Modal::Settings { tab: tab::EXTENSION })),
            ("settings-agents", |s| s.modal = Some(Modal::Settings { tab: tab::AGENTS })),
            ("settings-ai", |s| {
                scene_ai_status(s);
                s.modal = Some(Modal::Settings { tab: tab::AI });
            }),
            ("settings-ai-chosen", |s| {
                scene_ai_status(s);
                s.settings.ai.provider = "claude-code".into();
                s.settings.ai.models.insert("claude-code".into(), "haiku".into());
                actions::ai_load_fields(s);
                s.ai.trial = Trial::Done {
                    name: "3D CD Case Layout Modes".into(),
                    s: crate::ai::Suggestion {
                        title: "CD case layout switcher".into(),
                        description: "A dark interface with a soft blue glow and a pill toolbar that switches a 3D CD case between four layouts: skewed, wave, shelf and arc.".into(),
                        tags: vec!["ui".into(), "3d".into(), "dark mode".into(), "segmented control".into(), "motion".into()],
                    },
                    secs: 2.7,
                };
                s.modal = Some(Modal::Settings { tab: tab::AI });
            }),
            ("settings-ai-key", |s| {
                scene_ai_status(s);
                s.settings.ai.provider = "anthropic".into();
                actions::ai_load_fields(s);
                s.modal = Some(Modal::Settings { tab: tab::AI });
            }),
            ("settings-ai-local", |s| {
                scene_ai_status(s);
                s.settings.ai.provider = "local".into();
                actions::ai_load_fields(s);
                s.ai.trial = Trial::Failed("Nothing answered at http://localhost:11434/v1. Is Ollama or LM Studio running?".into());
                s.modal = Some(Modal::Settings { tab: tab::AI });
            }),
            // The real thing: KEPT_AI_PROVIDER (and KEPT_AI_MODEL) describe and tag the newest
            // pictures (KEPT_AI_COUNT of them, default 1), then the first is shown selected.
            ("ai-live", |s| {
                let provider = std::env::var("KEPT_AI_PROVIDER").unwrap_or_else(|_| "claude-code".into());
                let model = std::env::var("KEPT_AI_MODEL").unwrap_or_default();
                let n = std::env::var("KEPT_AI_COUNT").ok().and_then(|v| v.parse().ok()).unwrap_or(1usize);
                s.settings.ai.provider = provider.clone();
                s.settings.ai.models.insert(provider, model);
                s.save_settings();
                let ids: Vec<String> = {
                    let lib = s.store.lock();
                    let mut v: Vec<&crate::model::Item> = lib.data.items.iter().filter(|it| it.is_live() && it.thumb.is_some()).collect();
                    v.sort_by_key(|it| std::cmp::Reverse(it.added));
                    v.into_iter().take(n).map(|it| it.id.clone()).collect()
                };
                let start = std::time::Instant::now();
                let err = crate::ai::describe_now(&s.store, ids.clone());
                eprintln!("ai-live: {} item(s) in {:.1} s{}", ids.len(), start.elapsed().as_secs_f32(), err.map(|e| format!(", error: {e}")).unwrap_or_default());
                {
                    let lib = s.store.lock();
                    for id in &ids {
                        if let Some(it) = lib.get(id) {
                            eprintln!("  {} | {} | {} | {:?} | {}", it.id, it.name, it.description, it.tags, it.ai_by);
                        }
                    }
                }
                if let Some(id) = ids.first() {
                    s.select_only(id);
                    s.load_inspector();
                }
            }),
            ("smart", |s| actions::open_smart_editor(s, None)),
            ("addlink", |s| actions::open_add_link(s)),
            ("multi", |s| {
                let (list, _) = s.list();
                s.selection = list.iter().take(4).cloned().collect();
                s.load_inspector();
            }),
            ("video", |s| scene_kind(s, Kind::Video)),
            ("note", |s| scene_kind(s, Kind::Note)),
            ("color", |s| {
                s.show_filter_bar = true;
                s.popover = Some(Popover::Color);
                scene_selected(s);
            }),
            ("zoom", |s| s.popover = Some(Popover::Zoom)),
            ("duplicates", |s| {
                s.set_view(View::Duplicates);
                scene_selected(s);
            }),
            ("similar", |s| {
                let id = s.store.lock().data.items.iter().find(|it| it.kind == Kind::Image && it.dhash.len() == 16).map(|it| it.id.clone());
                if let Some(id) = id {
                    actions::find_similar(s, &id);
                }
            }),
            ("ql-audio", |s| scene_quick(s, |it| it.kind == Kind::Audio)),
            ("ql-pdf", |s| scene_quick(s, |it| it.ext == "pdf")),
            ("update", |s| {
                s.update = UpdateState::Available(crate::install::Release {
                    version: "0.4.0".into(),
                    notes: "Smooth zoom in Quick Look, with the original loaded ahead so it's sharp at once.\n\nGet full-size version: right-click a picture or video saved small to download the original into the same item.\n\nThe browser extension reloads itself when Kept updates it.".into(),
                    url: "https://github.com/nkcbuilds/kept/releases".into(),
                    asset: None,
                });
                s.update_card = true;
            }),
            ("jobs", |s| {
                let a = s.store.job_start("Downloading \u{201c}Humanity now has a fully reusable rocket\u{201d}");
                s.store.job_update(a, None, 0.42);
                let b = s.store.job_start("Getting the video from instagram.com");
                s.store.job_finish(b, Some("Couldn't download the video: this post needs you to be signed in. Kept the frame with a link instead.".into()));
            }),
            ("update-installing", |s| {
                s.update = UpdateState::Installing;
                s.update_progress = 0.62;
                s.update_card = true;
            }),
            ("update-ready", |s| {
                s.update = UpdateState::Ready("0.4.0".into());
                s.update_card = true;
            }),
            // The real check (and install) against KEPT_UPDATE_FEED, to test the updater end to
            // end from a copy of kept.exe.
            ("update-live", |s| {
                s.update = match crate::install::check() {
                    Ok(Some(rel)) => UpdateState::Available(rel),
                    Ok(None) => UpdateState::UpToDate,
                    Err(e) => UpdateState::Failed(e),
                };
                s.update_card = true;
            }),
            ("update-apply", |s| {
                s.update = match crate::install::check() {
                    Ok(Some(rel)) => match crate::install::apply(&rel) {
                        Ok(()) => UpdateState::Ready(rel.version),
                        Err(e) => UpdateState::Failed(e),
                    },
                    Ok(None) => UpdateState::UpToDate,
                    Err(e) => UpdateState::Failed(e),
                };
                s.update_card = true;
            }),
            // "Get full-size version" on every picture and video that has a source, for testing.
            ("fullsize", |s| {
                let ids: Vec<String> = s.store.lock().data.items.iter().filter(|it| matches!(it.kind, Kind::Image | Kind::Video) && !it.source_url.is_empty()).map(|it| it.id.clone()).collect();
                for id in ids {
                    match crate::upgrade::upgrade(&s.store, &id) {
                        Ok(crate::upgrade::Upgraded::Bigger(px)) => eprintln!("kept: {id} upgraded {px:?}"),
                        Ok(crate::upgrade::Upgraded::AlreadyBest) => eprintln!("kept: {id} already best"),
                        Err(e) => eprintln!("kept: {id} {e}"),
                    }
                    crate::media::process(&s.store, &id);
                }
                s.store.save_now();
            }),
            ("update-dot", |s| {
                s.update = UpdateState::Available(crate::install::Release { version: "0.4.0".into(), notes: String::new(), url: String::new(), asset: None });
            }),
            ("folder", |s| {
                let id = s.store.lock().data.folders.iter().find(|f| f.name == "Websites").map(|f| f.id.clone());
                if let Some(id) = id {
                    s.set_view(View::Folder(id));
                }
            }),
        ],
        ..AppSpec::new("Kept", (1380.0, 860.0), init_state, view)
    };
    let mut app = App::new(spec)
        // Draws Quick Look's 3D models; every other frame is Rune's own.
        .compositor(viewer3d::Viewer::new())
        .titlebar(Titlebar::new(theme::TITLEBAR_H))
        // Menus are drawn in the window, in Kept's own style, rather than by the system.
        .in_window_popup_menus(true)
        .on_popup_menu(|s: &mut State, req, _| s.menu = Some(req))
        .centered()
        .args(std::env::args().skip(1).filter(|a| a != crate::tray::HIDDEN_FLAG));
    if !headless {
        // Closing the window keeps Kept in the tray, without the window's GPU memory.
        app = app.keep_running().release_gpu_when_closed();
        if hidden {
            app = app.windowless();
        }
    }
    let handle = app.handle();
    if !headless {
        // A window that has just opened (or come back from the tray) draws its first frames on
        // the CPU, hands over to the GPU, then redraws only what changes. Once in a while a
        // panel came up half drawn after that (fields without their fills, labels on top of
        // each other) and stayed so until something there changed. Once it has settled, the
        // whole window is drawn again from nothing, so a stale part can't stay.
        let h = handle.clone();
        app = app.on_window(move |_| {
            let h = h.clone();
            std::thread::spawn(move || {
                for wait in [700, 1600] {
                    std::thread::sleep(std::time::Duration::from_millis(wait));
                    h.update(|s: &mut State, tx: &mut Tx| {
                        tx.release_damage_copy();
                        s.settle = s.settle.wrapping_add(1);
                    });
                }
            });
        });
        crate::install::cleanup_after_update();
        // A Mac can only make its menu bar item once the app is running (NSApplication is up).
        if crate::os::MAC {
            let h = handle.clone();
            handle.update(move |_: &mut State, _| crate::tray::start(h));
        } else {
            crate::tray::start(handle.clone());
        }
        let h = handle.clone();
        // Global shortcuts and the daily update check, once the app is up.
        handle.update(move |s: &mut State, _| {
            if s.settings.global_shortcuts {
                actions::register_shortcuts(s, &h);
            }
            actions::maybe_check_updates(s);
        });
        // Kept lives in the tray for days, so it looks again every few hours.
        let h = handle.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(6 * 3600));
            h.update(|s: &mut State, _| actions::maybe_check_updates(s));
        });
        let h = handle.clone();
        std::thread::spawn(move || {
            let on = crate::tray::starts_with_windows();
            crate::tray::refresh(on);
            h.update(move |s: &mut State, _| s.login = Some(on));
        });
    }
    let pending = Arc::new(AtomicBool::new(false));
    app.init(move || {
        let mut s = init_state();
        s.handle = Some(handle.clone());
        let h = handle.clone();
        let p = pending.clone();
        s.store.set_notify(move || {
            if !p.swap(true, Ordering::AcqRel) {
                let p = p.clone();
                h.update(move |s: &mut State, _| {
                    p.store(false, Ordering::Release);
                    s.on_store_changed();
                });
            }
        });
        s.store.start_saver();
        media::start(&s.store);
        if !rune::is_headless() {
            server::start(s.store.clone());
        }
        s
    })
    .on_close(|s: &mut State, tx: &mut Tx| {
        // The window is gone (to the tray, or for good): stop playback and let the decoded
        // previews go, so the tray idles small.
        s.quick = None;
        s.popover = None;
        s.handles.borrow_mut().clear();
        viewer3d::forget();
        #[cfg(windows)]
        crate::winwindow::reopen_on_gpu();
        let mut ctx = s.store.ui_context();
        ctx.window_open = false;
        s.store.set_ui_context(ctx);
        s.save_settings();
        s.store.save_now();
        if !s.settings.close_to_tray && !rune::quitting() {
            tx.quit();
        }
    })
    .on_quit(|s: &mut State, _| {
        s.save_settings();
        s.store.save_now();
    })
    .run();
    crate::tray::stop();
}
