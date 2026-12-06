//! Session-only screen-share exclusion and hide/restore controls.
use crate::{Ui, app::NoteId, editor};
use gtk::{glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
};

pub(crate) const DETACHED_TITLE: &str = "Stickies · Note";
pub(crate) const PRIVATE_TITLE: &str = "Stickies · Note · Private";

pub(crate) fn detached_window_title(excluded: bool) -> &'static str {
    if excluded {
        PRIVATE_TITLE
    } else {
        DETACHED_TITLE
    }
}

#[derive(Default)]
pub(crate) struct Presentation {
    pub hidden: Cell<bool>,
    restore: RefCell<Vec<glib::WeakRef<gtk::Window>>>,
    pub errors: RefCell<Vec<String>>,
    excluded: RefCell<HashSet<NoteId>>,
}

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

#[derive(Default)]
pub(crate) struct NotePresentation {
    excluded: Cell<bool>,
    syncing: Cell<bool>,
    #[cfg(target_os = "windows")]
    failure_pending: Cell<bool>,
}

impl Ui {
    pub(crate) fn toggle_visibility(self: &Rc<Self>) {
        if self.presentation.hidden.get() {
            self.restore_visibility();
            return;
        }
        self.finish_reposition(false).ok();
        self.finish_edge_motion();
        self.edge.cancel_timers();
        self.presentation.hidden.set(true);
        let windows: Vec<_> = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|widget| widget.downcast::<gtk::Window>().ok())
            .filter(|window| window.is_visible())
            .collect();
        self.presentation.restore.replace(
            windows
                .iter()
                .filter(|window| **window != self.edge.window && **window != self.edge.strip_window)
                .map(|window| window.downgrade())
                .collect(),
        );
        // Unmapping Search emits closed. The hidden flag retains its query and state.
        self.edge.suspend_search_popup();
        for window in windows {
            window.set_visible(false);
        }
    }

    pub(crate) fn restore_visibility(self: &Rc<Self>) {
        if !self.presentation.hidden.replace(false) {
            return;
        }
        self.place_edge();
        self.update_visibility();
        if self.edge.state().is_searching() {
            self.queue_search_popup(false);
        }
        let docked = self.edge.docked.borrow().clone();
        if let Some(editor) = docked {
            editor.activity();
        }
        let windows = self.presentation.restore.take();
        let live: Vec<_> = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|widget| widget.downcast::<gtk::Window>().ok())
            .collect();
        for window in windows.into_iter().filter_map(|window| window.upgrade()) {
            if live.contains(&window) {
                let id = self
                    .separate
                    .borrow()
                    .iter()
                    .find(|(_, note)| note.window.upcast_ref::<gtk::Window>() == &window)
                    .map(|(id, _)| *id);
                if let Some(id) = id {
                    self.show_separate(id, false);
                } else {
                    window.set_visible(true);
                }
            }
        }
        let errors = self.presentation.errors.take();
        if !errors.is_empty() {
            self.error(&errors.join("\n"));
        }
    }

    pub(crate) fn show_separate(self: &Rc<Self>, id: NoteId, activate: bool) {
        let note = self
            .separate
            .borrow()
            .get(&id)
            .map(|note| (note.window.clone(), note.presentation.clone()));
        let Some((window, state)) = note else {
            return;
        };
        if self.presentation.hidden.get() {
            return;
        }
        window.set_title(Some(detached_window_title(state.excluded.get())));
        #[cfg(target_os = "windows")]
        {
            gtk::prelude::WidgetExt::realize(&window);
            if state.excluded.get()
                && let Err(error) = native::apply_capture(&window, true)
            {
                native::queue_failure(&window, &state, self, id, error);
                return;
            }
        }
        if activate {
            window.present();
        } else {
            window.set_visible(true);
        }
    }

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
            capture_state.excluded.set(enabled);
            ui.presentation.set_excluded(id, enabled);
            window.set_title(Some(detached_window_title(enabled)));
            #[cfg(target_os = "windows")]
            {
                window.set_visible(false);
                if let Err(error) = native::apply_capture(&window, enabled) {
                    if enabled {
                        native::queue_failure(&window, &capture_state, &ui, id, error);
                    } else {
                        ui.show_separate(id, true);
                        editor.message(&error);
                    }
                } else {
                    ui.show_separate(id, true);
                }
            }
        });

        #[cfg(target_os = "windows")]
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
        if self.presentation.hidden.get() {
            state.failure_pending.set(false);
            self.presentation.errors.borrow_mut().push(message);
            return;
        }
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
                    return;
                }
                if !ui.presentation.hidden.get() {
                    window.set_visible(true);
                }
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

#[cfg(test)]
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
