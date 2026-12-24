//! Persistent Mac notes in an edge editor and movable note windows.
#![allow(dead_code)]

#[path = "../app.rs"]
mod app;
#[path = "../appearance.rs"]
mod appearance;
#[path = "../checklist.rs"]
mod checklist;
#[path = "../config.rs"]
mod config;
#[path = "../edge_surface.rs"]
pub mod edge_surface;
#[path = "../edit_history.rs"]
mod edit_history;
#[path = "../editor.rs"]
mod editor;
#[path = "../manager.rs"]
mod manager;
#[path = "../motion.rs"]
mod motion;
#[path = "../note_controls.rs"]
mod note_controls;
#[path = "../note_session.rs"]
mod note_session;
#[path = "../note_text.rs"]
mod note_text;
#[path = "../notebook.rs"]
mod notebook;
#[path = "../settings.rs"]
mod settings;
#[path = "../storage.rs"]
mod storage;
#[path = "../text_editing.rs"]
mod text_editing;
#[path = "../ui_assets.rs"]
mod ui_assets;

use app::NoteId;
use gtk::{gio, glib, prelude::*};
use note_session::NoteSession;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    rc::{Rc, Weak},
};

const APPLICATION_ID: &str = "dev.stickies.Stickies";
const APP_NAME: &str = "Stickies";

struct StartupError {
    title: String,
    detail: String,
}

impl StartupError {
    fn new(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            detail: detail.into(),
        }
    }
}

enum StartOutcome {
    Started,
    AlreadyRunning,
}

#[cfg(target_os = "macos")]
#[link(name = "Cocoa", kind = "framework")]
#[link(name = "Carbon", kind = "framework")]
#[link(name = "QuartzCore", kind = "framework")]
#[link(name = "ServiceManagement", kind = "framework")]
#[link(name = "objc")]
unsafe extern "C" {
    fn stickies_prepare(min_width: i32, min_height: i32, max_width: i32, max_height: i32);
    fn stickies_watch_detached(window: *mut gtk::ffi::GtkWindow, id: u64);
    fn stickies_focus_window(window: *mut gtk::ffi::GtkWindow);
    fn stickies_collapse_strip(suppress: bool);
    fn stickies_login_enabled() -> bool;
    fn stickies_set_login(enabled: bool) -> bool;
    fn stickies_show_undo(id: u64);
    fn stickies_set_icon(slot: i32, alpha: *const u8, size: i32);
    fn stickies_set_tabs(data: *const u8, length: usize);
    fn stickies_watch_manager(window: *mut gtk::ffi::GtkWindow);
    fn stickies_set_note(window: *mut gtk::ffi::GtkWindow);
    fn stickies_reply_to_quit(accepted: bool);
    fn stickies_activate_existing(bundle_id: *const std::ffi::c_char);
    fn stickies_show_error(title: *const std::ffi::c_char, detail: *const std::ffi::c_char);
}

#[cfg(target_os = "macos")]
fn show_startup_error(error: &StartupError) {
    let title = std::ffi::CString::new(error.title.replace('\0', "")).unwrap_or_default();
    let detail = std::ffi::CString::new(error.detail.replace('\0', "")).unwrap_or_default();
    unsafe {
        stickies_show_error(title.as_ptr(), detail.as_ptr());
    }
}

fn configure_bundle_env() {
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    let Some(contents) = executable.parent().and_then(std::path::Path::parent) else {
        return;
    };
    let resources = contents.join("Resources");
    if !resources.is_dir() {
        return;
    }
    // SAFETY: Called once at the very start of main() before GTK, AppKit, or
    // any background threads are initialized.
    unsafe {
        if std::env::var_os("GSK_RENDERER").is_none() {
            std::env::set_var("GSK_RENDERER", "cairo");
        }
        let share = resources.join("share");
        if share.is_dir() {
            std::env::set_var("XDG_DATA_DIRS", &share);
            std::env::set_var("GTK_DATA_PREFIX", &resources);
            std::env::set_var("GTK_EXE_PREFIX", &resources);
        }
    }
    let pixbuf_dir = resources.join("lib/gdk-pixbuf-2.0");
    let template = pixbuf_dir.join("loaders.cache.in");
    let loaders_dir = pixbuf_dir.join("loaders");
    if template.is_file() && loaders_dir.is_dir() {
        match write_loader_cache(&template, &loaders_dir) {
            Ok(cache_path) => {
                // SAFETY: Still single-threaded before GTK/AppKit startup.
                unsafe {
                    std::env::set_var("GDK_PIXBUF_MODULE_FILE", cache_path);
                }
            }
            Err(error) => eprintln!("Could not prepare GdkPixbuf loader cache: {error}"),
        }
    }
}

fn write_loader_cache(
    template_path: &std::path::Path,
    loaders_dir: &std::path::Path,
) -> std::io::Result<PathBuf> {
    let template = std::fs::read_to_string(template_path)?;
    let escaped = loaders_dir
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let rendered = template.replace("@BUNDLE_LOADERS_DIR@", &escaped);
    let cache_dir = glib::user_cache_dir().join("stickies");
    std::fs::create_dir_all(&cache_dir)?;
    let cache_path = cache_dir.join("loaders.cache");
    let tmp_path = cache_dir.join("loaders.cache.tmp");
    std::fs::write(&tmp_path, rendered)?;
    std::fs::rename(&tmp_path, &cache_path)?;
    Ok(cache_path)
}

// Avoid clipped strokes on small Inter labels at 1x.
// Give GTK its own FreeType map. AppKit still loads the strip fonts from the bundle.
fn configure_fonts() -> Result<(), Box<dyn std::error::Error>> {
    use pango::prelude::FontMapExt;

    let map = pangocairo::FontMap::for_font_type(gtk::cairo::FontType::FontTypeFt)
        .ok_or("Pango was built without FreeType")?;
    let executable = std::env::current_exe()?;
    let contents = executable
        .parent()
        .and_then(std::path::Path::parent)
        .ok_or("Missing app bundle")?;
    for entry in std::fs::read_dir(contents.join("Resources/Fonts"))? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "ttf") {
            map.add_font_file(&path)?;
        }
    }
    pangocairo::FontMap::set_default(Some(map.downcast_ref().ok_or("Invalid Cairo font map")?));
    Ok(())
}

fn apply_motion_preference(reduced_motion: bool) {
    if let Some(settings) = gtk::Settings::default() {
        if reduced_motion {
            settings.set_gtk_enable_animations(false);
        } else {
            settings.reset_property("gtk-enable-animations");
        }
    }
}

fn setup(application: &gtk::Application) -> Result<StartOutcome, StartupError> {
    adw::init().map_err(|error| {
        StartupError::new("Stickies could not initialize the UI", error.to_string())
    })?;
    gio::resources_register_include!("stickies.gresource").map_err(|error| {
        StartupError::new("Stickies could not load UI assets", error.to_string())
    })?;
    #[cfg(target_os = "macos")]
    for (slot, (notebook, name)) in [
        (false, "plus"),
        (false, "search"),
        (false, "grid"),
        (true, "plus"),
        (true, "search"),
        (true, "grid"),
    ]
    .into_iter()
    .enumerate()
    {
        if let Some(alpha) = ui_assets::edge_icon_alpha(notebook, name, 26) {
            unsafe {
                stickies_set_icon(slot as i32, alpha.as_ptr(), 26);
            }
        }
    }
    let dir = glib::home_dir().join("Library/Application Support/Stickies");
    std::fs::create_dir_all(&dir).map_err(|error| {
        StartupError::new("Stickies could not open your notes", error.to_string())
    })?;
    // Storage::open removes abandoned drafts. Never do that to another live editor.
    let lock = std::fs::File::options()
        .create(true)
        .append(true)
        .open(dir.join("notes.lock"))
        .map_err(|error| {
            StartupError::new("Stickies could not open your notes", error.to_string())
        })?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            #[cfg(target_os = "macos")]
            unsafe {
                stickies_activate_existing(c"dev.stickies.Stickies".as_ptr());
            }
            return Ok(StartOutcome::AlreadyRunning);
        }
        Err(std::fs::TryLockError::Error(error)) => {
            return Err(StartupError::new(
                "Stickies could not open your notes",
                error.to_string(),
            ));
        }
    }
    let display = gtk::gdk::Display::default()
        .ok_or_else(|| StartupError::new("Stickies could not open a display", "No display"))?;
    let config_path = dir.join("config.toml");
    let (mut config, config_valid) = match config::Config::load(&config_path) {
        Ok(config) => (config, true),
        Err(error) => {
            eprintln!("Stickies ignored invalid configuration: {error}");
            (config::Config::default(), false)
        }
    };
    let database = dir.join("notes.db");
    let storage = Rc::new(storage::Storage::open(&database).map_err(|error| {
        StartupError::new("Stickies could not open your notes", error.to_string())
    })?);
    if config_valid
        && config
            .legacy_note_defaults
            .into_iter()
            .any(|present| present)
    {
        storage
            .migrate_note_defaults(
                config.legacy_note_defaults[0].then_some(config.font),
                config.legacy_note_defaults[1].then_some(config.paper),
            )
            .map_err(|error| {
                StartupError::new(
                    "Stickies could not preserve per-note appearance",
                    error.to_string(),
                )
            })?;
        config.font = config::Font::Theme;
        config.paper = config::Paper::Plain;
        config.legacy_note_defaults = [false; 2];
        config.save(&config_path).map_err(|error| {
            StartupError::new(
                "Stickies could not update the configuration",
                format!(
                    "Note styles were preserved, but the old global defaults could not be removed: {error}"
                ),
            )
        })?;
    }
    apply_motion_preference(config.reduced_motion);
    let provider = gtk::CssProvider::new();
    appearance::apply(&provider, &config);
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let mac_style = gtk::CssProvider::new();
    mac_style.load_from_data(
        ".inline-check { margin-right: 0; padding: 2px 4px; }
         window.note-window { background: transparent; box-shadow: none; border: none; outline: none; }",
    );
    gtk::style_context_add_provider_for_display(
        &display,
        &mac_style,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
    );
    let notebook_provider = gtk::CssProvider::new();
    notebook_provider.load_from_data(&edge_surface::scale_css(include_str!(
        "../../assets/notebook.css"
    )));
    gtk::style_context_add_provider_for_display(
        &display,
        &notebook_provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 2,
    );

    let window = gtk::ApplicationWindow::builder()
        .application(application)
        .decorated(false)
        .resizable(true)
        .hide_on_close(true)
        .default_width(editor::WIDTH)
        .default_height(editor::HEIGHT)
        .build();
    window.add_css_class("note-window");
    let book = Rc::new(Notebook {
        config: Rc::new(RefCell::new(config)),
        config_valid,
        storage,
        window: window.clone(),
        current: RefCell::new(None),
        detached: RefCell::new(HashMap::new()),
        manager: RefCell::new(None),
        sessions: RefCell::new(HashMap::new()),
        sort: Cell::new(storage::NoteSort::Recent),
        provider,
        config_path,
    });
    // Preload the first editor without presenting or activating a window.
    if let Some(first) = book
        .storage
        .load_deck_notes(1, book.sort.get())
        .map_err(|error| {
            StartupError::new("Stickies could not open your notes", error.to_string())
        })?
        .pop()
    {
        book.attach(first.id);
    }
    let weak = Rc::downgrade(&book);
    window.connect_close_request(move |_| {
        if let Some(book) = weak.upgrade() {
            if !book.flush() {
                return glib::Propagation::Stop;
            }
            let draft = book
                .current
                .borrow()
                .as_ref()
                .is_some_and(|e| book.storage.is_draft(e.id()).unwrap_or(false));
            if draft {
                if !book.release_docked() {
                    return glib::Propagation::Stop;
                }
            } else if let Some(editor) = book.current.borrow().as_ref() {
                editor.reset_hidden();
            }
        }
        glib::Propagation::Proceed
    });
    let weak = Rc::downgrade(&book);
    window.connect_map(move |_| {
        if let Some(book) = weak.upgrade()
            && let Some(editor) = book.current.borrow().as_ref()
        {
            editor.activity();
            editor.body.grab_focus();
        }
    });
    let weak = Rc::downgrade(&book);
    bind_escape(&window, move || weak.upgrade()?.current.borrow().clone());

    let new = gio::SimpleAction::new("new", None);
    let weak = Rc::downgrade(&book);
    new.connect_activate(move |_, _| {
        if let Some(book) = weak.upgrade() {
            book.switch(None);
        }
    });
    window.add_action(&new);
    application.set_accels_for_action("win.new", &["<Meta>n"]);
    let open = gio::SimpleAction::new("open", Some(&u64::static_variant_type()));
    let weak = Rc::downgrade(&book);
    open.connect_activate(move |_, value| {
        if let Some(book) = weak.upgrade()
            && let Some(id) = value.and_then(|v| v.get::<u64>())
        {
            book.switch(Some(app::NoteId::new(id)));
        }
    });
    window.add_action(&open);
    let undo = gio::SimpleAction::new("undo-delete", Some(&u64::static_variant_type()));
    let weak = Rc::downgrade(&book);
    undo.connect_activate(move |_, value| {
        if let Some(book) = weak.upgrade()
            && let Some(id) = value.and_then(|v| v.get::<u64>())
        {
            match book.storage.undo_delete(NoteId::new(id)) {
                Ok(()) => book.refresh_collection(),
                Err(error) => book.error(error),
            }
        }
    });
    window.add_action(&undo);
    for name in ["search", "all", "settings"] {
        let action = gio::SimpleAction::new(name, None);
        let weak = Rc::downgrade(&book);
        action.connect_activate(move |_, _| {
            if let Some(book) = weak.upgrade() {
                book.show_manager(name);
            }
        });
        window.add_action(&action);
    }
    let quit = gio::SimpleAction::new("quit", None);
    let weak = Rc::downgrade(&book);
    quit.connect_activate(move |_, _| {
        let ok = if let Some(book) = weak.upgrade() {
            let mut flushed = book.flush();
            let detached: Vec<_> = book
                .detached
                .borrow()
                .values()
                .map(|note| note.editor.clone())
                .collect();
            for editor in detached {
                flushed &= editor.flush();
            }
            if let Some(manager) = book.manager.borrow().as_ref() {
                flushed &= manager.flush();
            }
            if flushed && let Some(app) = book.window.application() {
                app.quit();
                true
            } else {
                false
            }
        } else {
            false
        };
        if !ok {
            #[cfg(target_os = "macos")]
            unsafe {
                stickies_reply_to_quit(false);
            }
        }
    });
    application.add_action(&quit);
    application.set_accels_for_action("app.quit", &["<Meta>q"]);

    // The native panel borrows this hidden GTK window until application shutdown.
    #[cfg(target_os = "macos")]
    unsafe {
        stickies_set_note(window.upcast_ref::<gtk::Window>().as_ptr());
    }
    book.refresh_tabs();
    application.connect_shutdown(move |_| {
        #[cfg(target_os = "macos")]
        unsafe {
            stickies_set_note(std::ptr::null_mut());
        }
        if let Some(manager) = book.manager.take() {
            manager.close_editor();
        }
        if let Some(editor) = book.current.take() {
            editor.stop();
        }
        for note in book.detached.take().into_values() {
            note.editor.stop();
            note.window.destroy();
        }
        window.destroy();
        let _ = lock.unlock();
        #[cfg(target_os = "macos")]
        unsafe {
            stickies_reply_to_quit(true);
        }
    });
    Ok(StartOutcome::Started)
}

fn bind_escape(
    window: &gtk::ApplicationWindow,
    editor: impl Fn() -> Option<Rc<editor::Editor>> + 'static,
) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape
            && let Some(editor) = editor()
        {
            editor.escape();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
}

fn bind_editor(book: &Rc<Notebook>, window: &gtk::ApplicationWindow, editor: &Rc<editor::Editor>) {
    let weak_book = Rc::downgrade(book);
    let weak_editor = Rc::downgrade(editor);
    editor.controls.delete.connect_clicked(move |_| {
        let (Some(book), Some(editor)) = (weak_book.upgrade(), weak_editor.upgrade()) else {
            return;
        };
        if !editor.flush() {
            return;
        }
        let id = editor.id();
        let draft = match book.storage.is_draft(id) {
            Ok(draft) => draft,
            Err(error) => return editor.message(&format!("Could not check note: {error}")),
        };
        if let Err(error) =
            manager::change_collection(&book.storage, id, manager::ManagerChange::Delete)
        {
            return editor.message(&format!("Could not delete note: {error}"));
        }
        book.close_note(id);
        book.refresh_collection();
        if !draft {
            #[cfg(target_os = "macos")]
            unsafe {
                stickies_show_undo(id.value());
            }
        }
    });
    editor.resize.add_css_class("prototype-resize");
    editor
        .title
        .bind_property("text", window, "title")
        .sync_create()
        .build();
    let weak = window.downgrade();
    editor.close.add_css_class("prototype-close");
    editor.close.connect_clicked(move |_| {
        if let Some(window) = weak.upgrade() {
            window.close();
        }
    });
    window.set_child(Some(&editor.root));
}

fn present_note(window: &gtk::ApplicationWindow) {
    window.present();
    #[cfg(target_os = "macos")]
    unsafe {
        stickies_focus_window(window.upcast_ref::<gtk::Window>().as_ptr());
    }
}

struct Detached {
    window: gtk::ApplicationWindow,
    editor: Rc<editor::Editor>,
}

struct Notebook {
    storage: Rc<storage::Storage>,
    config: Rc<RefCell<config::Config>>,
    config_valid: bool,
    window: gtk::ApplicationWindow,
    current: RefCell<Option<Rc<editor::Editor>>>,
    detached: RefCell<HashMap<NoteId, Detached>>,
    manager: RefCell<Option<manager::ManagerWindow>>,
    sessions: RefCell<HashMap<NoteId, Weak<NoteSession>>>,
    sort: Cell<storage::NoteSort>,
    provider: gtk::CssProvider,
    config_path: PathBuf,
}

impl Notebook {
    fn flush(&self) -> bool {
        self.current.borrow().as_ref().is_none_or(|e| e.flush())
    }

    fn error(&self, error: storage::StorageError) {
        gtk::AlertDialog::builder()
            .message("Could not update notes")
            .detail(error.to_string())
            .build()
            .show(Some(&self.window));
    }

    fn refresh_tabs(&self) {
        let config = self.config.borrow();
        let notes = match self
            .storage
            .load_deck_notes(config.visible_notes, self.sort.get())
        {
            Ok(notes) => notes,
            Err(error) => return self.error(error),
        };
        let theme = match config.theme {
            config::Theme::Playful if config.clean_playful() => "playful-clean",
            config::Theme::Playful => "playful-wavy",
            config::Theme::Paper => "paper",
            config::Theme::Minimal if appearance::dark(&config) => "minimal-dark",
            config::Theme::Minimal => "minimal-light",
            config::Theme::Notebook => "notebook",
        };
        let is_notebook = config.theme == config::Theme::Notebook;
        let tabs: Vec<_> = notes
            .iter()
            .map(|note| {
                let title = note.title.trim();
                let title = if title.is_empty() {
                    "Untitled note"
                } else {
                    title
                };
                let (ar, ag, ab) = if is_notebook {
                    notebook::palette(note.color)
                } else {
                    note.color.accent()
                };
                let (fr, fg, fb) = note.color.fill();
                serde_json::json!({
                    "id": note.id.value(),
                    "title": title.chars().take(40).collect::<String>().to_uppercase(),
                    "fill": [fr, fg, fb],
                    "accent": [f64::from(ar) / 255.0, f64::from(ag) / 255.0, f64::from(ab) / 255.0],
                })
            })
            .collect();
        let strip = serde_json::json!({
            "tabs": tabs,
            "theme": theme,
            "visible_notes": config.visible_notes,
            "stacked": config.tab_layout == config::TabLayout::Stacked,
            "tag": config.marker_style == config::MarkerStyle::Dots,
            "current": self.current.borrow().as_ref().map_or(0, |e| e.id().value()),
            "edge": config.edge,
            "offset": config.marker_offset,
            "hover": config.edge_hover_enabled,
            "motion": !config.reduced_motion,
            "hide_fullscreen": config.hide_in_fullscreen,
            "wavy": config.theme == config::Theme::Playful && !config.clean_playful(),
        })
        .to_string();
        // AppKit copies the small display list synchronously on the UI thread.
        #[cfg(target_os = "macos")]
        unsafe {
            stickies_set_tabs(strip.as_ptr(), strip.len());
        }
        #[cfg(not(target_os = "macos"))]
        let _ = strip;
    }

    fn session(self: &Rc<Self>, id: NoteId) -> Option<Rc<NoteSession>> {
        if let Some(session) = self.sessions.borrow().get(&id).and_then(Weak::upgrade) {
            return Some(session);
        }
        let note = match self.storage.load_note(id) {
            Ok(note) => note,
            Err(err) => {
                self.error(err);
                return None;
            }
        };
        let weak = Rc::downgrade(self);
        let session = NoteSession::new(note, self.storage.clone(), move || {
            // A save may run while the manager is changing its selection.
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(book) = weak.upgrade() {
                    book.refresh_collection();
                }
            });
        });
        let mut sessions = self.sessions.borrow_mut();
        sessions.retain(|_, session| session.strong_count() > 0);
        sessions.insert(id, Rc::downgrade(&session));
        Some(session)
    }

    fn switch(self: &Rc<Self>, id: Option<NoteId>) {
        if let Some(id) = id
            && self.detached.borrow().contains_key(&id)
        {
            if self.window.is_visible() {
                self.window.close();
                if self.window.is_visible() {
                    return; // A failed save kept the docked note open.
                }
            }
            #[cfg(target_os = "macos")]
            unsafe {
                stickies_collapse_strip(true);
            }
            self.pop_out(id);
            return;
        }
        // Reopening the preloaded note needs no save, database query or strip rebuild.
        let reopening = self
            .current
            .borrow()
            .as_ref()
            .is_some_and(|e| Some(e.id()) == id);
        if !reopening {
            if !self.flush() {
                return;
            }
            let target = match id {
                Some(id) => id,
                None => match self.storage.create_new_note("") {
                    Ok(note) => note.id,
                    Err(err) => return self.error(err),
                },
            };
            if !self.attach(target) {
                return;
            }
        }
        present_note(&self.window);
        if !reopening {
            self.refresh_tabs();
        }
        if let Some(editor) = self.current.borrow().as_ref() {
            editor.activity();
            if id.is_none() {
                editor.title.grab_focus();
            } else {
                editor.body.grab_focus();
            }
        }
    }

    fn release_docked(&self) -> bool {
        if self
            .current
            .borrow()
            .as_ref()
            .is_some_and(|editor| !editor.stop())
        {
            return false;
        }
        self.window.set_child(None::<&gtk::Widget>);
        self.current.take();
        true
    }

    fn set_docked_grip(&self, editor: &editor::Editor) {
        use config::ScreenEdge;
        use gtk::gdk::SurfaceEdge;
        let edge = self.config.borrow().edge;
        editor.set_resize_edge(match edge {
            ScreenEdge::Right => SurfaceEdge::SouthWest,
            ScreenEdge::Bottom => SurfaceEdge::NorthWest,
            ScreenEdge::Left | ScreenEdge::Top => SurfaceEdge::SouthEast,
        });
    }

    fn attach(self: &Rc<Self>, id: NoteId) -> bool {
        let Some(session) = self.session(id) else {
            return false;
        };
        if !self.release_docked() {
            return false;
        }
        let weak = self.window.downgrade();
        let editor = editor::Editor::new(session, self.config.clone(), true, move || {
            if let Some(window) = weak.upgrade()
                && window.is_visible()
            {
                window.close();
            }
        });
        self.set_docked_grip(&editor);
        if let Some(popout) = &editor.separate {
            let weak = Rc::downgrade(self);
            popout.connect_clicked(move |_| {
                if let Some(book) = weak.upgrade() {
                    book.pop_out(id);
                }
            });
        }
        bind_editor(self, &self.window, &editor);
        self.current.replace(Some(editor));
        true
    }

    fn pop_out(self: &Rc<Self>, id: NoteId) {
        if let Some(note) = self.detached.borrow().get(&id) {
            present_note(&note.window);
            note.editor.body.grab_focus();
            return;
        }
        let Some(application) = self.window.application() else {
            return;
        };
        let transferring = self.current.borrow().as_ref().is_some_and(|e| e.id() == id);
        if transferring && !self.flush() {
            return;
        }
        let Some(session) = self.session(id) else {
            return;
        };
        // Attach the destination first so an empty draft survives the transfer.
        let editor = editor::Editor::new(session, self.config.clone(), false, || {});
        if transferring && !self.release_docked() {
            editor.stop();
            return;
        }
        let window = gtk::ApplicationWindow::builder()
            .application(&application)
            .decorated(false)
            .default_width(editor::WIDTH)
            .default_height(editor::HEIGHT)
            .build();
        window.add_css_class("note-window");
        bind_editor(self, &window, &editor);
        let weak = Rc::downgrade(&editor);
        bind_escape(&window, move || weak.upgrade());
        if let Some(new) = self.window.lookup_action("new") {
            window.add_action(&new);
        }
        let weak = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            if let Some(book) = weak.upgrade() {
                if book
                    .detached
                    .borrow()
                    .get(&id)
                    .is_some_and(|note| !note.editor.stop())
                {
                    return glib::Propagation::Stop;
                }
                book.detached.borrow_mut().remove(&id);
            }
            glib::Propagation::Proceed
        });
        #[cfg(target_os = "macos")]
        unsafe {
            stickies_watch_detached(window.upcast_ref::<gtk::Window>().as_ptr(), id.value());
        }
        self.detached.borrow_mut().insert(
            id,
            Detached {
                window: window.clone(),
                editor: editor.clone(),
            },
        );
        // Keep one note mapped throughout the handoff to preserve keyboard focus.
        present_note(&window);
        editor.body.grab_focus();
        if transferring {
            #[cfg(target_os = "macos")]
            unsafe {
                stickies_collapse_strip(true);
            }
            self.window.set_visible(false);
            self.refresh_tabs();
        }
    }

    fn close_note(&self, id: NoteId) {
        if self.current.borrow().as_ref().is_some_and(|e| e.id() == id) && self.release_docked() {
            self.window.set_visible(false);
        }
        let window = self
            .detached
            .borrow()
            .get(&id)
            .map(|note| note.window.clone());
        if let Some(window) = window {
            window.close();
        }
    }

    fn refresh_collection(&self) {
        self.refresh_tabs();
        if let Some(manager) = self.manager.borrow().as_ref() {
            manager.refresh();
        }
    }

    fn show_manager(self: &Rc<Self>, action: &str) {
        if !self.flush() {
            return;
        }
        if self.manager.borrow().is_none() {
            let Some(application) = self.window.application() else {
                return;
            };
            let sessions = Rc::downgrade(self);
            let changed = Rc::downgrade(self);
            let open = Rc::downgrade(self);
            let settings = Rc::downgrade(self);
            let sorted = Rc::downgrade(self);
            let manager = manager::build_window(
                &application,
                self.storage.clone(),
                self.config.clone(),
                manager::Callbacks {
                    sort: self.sort.get(),
                    sorted: Box::new(move |sort| {
                        if let Some(book) = sorted.upgrade() {
                            book.sort.set(sort);
                            book.refresh_tabs();
                        }
                    }),
                    session: Box::new(move |id| sessions.upgrade()?.session(id)),
                    changed: Box::new(move |id, change| {
                        if let Some(book) = changed.upgrade() {
                            if change == manager::ManagerChange::Pin
                                && let Some(session) =
                                    book.sessions.borrow().get(&id).and_then(Weak::upgrade)
                            {
                                session.sync_pin();
                            }
                            if matches!(
                                change,
                                manager::ManagerChange::Archive | manager::ManagerChange::Delete
                            ) {
                                book.close_note(id);
                            }
                            book.refresh_tabs();
                        }
                    }),
                    popout: Box::new(move |id| {
                        if let Some(book) = open.upgrade() {
                            book.pop_out(id);
                        }
                    }),
                    settings: Rc::new(move |config| {
                        let book = settings.upgrade().ok_or("Stickies is closing")?;
                        if !book.config_valid {
                            return Err("The existing configuration is invalid. Correct it before saving settings; it has not been overwritten.".into());
                        }
                        config
                            .save(&book.config_path)
                            .map_err(|err| err.to_string())?;
                        #[cfg(target_os = "macos")]
                        if config.launch_at_login != book.config.borrow().launch_at_login
                            && !unsafe { stickies_set_login(config.launch_at_login) }
                        {
                            book.config
                                .borrow()
                                .save(&book.config_path)
                                .map_err(|err| err.to_string())?;
                            return Err(
                                "Could not change Launch at login. Check Stickies in System Settings → General → Login Items & Extensions."
                                    .into(),
                            );
                        }
                        let motion_changed =
                            config.reduced_motion != book.config.borrow().reduced_motion;
                        appearance::apply(&book.provider, &config);
                        book.config.replace(config);
                        if motion_changed {
                            apply_motion_preference(book.config.borrow().reduced_motion);
                        }
                        if let Some(editor) = book.current.borrow().as_ref() {
                            book.set_docked_grip(editor);
                            editor.refresh_appearance();
                            editor.activity();
                        }
                        for note in book.detached.borrow().values() {
                            note.editor.refresh_appearance();
                        }
                        if let Some(manager) = book.manager.borrow().as_ref() {
                            manager.refresh_appearance();
                        }
                        book.refresh_tabs();
                        Ok(())
                    }),
                    reposition: Rc::new(|| Err("Choose a position preset on Mac".into())),
                },
            );
            if let Some(new) = self.window.lookup_action("new") {
                manager.window().add_action(&new);
            }
            #[cfg(target_os = "macos")]
            {
                let config = self.config.clone();
                manager.on_settings_refresh(move || {
                    config.borrow_mut().launch_at_login = unsafe { stickies_login_enabled() };
                });
            }
            let weak = Rc::downgrade(self);
            manager.window().connect_close_request(move |_| {
                if let Some(book) = weak.upgrade() {
                    if book
                        .manager
                        .borrow()
                        .as_ref()
                        .is_some_and(|m| !m.close_editor())
                    {
                        return glib::Propagation::Stop;
                    }
                    book.manager.take();
                    if book.window.is_mapped()
                        && let Some(editor) = book.current.borrow().as_ref()
                    {
                        editor.body.grab_focus();
                        editor.activity();
                    }
                }
                glib::Propagation::Proceed
            });
            #[cfg(target_os = "macos")]
            unsafe {
                stickies_watch_manager(manager.window().upcast_ref::<gtk::Window>().as_ptr());
            }
            self.manager.replace(Some(manager));
        }
        if let Some(manager) = self.manager.borrow().as_ref() {
            manager.present();
            #[cfg(target_os = "macos")]
            unsafe {
                stickies_focus_window(manager.window().upcast_ref::<gtk::Window>().as_ptr());
            }
            manager.set_settings_visible(action == "settings");
            if action == "search" {
                manager.focus_search();
            }
        }
    }
}

fn main() -> glib::ExitCode {
    if !cfg!(target_os = "macos") {
        eprintln!("Stickies for macOS requires macOS.");
        return glib::ExitCode::FAILURE;
    }
    configure_bundle_env();
    // Install our NSApplication before GTK opens the display on the main thread.
    #[cfg(target_os = "macos")]
    unsafe {
        stickies_prepare(
            editor::MIN_WIDTH,
            editor::MIN_HEIGHT,
            editor::MAX_WIDTH,
            editor::MAX_HEIGHT,
        );
    }
    if let Err(error) = configure_fonts() {
        eprintln!("Using the default Mac fonts: {error}");
    }
    glib::set_application_name(APP_NAME);
    let application = gtk::Application::builder()
        .application_id(APPLICATION_ID)
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let startup_failed = Rc::new(Cell::new(false));
    let failed = startup_failed.clone();
    application.connect_activate(move |application| {
        if application.windows().is_empty() {
            match setup(application) {
                Ok(StartOutcome::Started) => {}
                Ok(StartOutcome::AlreadyRunning) => {
                    application.quit();
                }
                Err(error) => {
                    eprintln!("{}: {}", error.title, error.detail);
                    #[cfg(target_os = "macos")]
                    show_startup_error(&error);
                    failed.set(true);
                    application.quit();
                }
            }
        }
    });
    let exit = application.run();
    if startup_failed.get() {
        glib::ExitCode::FAILURE
    } else {
        exit
    }
}
