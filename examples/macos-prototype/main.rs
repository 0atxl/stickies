//! Persistent Mac notes in one reusable edge window.
#![allow(dead_code)]

#[path = "../../src/app.rs"]
mod app;
#[path = "../../src/appearance.rs"]
mod appearance;
#[path = "../../src/checklist.rs"]
mod checklist;
#[path = "../../src/config.rs"]
mod config;
#[path = "../../src/edge_surface.rs"]
pub mod edge_surface;
#[path = "../../src/edit_history.rs"]
mod edit_history;
#[path = "../../src/editor.rs"]
mod editor;
#[path = "../../src/manager.rs"]
mod manager;
#[path = "../../src/motion.rs"]
mod motion;
#[path = "../../src/note_controls.rs"]
mod note_controls;
#[path = "../../src/note_session.rs"]
mod note_session;
#[path = "../../src/note_text.rs"]
mod note_text;
#[path = "../../src/notebook.rs"]
mod notebook;
#[path = "../../src/settings.rs"]
mod settings;
#[path = "../../src/storage.rs"]
mod storage;
#[path = "../../src/text_editing.rs"]
mod text_editing;
#[path = "../../src/ui_assets.rs"]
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

#[cfg(target_os = "macos")]
#[link(name = "Cocoa", kind = "framework")]
#[link(name = "objc")]
unsafe extern "C" {
    fn stickies_prepare();
    fn stickies_set_tabs(data: *const u8, length: usize);
    fn stickies_watch_manager(window: *mut gtk::ffi::GtkWindow);
    fn stickies_set_note(window: *mut gtk::ffi::GtkWindow);
}

fn setup(application: &gtk::Application) -> Result<(), Box<dyn std::error::Error>> {
    adw::init()?;
    // AppKit loads the fonts from the bundle. Leave the user's font cache alone.
    gio::resources_register_include!("stickies.gresource")?;
    let dir = glib::home_dir().join("Library/Application Support/Stickies Prototype");
    std::fs::create_dir_all(&dir)?;
    // Storage::open removes abandoned drafts. Never do that to another live editor.
    let lock = std::fs::File::options()
        .create(true)
        .append(true)
        .open(dir.join("notes.lock"))?;
    lock.try_lock()?;
    let config_path = dir.join("config.toml");
    if !config_path.try_exists()? {
        config::Config {
            playful_edges: config::PlayfulEdges::Wavy,
            visible_notes: 5,
            ..Default::default()
        }
        .save(&config_path)?;
    }
    let config = config::Config::load(&config_path)?;
    let provider = gtk::CssProvider::new();
    appearance::apply(&provider, &config);
    gtk::style_context_add_provider_for_display(
        &gtk::gdk::Display::default().ok_or("No display")?,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let hit_area = gtk::CssProvider::new();
    hit_area.load_from_data(
        ".inline-check { margin-right: 0; padding: 2px 4px; }
         window.note-window { background: transparent; box-shadow: none; border: none; outline: none; }",
    );
    gtk::style_context_add_provider_for_display(
        &gtk::gdk::Display::default().ok_or("No display")?,
        &hit_area,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
    );

    let database = dir.join("notes.db");
    let first_launch = !database.try_exists()?;
    let storage = Rc::new(storage::Storage::open(&database)?);
    if first_launch {
        storage.create_note("Scratch", "", app::NoteColor::Yellow)?;
    }
    let window = gtk::ApplicationWindow::builder()
        .application(application)
        .decorated(false)
        .resizable(false)
        .hide_on_close(true)
        .default_width(editor::WIDTH)
        .default_height(editor::HEIGHT)
        .build();
    window.add_css_class("note-window");
    let book = Rc::new(Notebook {
        config: Rc::new(RefCell::new(config)),
        storage,
        window: window.clone(),
        current: RefCell::new(None),
        manager: RefCell::new(None),
        sessions: RefCell::new(HashMap::new()),
        sort: Cell::new(storage::NoteSort::Recent),
        provider,
        config_path,
    });
    // Preload the first editor without presenting or activating a window.
    if let Some(first) = book.storage.load_deck_notes(1, book.sort.get())?.pop() {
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
            if draft && !book.detach() {
                return glib::Propagation::Stop;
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
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(&book);
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape
            && let Some(book) = weak.upgrade()
        {
            let editor = book.current.borrow().clone();
            if let Some(editor) = editor {
                editor.escape();
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);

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
    for name in ["search", "all"] {
        let action = gio::SimpleAction::new(name, None);
        let weak = Rc::downgrade(&book);
        action.connect_activate(move |_, _| {
            if let Some(book) = weak.upgrade() {
                book.show_manager(name == "search");
            }
        });
        window.add_action(&action);
    }
    let quit = gio::SimpleAction::new("quit", None);
    let weak = Rc::downgrade(&book);
    quit.connect_activate(move |_, _| {
        if let Some(book) = weak.upgrade()
            && book.flush()
            && book
                .manager
                .borrow()
                .as_ref()
                .is_none_or(manager::ManagerWindow::flush)
            && let Some(app) = book.window.application()
        {
            app.quit();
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
        window.destroy();
        let _ = lock.unlock();
    });
    Ok(())
}

struct Notebook {
    storage: Rc<storage::Storage>,
    config: Rc<RefCell<config::Config>>,
    window: gtk::ApplicationWindow,
    current: RefCell<Option<Rc<editor::Editor>>>,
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
            .message("Could not open notes")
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
        let tabs: Vec<_> = notes
            .iter()
            .map(|note| {
                let title = note.title.trim();
                let title = if title.is_empty() {
                    "Untitled note"
                } else {
                    title
                };
                serde_json::json!({
                    "id": note.id.value(),
                    "title": title.chars().take(40).collect::<String>().to_uppercase(),
                    "color": note.color.fill(),
                })
            })
            .collect();
        let strip = serde_json::json!({
            "tabs": tabs,
            "current": self.current.borrow().as_ref().map_or(0, |e| e.id().value()),
            "hover": config.edge_hover_enabled,
            "motion": !config.reduced_motion,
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
                    book.refresh_tabs();
                    if let Some(manager) = book.manager.borrow().clone() {
                        manager.refresh();
                    }
                }
            });
        });
        let mut sessions = self.sessions.borrow_mut();
        sessions.retain(|_, session| session.strong_count() > 0);
        sessions.insert(id, Rc::downgrade(&session));
        Some(session)
    }

    fn switch(self: &Rc<Self>, id: Option<NoteId>) {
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
        self.window.present();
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

    fn detach(&self) -> bool {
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

    fn attach(self: &Rc<Self>, id: NoteId) -> bool {
        let Some(session) = self.session(id) else {
            return false;
        };
        if !self.detach() {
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
        editor.resize.set_visible(false);
        editor.controls.delete.set_visible(false);
        if let Some(popout) = &editor.separate {
            popout.set_visible(false);
        }
        editor
            .title
            .bind_property("text", &self.window, "title")
            .sync_create()
            .build();
        let weak = self.window.downgrade();
        editor.close.add_css_class("prototype-close");
        editor.close.connect_clicked(move |_| {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
        });
        self.window.set_child(Some(&editor.root));
        self.current.replace(Some(editor));
        true
    }

    fn show_manager(self: &Rc<Self>, search: bool) {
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
                            if matches!(
                                change,
                                manager::ManagerChange::Archive | manager::ManagerChange::Delete
                            ) && book.current.borrow().as_ref().is_some_and(|e| e.id() == id)
                                && book.detach()
                            {
                                book.window.set_visible(false);
                            }
                            book.refresh_tabs();
                        }
                    }),
                    popout: Box::new(move |id| {
                        if let Some(book) = open.upgrade() {
                            book.switch(Some(id));
                        }
                    }),
                    settings: Rc::new(move |config| {
                        let book = settings.upgrade().ok_or("Stickies is closing")?;
                        config
                            .save(&book.config_path)
                            .map_err(|err| err.to_string())?;
                        appearance::apply(&book.provider, &config);
                        book.config.replace(config);
                        if let Some(editor) = book.current.borrow().as_ref() {
                            editor.refresh_appearance();
                            editor.activity();
                        }
                        if let Some(manager) = book.manager.borrow().as_ref() {
                            manager.refresh_appearance();
                        }
                        book.refresh_tabs();
                        Ok(())
                    }),
                    reposition: Rc::new(|| Err("The Mac prototype stays on the right edge".into())),
                },
            );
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
            if search {
                manager.focus_search();
            }
        }
    }
}

fn main() -> glib::ExitCode {
    if !cfg!(target_os = "macos") {
        eprintln!("The AppKit edge prototype requires macOS.");
        return glib::ExitCode::FAILURE;
    }
    // Install our NSApplication before GTK opens the display on the main thread.
    #[cfg(target_os = "macos")]
    unsafe {
        stickies_prepare();
    }
    glib::set_application_name("Stickies Edge Prototype");
    let application = gtk::Application::builder()
        .application_id("dev.stickies.EdgePrototype")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    application.connect_activate(|application| {
        if application.windows().is_empty()
            && let Err(error) = setup(application)
        {
            eprintln!("Cannot start the edge prototype: {error}");
            application.quit();
        }
    });
    application.run()
}
