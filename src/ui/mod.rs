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
mod widgets;

use std::cell::RefCell;
use std::collections::HashMap;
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
    pub const ABOUT: u8 = 5;
    pub const NAMES: [&str; 6] = ["General", "Capture", "Plugins", "Extension", "Agents", "About"];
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
}

impl QuickLook {
    pub fn new(id: String, player: Option<Player>) -> QuickLook {
        QuickLook { id, player, comments: false, draft: None, note: TextEdit::default() }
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

/// Derived data the view rebuilds when the library or the view settings change.
#[derive(Default)]
pub struct Cache {
    pub key: Option<(u64, View, Filters, Sort)>,
    pub list: Rc<Vec<String>>,
    pub counts_rev: Option<u64>,
    pub counts: Rc<Counts>,
    pub grid_key: Option<(u64, u32, u32, Layout, usize)>,
    pub grid: Option<Rc<GridModel>>,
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
    pub toasts: Vec<Toast>,
    pub toast_seq: u64,
    pub drop_hover: bool,
    pub drop_folder: Option<String>,
    pub images: Option<ImageCache>,
    pub waker: Option<Waker>,
    pub handle: Option<AppHandle<State>>,
    pub cache: RefCell<Cache>,
    /// Image handles the view asked for, with the frame that last used each; handles unused
    /// for a few frames are dropped once there are many, so the decoder can free their pixels.
    pub handles: RefCell<HashMap<(PathBuf, u32), (Image, u64)>>,
    pub frame: std::cell::Cell<u64>,
    /// Device pixels per point, for sizing decodes.
    pub scale: std::cell::Cell<f32>,
    /// Whether Kept starts with Windows; `None` until the registry has been read.
    pub login: Option<bool>,
    pub plugins: Vec<crate::plugins::Plugin>,
    pub update: UpdateState,
    /// Global shortcuts registered with Windows, to take back when they're turned off.
    pub shortcut_ids: Vec<rune::ShortcutId>,
}

impl State {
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
            thumb: settings.thumb_size.clamp(70.0, 520.0),
            show_inspector: settings.show_inspector,
            settings,
            view: View::All,
            filters: Filters::default(),
            sort,
            layout,
            show_filter_bar: false,
            show_sidebar: true,
            selection: Vec::new(),
            anchor: None,
            search: TextEdit::default(),
            search_open: false,
            ins: InspectorFields::default(),
            focused: None,
            modal: None,
            popover: None,
            menu: None,
            hex: TextEdit::default(),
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
            shortcut_ids: Vec::new(),
        };
        s.rev = s.store.lock().rev;
        s
    }

    /// The visible item ids, in order, and the sidebar counts.
    pub fn list(&self) -> (Rc<Vec<String>>, Rc<Counts>) {
        let lib = self.store.lock();
        let key = (lib.rev, self.view.clone(), self.filters.clone(), self.sort);
        let mut c = self.cache.borrow_mut();
        let timing = std::env::var_os("KEPT_TIMING").is_some();
        if c.key.as_ref() != Some(&key) {
            let t = std::time::Instant::now();
            let idx = filter::query(&lib, &self.view, &self.filters, self.sort);
            c.list = Rc::new(idx.into_iter().map(|i| lib.data.items[i].id.clone()).collect());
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
        (c.list.clone(), c.counts.clone())
    }

    /// An image handle for a file, decoded off the UI thread at `max_pt` points (times the
    /// display scale) on its longest side, or at full size for 0.
    pub fn image(&self, path: &std::path::Path, max_pt: u32) -> Option<Image> {
        let cache = self.images.as_ref()?;
        let frame = self.frame.get();
        let scale = self.scale.get();
        let mut h = self.handles.borrow_mut();
        let key = (path.to_path_buf(), max_pt);
        let e = h.entry(key).or_insert_with(|| {
            let img = if max_pt == 0 { cache.file(path, 512.0, 2.0) } else { cache.file_scaled(path, max_pt as f32, scale) };
            (img, frame)
        });
        e.1 = frame;
        Some(e.0.clone())
    }

    /// Called once per view build: drop handles nothing has drawn for a while.
    fn sweep_images(&self) {
        let frame = self.frame.get() + 1;
        self.frame.set(frame);
        let mut h = self.handles.borrow_mut();
        if h.len() > 700 {
            h.retain(|_, (_, used)| frame.saturating_sub(*used) < 3);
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
        self.anchor = None;
        self.load_inspector();
    }

    pub fn select_only(&mut self, id: &str) {
        self.selection = vec![id.to_string()];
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

    pub fn selected_items(&self) -> Vec<crate::model::Item> {
        let lib = self.store.lock();
        self.selection.iter().filter_map(|id| lib.get(id).cloned()).collect()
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
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let scale = cx.env().scale.max(1.0);
    if (s.scale.get() - scale).abs() > 0.01 {
        s.scale.set(scale);
        s.handles.borrow_mut().clear();
    }
    s.sweep_images();
    let (list, counts) = s.list();
    let main = col()
        .key("main")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .fill(theme::bg())
        .child(toolbar::toolbar(s, cx, &list))
        .children(s.show_filter_bar.then(|| toolbar::filter_bar(s)))
        .child(grid::grid(s, cx, &list));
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
    for layer in overlay::layers(s, cx) {
        root = root.child(layer);
    }
    root
}

fn on_key(s: &mut State, k: &KeyEvent, tx: &mut Tx) -> bool {
    actions::on_key(s, k, tx)
}

/// A filled-in library and selection for headless snapshots (`--scene`).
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
    if !headless && !rune::single_instance("cool.kept.app") {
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
                                crate::model::Annotation { id: "a1".into(), x: 0.08, y: 0.1, w: 0.3, h: 0.25, text: "Love this type pairing".into(), added: 0 },
                                crate::model::Annotation { id: "a2".into(), x: 0.6, y: 0.55, w: 0.0, h: 0.0, text: "Button colour for the launch page".into(), added: 0 },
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
        crate::install::cleanup_after_update();
        crate::tray::start(handle.clone());
        let h = handle.clone();
        // Global shortcuts and the daily update check, once the app is up.
        handle.update(move |s: &mut State, _| {
            if s.settings.global_shortcuts {
                actions::register_shortcuts(s, &h);
            }
            actions::maybe_check_updates(s);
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
