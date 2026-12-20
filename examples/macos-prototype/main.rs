//! A disposable editor for checking AppKit hover and GTK focus together.
// The example uses one editor, so many of the shared collection APIs are unused.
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
#[path = "../../src/storage.rs"]
mod storage;
#[path = "../../src/text_editing.rs"]
mod text_editing;
#[path = "../../src/ui_assets.rs"]
mod ui_assets;

use gtk::{gio, glib, prelude::*};
use std::{cell::RefCell, path::Path, rc::Rc};

#[cfg(target_os = "macos")]
#[link(name = "Cocoa", kind = "framework")]
#[link(name = "objc")]
unsafe extern "C" {
    fn stickies_prepare();
    fn stickies_set_note(window: *mut gtk::ffi::GtkWindow);
}

fn setup(application: &gtk::Application) -> Result<(), Box<dyn std::error::Error>> {
    adw::init()?;
    // AppKit loads the fonts from the bundle. Leave the user's font cache alone.
    gio::resources_register_include!("stickies.gresource")?;
    let config = config::Config {
        inactivity_seconds: 0,
        ..Default::default()
    };
    let provider = gtk::CssProvider::new();
    appearance::apply(&provider, &config);
    gtk::style_context_add_provider_for_display(
        &gtk::gdk::Display::default().ok_or("No display")?,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let hit_area = gtk::CssProvider::new();
    hit_area.load_from_data(".inline-check { margin-right: 0; padding: 2px 4px; }");
    gtk::style_context_add_provider_for_display(
        &gtk::gdk::Display::default().ok_or("No display")?,
        &hit_area,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
    );

    let storage = Rc::new(storage::Storage::open(Path::new(":memory:"))?);
    let note = storage.create_note(
        "Scratch",
        "This note disappears when you quit.\n\n- [ ] Try editing here",
        app::NoteColor::Yellow,
    )?;
    let session = note_session::NoteSession::new(note, storage, || {});
    let editor = editor::Editor::new(session, Rc::new(RefCell::new(config)), true, || {});
    editor.keep.set_visible(false);
    editor.resize.set_visible(false);
    editor.controls.delete.set_visible(false);
    if let Some(popout) = &editor.separate {
        popout.set_visible(false);
    }

    let window = gtk::ApplicationWindow::builder()
        .application(application)
        .decorated(false)
        .resizable(false)
        .hide_on_close(true)
        .default_width(editor::WIDTH)
        .default_height(editor::HEIGHT)
        .child(&editor.root)
        .build();
    window.add_css_class("note-window");
    editor
        .title
        .bind_property("text", &window, "title")
        .sync_create()
        .build();
    let weak = window.downgrade();
    editor.close.add_css_class("prototype-close");
    editor.close.connect_clicked(move |_| {
        if let Some(window) = weak.upgrade() {
            window.close();
        }
    });
    let body = editor.body.clone();
    window.connect_map(move |_| {
        body.grab_focus();
    });
    let keys = gtk::EventControllerKey::new();
    let weak = Rc::downgrade(&editor);
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape
            && let Some(editor) = weak.upgrade()
        {
            editor.escape();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
    let quit = gio::SimpleAction::new("quit", None);
    let weak = application.downgrade();
    quit.connect_activate(move |_, _| {
        if let Some(application) = weak.upgrade() {
            application.quit();
        }
    });
    application.add_action(&quit);
    application.set_accels_for_action("app.quit", &["<Meta>q"]);

    // The native panel borrows this hidden GTK window until application shutdown.
    #[cfg(target_os = "macos")]
    unsafe {
        stickies_set_note(window.upcast_ref::<gtk::Window>().as_ptr());
    }
    application.connect_shutdown(move |_| {
        #[cfg(target_os = "macos")]
        unsafe {
            stickies_set_note(std::ptr::null_mut());
        }
        editor.stop();
        window.destroy();
    });
    Ok(())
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
