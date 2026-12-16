//! Session-only capture exclusion for detached Windows notes.
#[cfg(target_os = "windows")]
use crate::editor;
use crate::{Ui, app::NoteId};
#[cfg(target_os = "windows")]
use gtk::glib;
use gtk::prelude::*;
use std::rc::Rc;
#[cfg(target_os = "windows")]
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
};

#[cfg(target_os = "windows")]
pub(crate) const DETACHED_TITLE: &str = "Stickies · Note";
#[cfg(target_os = "windows")]
pub(crate) const PRIVATE_TITLE: &str = "Stickies · Note · Private";

#[cfg(target_os = "windows")]
pub(crate) fn detached_window_title(excluded: bool) -> &'static str {
    if excluded {
        PRIVATE_TITLE
    } else {
        DETACHED_TITLE
    }
}

#[cfg(target_os = "windows")]
#[derive(Default)]
pub(crate) struct Presentation {
    excluded: RefCell<HashSet<NoteId>>,
}

#[cfg(target_os = "windows")]
impl Presentation {
    pub(crate) fn forget_note(&self, id: NoteId) {
        self.excluded.borrow_mut().remove(&id);
    }

    pub(crate) fn is_excluded(&self, id: NoteId) -> bool {
        self.excluded.borrow().contains(&id)
    }

    pub(crate) fn set_excluded(&self, id: NoteId, excluded: bool) {
        if excluded {
            self.excluded.borrow_mut().insert(id);
        } else {
            self.excluded.borrow_mut().remove(&id);
        }
    }
}

#[cfg(target_os = "windows")]
#[derive(Default)]
pub(crate) struct NotePresentation {
    excluded: Cell<bool>,
    syncing: Cell<bool>,
    failure_pending: Cell<bool>,
}

impl Ui {
    pub(crate) fn show_separate(self: &Rc<Self>, id: NoteId) {
        let notes = self.separate.borrow();
        let Some(note) = notes.get(&id) else { return };
        let window = note.window.clone();
        #[cfg(target_os = "windows")]
        let state = note.presentation.clone();
        drop(notes);
        #[cfg(target_os = "windows")]
        {
            window.set_title(Some(detached_window_title(state.excluded.get())));
            gtk::prelude::WidgetExt::realize(&window);
            if state.failure_pending.get() {
                return;
            }
            if state.excluded.get()
                && let Err(error) = native::apply_capture(&window, true)
            {
                native::queue_failure(&window, &state, self, id, error);
                return;
            }
        }
        window.present();
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn bind_presentation(
        self: &Rc<Self>,
        id: NoteId,
        window: &gtk::ApplicationWindow,
        editor: &Rc<editor::Editor>,
    ) -> Rc<NotePresentation> {
        let state = Rc::new(NotePresentation::default());
        let initial = self.presentation.is_excluded(id);
        state.excluded.set(initial);
        window.set_title(Some(detached_window_title(initial)));

        let button = editor
            .controls
            .capture_exclusion
            .as_ref()
            .expect("detached capture control");
        state.syncing.set(true);
        button.set_active(initial);
        state.syncing.set(false);

        // Native text and emoji menus are created lazily. Route a failed
        // popup back to the same recovery dialog as the owning window.
        let failed = gtk::gio::SimpleAction::new("capture-failed", None);
        button
            .bind_property("active", &failed, "enabled")
            .sync_create()
            .build();
        let weak = Rc::downgrade(self);
        let weak_window = window.downgrade();
        let capture_state = state.clone();
        failed.connect_activate(move |_, _| {
            if let (Some(ui), Some(window)) = (weak.upgrade(), weak_window.upgrade()) {
                native::queue_failure(
                    &window,
                    &capture_state,
                    &ui,
                    id,
                    "Windows could not protect a menu for this note.".into(),
                );
            }
        });
        window.add_action(&failed);

        let weak = Rc::downgrade(self);
        let weak_window = window.downgrade();
        let weak_editor = Rc::downgrade(editor);
        let capture_state = state.clone();
        button.connect_toggled(move |button| {
            if capture_state.syncing.get() {
                return;
            }
            let (Some(ui), Some(window), Some(editor)) =
                (weak.upgrade(), weak_window.upgrade(), weak_editor.upgrade())
            else {
                return;
            };
            // Dismiss popovers before changing visibility or capture state so
            // open menus do not linger or leak into screen shares.
            editor.controls.dismiss();
            let enabled = button.is_active();
            if enabled {
                capture_state.excluded.set(true);
                ui.presentation.set_excluded(id, true);
                window.set_title(Some(PRIVATE_TITLE));
            }
            window.set_visible(false);
            if let Err(error) = native::apply_capture(&window, enabled) {
                if enabled {
                    native::queue_failure(&window, &capture_state, &ui, id, error);
                } else {
                    // Windows kept the note excluded. Restore the toggle so the
                    // window and its menus stay treated as excluded.
                    capture_state.syncing.set(true);
                    button.set_active(true);
                    capture_state.syncing.set(false);
                    ui.show_separate(id);
                    editor.message(&error);
                }
            } else {
                // The session request clears only once Windows accepted it.
                if !enabled {
                    capture_state.excluded.set(false);
                    ui.presentation.set_excluded(id, false);
                }
                ui.show_separate(id);
            }
        });

        {
            let weak = Rc::downgrade(self);
            let capture_state = state.clone();
            window.connect_realize(move |window| {
                let Some(ui) = weak.upgrade() else { return };
                if capture_state.excluded.get()
                    && let Err(error) = native::apply_capture(window, true)
                {
                    native::queue_failure(window, &capture_state, &ui, id, error);
                }
            });
        }

        state
    }

    #[cfg(target_os = "windows")]
    fn capture_failure(
        self: &Rc<Self>,
        id: NoteId,
        window: &gtk::ApplicationWindow,
        state: &Rc<NotePresentation>,
        message: String,
    ) {
        if !self
            .separate
            .borrow()
            .get(&id)
            .is_some_and(|note| note.window == *window)
        {
            state.failure_pending.set(false);
            return;
        }
        window.set_visible(false);
        let dialog = gtk::AlertDialog::builder()
            .message("The note is hidden because capture exclusion failed")
            .detail(message)
            .buttons(["Keep hidden", "Show without exclusion"])
            .cancel_button(0)
            .default_button(0)
            .build();
        let weak = Rc::downgrade(self);
        let weak_window = window.downgrade();
        let state = state.clone();
        let hold = self.application.hold();
        dialog.choose(
            None::<&gtk::Window>,
            None::<&gtk::gio::Cancellable>,
            move |choice| {
                let _hold = hold;
                state.failure_pending.set(false);
                let (Some(ui), Some(window)) = (weak.upgrade(), weak_window.upgrade()) else {
                    return;
                };
                if !ui
                    .separate
                    .borrow()
                    .get(&id)
                    .is_some_and(|note| note.window == window)
                {
                    return;
                }
                if choice != Ok(1) {
                    // Fail closed without leaving an invisible ghost window in self.separate.
                    // The session exclusion request remains set so reopening retries exclusion.
                    ui.close_separate(id);
                    // A failed save blocks the close and keeps the edits. Show
                    // the note again rather than leave it hidden with no way back.
                    if ui.separate.borrow().contains_key(&id) {
                        ui.show_separate(id);
                    }
                    return;
                }
                state.excluded.set(false);
                ui.presentation.set_excluded(id, false);
                window.set_title(Some(DETACHED_TITLE));
                let editor = ui
                    .separate
                    .borrow()
                    .get(&id)
                    .map(|note| note.editor.clone());
                if let Some(editor) = editor
                    && let Some(button) = editor.controls.capture_exclusion.as_ref()
                {
                    state.syncing.set(true);
                    button.set_active(false);
                    state.syncing.set(false);
                }
                if let Err(error) = native::apply_capture(&window, false) {
                    ui.error(&error);
                    ui.close_separate(id);
                    if ui.separate.borrow().contains_key(&id) {
                        ui.show_separate(id);
                    }
                    return;
                }
                window.set_visible(true);
            },
        );
    }
}

#[cfg(target_os = "windows")]
mod native {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    };

    pub(super) fn apply_capture(
        window: &gtk::ApplicationWindow,
        enabled: bool,
    ) -> Result<(), String> {
        let hwnd = crate::edge_surface::window_hwnd(window)
            .ok_or_else(|| "The note window is not ready".to_owned())?;
        let affinity = if enabled {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        unsafe {
            if SetWindowDisplayAffinity(hwnd, affinity) == 0 {
                return Err(format!(
                    "Windows rejected capture exclusion: {}",
                    std::io::Error::last_os_error()
                ));
            }
        }
        Ok(())
    }

    pub(super) fn queue_failure(
        window: &gtk::ApplicationWindow,
        state: &Rc<NotePresentation>,
        ui: &Rc<Ui>,
        id: NoteId,
        error: String,
    ) {
        if state.failure_pending.replace(true) {
            return;
        }
        window.set_visible(false);
        let weak_window = window.downgrade();
        let weak = Rc::downgrade(ui);
        let state = state.clone();
        glib::idle_add_local_once(move || {
            if let (Some(window), Some(ui)) = (weak_window.upgrade(), weak.upgrade()) {
                ui.capture_failure(id, &window, &state, error);
            } else {
                state.failure_pending.set(false);
            }
        });
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    #[test]
    fn presentation_exclusion_tracks_session_ids_and_forgets_reused_ids() {
        let presentation = Presentation::default();
        let id = NoteId::new(42);
        assert!(!presentation.is_excluded(id));
        presentation.set_excluded(id, true);
        assert!(presentation.is_excluded(id));
        presentation.forget_note(id);
        assert!(!presentation.is_excluded(id));
    }

    #[test]
    fn detached_titles_distinguish_private_notes() {
        assert_eq!(detached_window_title(false), DETACHED_TITLE);
        assert_eq!(detached_window_title(true), PRIVATE_TITLE);
        assert_ne!(DETACHED_TITLE, PRIVATE_TITLE);
    }
}
