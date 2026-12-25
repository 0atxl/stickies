use crate::{
    app::{Note, NoteColor, NoteId},
    config::NoteStyle,
    edit_history::{EditState, Field, History},
    storage::{Storage, StorageError},
};
use gtk::{glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

/// One live note, shared by every editor displaying it.
pub struct NoteSession {
    pub title: gtk::EntryBuffer,
    pub body: gtk::TextBuffer,
    id: NoteId,
    color: Cell<NoteColor>,
    pinned: Cell<bool>,
    style: RefCell<NoteStyle>,
    storage: Rc<Storage>,
    dirty: Cell<bool>,
    draft: Cell<bool>,
    decorating: Cell<bool>,
    render_source: RefCell<Option<glib::SourceId>>,
    views: RefCell<Vec<glib::WeakRef<gtk::TextView>>>,
    title_views: RefCell<Vec<glib::WeakRef<gtk::Entry>>>,
    error: RefCell<Option<String>>,
    style_error: RefCell<Option<String>>,
    pin_error: RefCell<Option<String>>,
    save_source: RefCell<Option<glib::SourceId>>,
    listeners: RefCell<Vec<Weak<dyn Fn()>>>,
    on_saved: Rc<dyn Fn()>,
    history: RefCell<History>,
    edit_depth: Cell<usize>,
    mutation_depth: Cell<usize>,
    isolated: Cell<bool>,
    formatting_error: Option<String>,
    draft_error: Option<String>,
}

impl NoteSession {
    pub fn new(note: Note, storage: Rc<Storage>, on_saved: impl Fn() + 'static) -> Rc<Self> {
        let start = Instant::now();
        Self::new_with_clock(note, storage, on_saved, move || start.elapsed())
    }
    pub fn new_with_clock(
        note: Note,
        storage: Rc<Storage>,
        on_saved: impl Fn() + 'static,
        clock: impl Fn() -> Duration + 'static,
    ) -> Rc<Self> {
        let title = gtk::EntryBuffer::new(Some(note.title.as_str()));
        let body = gtk::TextBuffer::new(None::<&gtk::TextTagTable>);
        body.set_enable_undo(false);
        body.set_text(&note.body);
        let (style, error) = match storage.load_note_style(note.id) {
            Ok(style) => (style, None),
            Err(error) => (NoteStyle::default(), Some(error.to_string())),
        };
        let formatting_error = match storage.load_formatting(note.id) {
            Ok(spans) => {
                crate::text_editing::apply(&body, &spans);
                None
            }
            Err(error) => Some(format!("Could not load text formatting: {error}")),
        };
        let initial = EditState {
            title: note.title,
            body: note.body,
            spans: crate::text_editing::spans(&body),
            cursor: body.cursor_position(),
            selection: body.cursor_position(),
        };
        // A failed lookup keeps the note. Guessing a draft could delete a
        // published blank note when its last view closes.
        let (draft, draft_error) = match storage.is_draft(note.id) {
            Ok(draft) => (draft, None),
            Err(error) => (false, Some(format!("Could not load draft state: {error}"))),
        };
        let session = Rc::new(Self {
            title,
            body,
            id: note.id,
            color: Cell::new(note.color),
            pinned: Cell::new(note.pinned),
            style: RefCell::new(style),
            storage,
            dirty: Cell::new(false),
            draft: Cell::new(draft),
            decorating: Cell::new(false),
            render_source: RefCell::new(None),
            views: RefCell::new(Vec::new()),
            title_views: RefCell::new(Vec::new()),
            error: RefCell::new(None),
            style_error: RefCell::new(error),
            pin_error: RefCell::new(None),
            save_source: RefCell::new(None),
            listeners: RefCell::new(Vec::new()),
            on_saved: Rc::new(on_saved),
            history: RefCell::new(History::new(initial, clock)),
            edit_depth: Cell::new(0),
            mutation_depth: Cell::new(0),
            isolated: Cell::new(false),
            formatting_error,
            draft_error,
        });
        let weak = Rc::downgrade(&session);
        session.title.connect_text_notify(move |_| {
            if let Some(session) = weak.upgrade()
                && !session.decorating.get()
            {
                if session.isolated.get() {
                    session.queue_record();
                } else {
                    session.record_edit();
                }
                session.schedule_save();
            }
        });
        let weak = Rc::downgrade(&session);
        session.body.connect_changed(move |_| {
            if let Some(session) = weak.upgrade() {
                if session.decorating.get() {
                    return;
                }
                session.queue_record();
                session.schedule_save();
            }
        });
        for signal in ["insert-text", "delete-range"] {
            let weak = Rc::downgrade(&session);
            session.body.connect_local(signal, false, move |values| {
                if let Some(session) = weak.upgrade()
                    && !session.decorating.get()
                {
                    let start = values[1].get::<gtk::TextIter>().unwrap();
                    if signal == "delete-range" {
                        let end = values[2].get::<gtk::TextIter>().unwrap();
                        let removed = crate::checklist::text(&session.body, &start, &end);
                        if start.starts_line() && matches!(removed.as_str(), "- [ ] " | "- [x] ") {
                            session.isolate_next_edit();
                        }
                    }
                    let offset = crate::text_editing::offset(&session.body, &start);
                    session.note_change(Field::Body, offset);
                    session.mutation_depth.set(session.mutation_depth.get() + 1);
                }
                None
            });
            let weak = Rc::downgrade(&session);
            session.body.connect_local(signal, true, move |_| {
                if let Some(session) = weak.upgrade()
                    && !session.decorating.get()
                {
                    session.mutation_depth.set(session.mutation_depth.get() - 1);
                    session.record_edit();
                }
                None
            });
        }
        let weak = Rc::downgrade(&session);
        session.body.connect_begin_user_action(move |_| {
            if let Some(session) = weak.upgrade()
                && !session.decorating.get()
            {
                if session.edit_depth.get() == 0 && session.mutation_depth.get() == 0 {
                    session.move_cursor_past_checklist_marker();
                }
                session.edit_depth.set(session.edit_depth.get() + 1);
            }
        });
        let weak = Rc::downgrade(&session);
        session.body.connect_end_user_action(move |_| {
            if let Some(session) = weak.upgrade()
                && !session.decorating.get()
            {
                session.edit_depth.set(session.edit_depth.get() - 1);
                session.record_edit();
            }
        });
        let weak = Rc::downgrade(&session);
        session.body.connect_mark_set(move |buffer, _, mark| {
            if let Some(session) = weak.upgrade()
                && session.mutation_depth.get() == 0
                && session.edit_depth.get() == 0
                && (mark == &buffer.get_insert() || mark == &buffer.selection_bound())
            {
                session.break_typing();
            }
        });
        let weak = Rc::downgrade(&session);
        session.body.connect_paste_done(move |_, _| {
            if let Some(session) = weak.upgrade() {
                session.finish_isolated_edit();
            }
        });
        session.refresh_checklists();
        session.record_edit();
        session
    }

    fn queue_record(self: &Rc<Self>) {
        if self.render_source.borrow().is_none() {
            let weak = Rc::downgrade(self);
            let source = glib::idle_add_local_once(move || {
                if let Some(session) = weak.upgrade() {
                    session.render_source.borrow_mut().take();
                    session.refresh_checklists();
                    session.record_edit();
                    session.notify();
                }
            });
            self.render_source.replace(Some(source));
        }
    }

    fn edit_state(&self) -> EditState {
        EditState {
            title: self.title.text().to_string(),
            body: crate::checklist::text(
                &self.body,
                &self.body.start_iter(),
                &self.body.end_iter(),
            ),
            spans: crate::text_editing::spans(&self.body),
            cursor: crate::text_editing::offset(
                &self.body,
                &self.body.iter_at_mark(&self.body.get_insert()),
            ),
            selection: crate::text_editing::offset(
                &self.body,
                &self.body.iter_at_mark(&self.body.selection_bound()),
            ),
        }
    }
    fn record_edit(&self) {
        if self.decorating.get() || self.edit_depth.get() > 0 || self.mutation_depth.get() > 0 {
            return;
        }
        let state = self.edit_state();
        if self.history.borrow_mut().record(state, self.isolated.get()) {
            self.isolated.set(false);
        }
    }
    pub fn break_typing(&self) {
        if !self.decorating.get() {
            self.record_edit();
            self.history.borrow_mut().boundary();
        }
    }
    pub fn note_change(&self, field: Field, start: i32) {
        if !self.decorating.get() {
            self.history
                .borrow_mut()
                .note_change(field, start.max(0) as usize);
        }
    }
    pub fn isolate_next_edit(&self) {
        self.break_typing();
        self.isolated.set(true);
    }
    pub fn finish_isolated_edit(&self) {
        self.record_edit();
        self.isolated.set(false);
        self.history.borrow_mut().boundary();
    }
    pub fn edit_action<T>(&self, action: impl FnOnce() -> T) -> T {
        self.isolate_next_edit();
        self.edit_depth.set(self.edit_depth.get() + 1);
        let result = action();
        self.edit_depth.set(self.edit_depth.get() - 1);
        if self.edit_depth.get() == 0 {
            self.finish_isolated_edit();
        }
        result
    }
    pub fn can_undo(&self, redo: bool) -> bool {
        self.history.borrow().can_restore(redo)
    }

    pub fn undo(self: &Rc<Self>, redo: bool) {
        self.record_edit();
        let Some(restored) = self.history.borrow_mut().restore(redo) else {
            return;
        };
        let state = restored.state;
        self.decorating.set(true);
        self.title.set_text(&state.title);
        self.body.set_text(&state.body);
        crate::text_editing::apply(&self.body, &state.spans);
        self.decorating.set(false);
        self.refresh_checklists();
        let (cursor, selection) = if restored.field == Field::Body {
            (restored.cursor, restored.selection)
        } else {
            (state.cursor, state.selection)
        };
        self.body.select_range(
            &crate::text_editing::iter(&self.body, cursor),
            &crate::text_editing::iter(&self.body, selection),
        );
        if restored.field == Field::Title {
            for view in self.title_views.borrow().iter().filter_map(|v| v.upgrade()) {
                if view.buffer() == self.title {
                    view.set_position(restored.cursor);
                }
            }
        }
        self.schedule_save();
    }
    pub fn toggle_mark(self: &Rc<Self>, mark: crate::text_editing::Mark) {
        let Some((start, end)) = self.body.selection_bounds() else {
            return;
        };
        self.isolate_next_edit();
        let tag = mark.tag(&self.body);
        let all = crate::text_editing::selection_has_mark(&self.body, mark);
        if all {
            self.body.remove_tag(&tag, &start, &end);
        } else {
            self.body.apply_tag(&tag, &start, &end);
        }
        crate::text_editing::format_selection_prefixes(&self.body, &start, &end, mark, !all);
        self.finish_isolated_edit();
        self.schedule_save();
    }

    pub fn attach_view(self: &Rc<Self>, view: &gtk::TextView) {
        let mut views = self.views.borrow_mut();
        views.retain(|v| v.upgrade().is_some());
        if !views.iter().any(|v| v.upgrade().as_ref() == Some(view)) {
            views.push(view.downgrade());
        }
        drop(views);
        self.refresh_checklists();
    }
    pub fn attach_title(&self, view: &gtk::Entry) {
        let mut views = self.title_views.borrow_mut();
        views.retain(|v| v.upgrade().is_some());
        if !views.iter().any(|v| v.upgrade().as_ref() == Some(view)) {
            views.push(view.downgrade());
        }
    }

    fn is_blank(&self) -> bool {
        let (start, end) = self.body.bounds();
        self.title.text().trim().is_empty()
            && crate::checklist::text(&self.body, &start, &end)
                .trim()
                .is_empty()
    }

    /// Whether a view other than `view` still shows the shared body.
    pub fn has_other_view(&self, view: &gtk::TextView) -> bool {
        self.views
            .borrow()
            .iter()
            .filter_map(|v| v.upgrade())
            .any(|other| other != *view && other.buffer() == self.body)
    }

    // Release only this view. A draft remains editable in any other window.
    pub fn release_view(&self, view: &gtk::TextView) -> bool {
        if !self.flush() {
            return false;
        }
        let other_view = self.has_other_view(view);
        if self.draft.get() && !other_view {
            if self.is_blank() && self.storage.is_archived(self.id()).ok() == Some(false) {
                if let Err(error) = self.storage.delete_note(self.id()) {
                    self.error.replace(Some(format!(
                        "Could not remove the empty note. Retry closing it. {error}"
                    )));
                    self.notify();
                    return false;
                }
                // Refresh after the closing/switching view has released its selection.
                let changed = self.on_saved.clone();
                glib::idle_add_local_once(move || changed());
            }
            self.draft.set(false);
        }
        self.views
            .borrow_mut()
            .retain(|v| v.upgrade().is_some_and(|other| other != *view));
        true
    }

    fn move_cursor_past_checklist_marker(&self) {
        if self.body.has_selection() {
            return;
        }
        let mut cursor = self.body.iter_at_mark(&self.body.get_insert());
        if crate::checklist::checked(&cursor).is_some() {
            cursor.forward_char();
            self.body.place_cursor(&cursor);
        }
    }

    fn refresh_checklists(self: &Rc<Self>) {
        if self.decorating.replace(true) {
            return;
        }
        crate::checklist::normalize(&self.body);
        decorate_checklists(&self.body);
        for line in 0..self.body.line_count() {
            let Some(start) = self.body.iter_at_line(line) else {
                continue;
            };
            let Some(active) = crate::checklist::checked(&start) else {
                continue;
            };
            let anchor = start.child_anchor().unwrap();
            let views: Vec<_> = self
                .views
                .borrow()
                .iter()
                .filter_map(|v| v.upgrade())
                .filter(|v| v.buffer() == self.body)
                .collect();
            for view in views {
                let existing = anchor.widgets().into_iter().find(|w| {
                    w.ancestor(gtk::TextView::static_type()).as_ref() == Some(view.upcast_ref())
                });
                if let Some(button) = existing.and_then(|w| w.downcast::<gtk::CheckButton>().ok()) {
                    button.set_active(active);
                    continue;
                }
                let button = gtk::CheckButton::new();
                button.add_css_class("inline-check");
                button.set_focus_on_click(false);
                button.set_active(active);
                button.update_property(&[gtk::accessible::Property::Label("Checklist item")]);
                let weak = Rc::downgrade(self);
                let target = anchor.clone();
                button.connect_toggled(move |b| {
                    let Some(session) = weak.upgrade() else {
                        return;
                    };
                    if session.decorating.get() || target.is_deleted() {
                        return;
                    }
                    if b.is_active() {
                        crate::note_text::check_off(b, &target);
                    }
                    session.edit_action(|| {
                        crate::checklist::set_checked(
                            &session.body,
                            &session.body.iter_at_child_anchor(&target),
                            b.is_active(),
                        );
                        session.refresh_checklists();
                    });
                });
                view.add_child_at_anchor(&button, &anchor);
            }
        }
        self.move_cursor_past_checklist_marker();
        if let Some(view) = self
            .views
            .borrow()
            .iter()
            .filter_map(|v| v.upgrade())
            .find(|v| v.buffer() == self.body)
        {
            refresh_list_indents(&view);
        }
        self.decorating.set(false);
    }

    pub fn id(&self) -> NoteId {
        self.id
    }
    pub fn color(&self) -> NoteColor {
        self.color.get()
    }
    pub fn pinned(&self) -> bool {
        self.pinned.get()
    }
    pub fn style(&self) -> NoteStyle {
        self.style.borrow().clone()
    }
    pub fn error(&self) -> Option<String> {
        self.formatting_error.clone().or_else(|| {
            self.error
                .borrow()
                .clone()
                .or_else(|| self.style_error.borrow().clone())
                .or_else(|| self.pin_error.borrow().clone())
                .or_else(|| self.draft_error.clone())
        })
    }
    pub fn is_dirty(&self) -> bool {
        self.dirty.get()
    }

    /// Views retain the returned subscription; dead views are not kept alive.
    pub fn subscribe(&self, callback: impl Fn() + 'static) -> Rc<dyn Fn()> {
        let callback: Rc<dyn Fn()> = Rc::new(callback);
        self.listeners.borrow_mut().push(Rc::downgrade(&callback));
        callback
    }

    fn notify(&self) {
        let callbacks: Vec<_> = {
            let mut listeners = self.listeners.borrow_mut();
            listeners.retain(|listener| listener.strong_count() > 0);
            listeners.iter().filter_map(Weak::upgrade).collect()
        };
        for callback in callbacks {
            callback();
        }
    }

    pub fn set_style(&self, style: NoteStyle) {
        match self.storage.save_note_style(self.id(), &style) {
            Ok(()) => {
                self.style.replace(style);
                self.style_error.borrow_mut().take();
                (self.on_saved)();
            }
            Err(error) => {
                self.style_error
                    .replace(Some(format!("Could not save appearance: {error}")));
            }
        }
        self.notify();
    }

    pub fn set_pinned(&self, pinned: bool) -> Result<(), StorageError> {
        let result = self.storage.set_note_pinned(self.id(), pinned);
        match &result {
            Ok(()) => {
                self.pinned.set(pinned);
                self.pin_error.borrow_mut().take();
                (self.on_saved)();
            }
            Err(error) => {
                self.pin_error
                    .replace(Some(format!("Could not change pin: {error}")));
            }
        }
        self.notify();
        result
    }

    pub fn sync_pin(&self) {
        match self.storage.load_note(self.id()) {
            Ok(note) => {
                self.pinned.set(note.pinned);
                self.pin_error.borrow_mut().take();
            }
            Err(error) => {
                self.pin_error
                    .replace(Some(format!("Could not refresh pin: {error}")));
            }
        }
        self.notify();
    }

    pub fn set_color(self: &Rc<Self>, color: NoteColor) {
        self.color.set(color);
        self.schedule_save();
    }

    fn schedule_save(self: &Rc<Self>) {
        self.dirty.set(true);
        if let Some(source) = self.save_source.borrow_mut().take() {
            source.remove();
        }
        let weak = Rc::downgrade(self);
        self.save_source.replace(Some(glib::timeout_add_local_once(
            Duration::from_millis(750),
            move || {
                if let Some(session) = weak.upgrade() {
                    session.save_source.borrow_mut().take();
                    session.flush();
                }
            },
        )));
        self.notify();
    }

    pub fn flush(&self) -> bool {
        self.record_edit();
        if let Some(source) = self.save_source.borrow_mut().take() {
            source.remove();
        }
        if !self.dirty.get() {
            return true;
        }
        if self.formatting_error.is_some() {
            return false;
        }
        let (start, end) = self.body.bounds();
        let note = Note {
            id: self.id,
            title: self.title.text().to_string(),
            body: crate::checklist::text(&self.body, &start, &end),
            color: self.color.get(),
            pinned: self.pinned.get(),
        };
        match self
            .storage
            .update_formatted_note(&note, &crate::text_editing::spans(&self.body))
        {
            Ok(()) => {
                self.dirty.set(false);
                self.error.borrow_mut().take();
                if !self.is_blank() {
                    self.draft.set(false);
                }
                if !self.draft.get() {
                    (self.on_saved)();
                }
                self.notify();
                true
            }
            Err(error) => {
                self.error.replace(Some(format!(
                    "Could not save. Keep this note open and retry. {error}"
                )));
                self.notify();
                false
            }
        }
    }
}

impl Drop for NoteSession {
    fn drop(&mut self) {
        if let Some(source) = self.render_source.get_mut().take() {
            source.remove();
        }
        if let Some(source) = self.save_source.get_mut().take() {
            source.remove();
        }
    }
}

pub fn checklist_indent_px(size: crate::config::NoteTextSize) -> i32 {
    match size {
        crate::config::NoteTextSize::Small => 17,
        crate::config::NoteTextSize::Medium => 20,
        crate::config::NoteTextSize::Large => 22,
    }
}

pub fn hanging_list_prefix(line: &str) -> Option<&str> {
    if line.starts_with("- [ ] ") || line.starts_with("- [x] ") {
        return None;
    }
    if line.starts_with("- ") || line.starts_with("* ") {
        return Some(&line[..2]);
    }
    let dot = line.find(". ")?;
    let digits = &line[..dot];
    if !digits.is_empty()
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && digits.parse::<u32>().is_ok()
    {
        Some(&line[..dot + 2])
    } else {
        None
    }
}

pub fn refresh_list_indents(view: &gtk::TextView) {
    let buffer = view.buffer();
    let table = buffer.tag_table();
    let mut existing = Vec::new();
    table.foreach(|tag| {
        if tag
            .name()
            .is_some_and(|name| name.starts_with("list-indent-"))
        {
            existing.push(tag.clone());
        }
    });
    let (doc_start, doc_end) = buffer.bounds();
    for tag in existing {
        buffer.remove_tag(&tag, &doc_start, &doc_end);
    }
    for line in 0..buffer.line_count() {
        let Some(start) = buffer.iter_at_line(line) else {
            continue;
        };
        if crate::checklist::checked(&start).is_some() {
            continue;
        }
        let mut end = start;
        end.forward_to_line_end();
        let text = buffer.text(&start, &end, false);
        let Some(prefix) = hanging_list_prefix(text.as_str()) else {
            continue;
        };
        let width = view.create_pango_layout(Some(prefix)).pixel_size().0;
        if width <= 0 {
            continue;
        }
        let name = format!("list-indent-{width}");
        let tag = table.lookup(&name).unwrap_or_else(|| {
            let tag = gtk::TextTag::builder().name(&name).indent(-width).build();
            table.add(&tag);
            tag
        });
        buffer.apply_tag(&tag, &start, &end);
    }
}

pub fn bind_checklist_gutter(view: &gtk::TextView) {
    let click = gtk::GestureClick::new();
    click.set_button(1);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = view.downgrade();
    click.connect_pressed(move |gesture, _, x, y| {
        let Some(view) = weak.upgrade() else {
            return;
        };
        if !view.is_editable() {
            return;
        }
        let (bx, by) = view.window_to_buffer_coords(
            gtk::TextWindowType::Widget,
            x.round() as i32,
            y.round() as i32,
        );
        let buffer = view.buffer();
        let min_half = crate::edge_surface::scale_px(11);
        let fallback_end = view.left_margin() + crate::edge_surface::scale_px(22);
        let mut best: Option<(i32, gtk::CheckButton)> = None;
        for line in 0..buffer.line_count() {
            let Some(start) = buffer.iter_at_line(line) else {
                continue;
            };
            if crate::checklist::checked(&start).is_none() {
                continue;
            }
            let Some(anchor) = start.child_anchor() else {
                continue;
            };
            let (line_y, line_h) = view.line_yrange(&start);
            let mid_y = line_y + line_h / 2;
            let half = (line_h / 2).max(min_half);
            let distance = (by - mid_y).abs();
            if distance > half {
                continue;
            }
            let mut after = start;
            after.forward_char();
            let after_x = view.iter_location(&after).x();
            let gutter_end = if after_x > 0 { after_x } else { fallback_end };
            if bx >= gutter_end {
                continue;
            }
            let Some(button) = anchor.widgets().into_iter().find_map(|w| {
                (w.ancestor(gtk::TextView::static_type()).as_ref() == Some(view.upcast_ref()))
                    .then(|| w.downcast::<gtk::CheckButton>().ok())
                    .flatten()
            }) else {
                continue;
            };
            if best.as_ref().is_none_or(|(prev, _)| distance < *prev) {
                best = Some((distance, button));
            }
        }
        if let Some((_, button)) = best {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            button.set_active(!button.is_active());
        }
    });
    view.add_controller(click);
}

pub fn set_checklist_indent(buffer: &gtk::TextBuffer, size: crate::config::NoteTextSize) {
    let indent = -crate::edge_surface::scale_px(checklist_indent_px(size));
    if let Some(tag) = buffer.tag_table().lookup("check-item") {
        tag.set_indent(indent);
    } else {
        let tag = gtk::TextTag::builder()
            .name("check-item")
            .indent(indent)
            .build();
        buffer.tag_table().add(&tag);
    }
}

pub fn decorate_checklists(buffer: &gtk::TextBuffer) {
    let tag = buffer.tag_table().lookup("completed").unwrap_or_else(|| {
        let tag = gtk::TextTag::builder().name("completed").build();
        buffer.tag_table().add(&tag);
        tag
    });
    // A hanging indent lines up wrapped text after the checkbox and its gap.
    let item = buffer.tag_table().lookup("check-item").unwrap_or_else(|| {
        let tag = gtk::TextTag::builder()
            .name("check-item")
            .indent(-crate::edge_surface::scale_px(checklist_indent_px(
                crate::config::NoteTextSize::Medium,
            )))
            .build();
        buffer.tag_table().add(&tag);
        tag
    });
    let (start, end) = buffer.bounds();
    buffer.remove_tag(&tag, &start, &end);
    buffer.remove_tag(&item, &start, &end);
    for line in 0..buffer.line_count() {
        if let Some(mut start) = buffer.iter_at_line(line)
            && let Some(checked) = crate::checklist::checked(&start)
        {
            let mut end = start;
            end.forward_to_line_end();
            buffer.apply_tag(&item, &start, &end);
            if checked {
                start.forward_char();
                buffer.apply_tag(&tag, &start, &end);
            }
        }
    }
}

/// Completion color is shared with the text view's font-scaled strike decoration.
pub fn style_checklists(buffer: &gtk::TextBuffer, config: &crate::config::Config) {
    let Some(tag) = buffer.tag_table().lookup("completed") else {
        return;
    };
    let color = if config.theme == crate::config::Theme::Minimal && crate::appearance::dark(config)
    {
        gtk::gdk::RGBA::new(0.72, 0.73, 0.74, 1.)
    } else if config.theme == crate::config::Theme::Playful {
        gtk::gdk::RGBA::new(0.36, 0.42, 0.38, 1.)
    } else {
        gtk::gdk::RGBA::new(0.37, 0.35, 0.32, 1.)
    };
    tag.set_foreground_rgba(Some(&color));
}

pub fn readonly_checklists(view: &gtk::TextView) {
    let buffer = view.buffer();
    crate::checklist::normalize(&buffer);
    for line in 0..buffer.line_count() {
        let Some(start) = buffer.iter_at_line(line) else {
            continue;
        };
        let Some(active) = crate::checklist::checked(&start) else {
            continue;
        };
        let anchor = start.child_anchor().unwrap();
        let check = gtk::CheckButton::new();
        check.add_css_class("inline-check");
        check.set_active(active);
        check.set_can_target(false);
        check.set_focusable(false);
        check.update_property(&[gtk::accessible::Property::Label("Checklist item")]);
        view.add_child_at_anchor(&check, &anchor);
    }
    decorate_checklists(&buffer);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hanging_list_prefix_matches_bullets_and_numbers_only() {
        assert_eq!(hanging_list_prefix("- item"), Some("- "));
        assert_eq!(hanging_list_prefix("* star"), Some("* "));
        assert_eq!(hanging_list_prefix("1. one"), Some("1. "));
        assert_eq!(hanging_list_prefix("12. twelve"), Some("12. "));
        assert_eq!(hanging_list_prefix("- [ ] check"), None);
        assert_eq!(hanging_list_prefix("- [x] done"), None);
        assert_eq!(hanging_list_prefix("Version 2.1"), None);
        assert_eq!(hanging_list_prefix("-2. negative"), None);
        assert_eq!(hanging_list_prefix("plain"), None);
    }

    #[test]
    #[ignore = "requires a GTK display; uses a disposable database"]
    fn checklist_pointer_mapping_after_edits() {
        use glib::translate::{ToGlibPtr, ToGlibPtrMut};

        gtk::init().unwrap();
        crate::ui_assets::register().unwrap();
        let config = crate::config::Config {
            theme: crate::config::Theme::Playful,
            ..Default::default()
        };
        let provider = gtk::CssProvider::new();
        crate::appearance::apply(&provider, &config);
        gtk::style_context_add_provider_for_display(
            &gtk::gdk::Display::default().unwrap(),
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        let root =
            std::env::temp_dir().join(format!("stickies-checklist-hit-{}", std::process::id()));
        let storage = Rc::new(Storage::open(&root.join("notes.db")).unwrap());
        let note = storage
            .create_note("Checklist", "", NoteColor::Yellow)
            .unwrap();
        let session = NoteSession::new(note, storage, || {});
        let editor =
            crate::editor::Editor::new(session.clone(), Rc::new(RefCell::new(config)), true, || {});
        let window = gtk::Window::new();
        window.set_default_size(320, 376);
        window.set_child(Some(&editor.root));
        window.present();
        let settle = || {
            let until = Instant::now() + Duration::from_millis(150);
            while Instant::now() < until {
                while glib::MainContext::default().iteration(false) {}
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        settle();
        editor.body.grab_focus();
        for ch in "- [ ] a checklist with enough words to wrap and end near the right side".chars()
        {
            session.body.begin_user_action();
            editor.body.emit_insert_at_cursor(&ch.to_string());
            session.body.end_user_action();
            while glib::MainContext::default().iteration(false) {}
        }
        let second = crate::editor::Editor::new(
            session.clone(),
            Rc::new(RefCell::new(crate::config::Config::default())),
            false,
            || {},
        );
        assert_eq!(editor.body.buffer(), second.body.buffer());
        let text = || {
            crate::checklist::text(
                &session.body,
                &session.body.start_iter(),
                &session.body.end_iter(),
            )
        };
        let initial = "- [ ] a checklist with enough words to wrap and end near the right side";
        assert_eq!(text(), initial);
        for (stage, label) in ["wrapped ASCII", "Unicode", "completed", "selection"]
            .into_iter()
            .enumerate()
        {
            if stage == 1 {
                session.body.place_cursor(&session.body.end_iter());
                editor.body.emit_insert_at_cursor(" café 日本語");
            } else if stage == 2 {
                let anchor = session.body.start_iter().child_anchor().unwrap();
                let check = anchor.widgets()[0]
                    .clone()
                    .downcast::<gtk::CheckButton>()
                    .unwrap();
                check.set_active(true);
            }
            settle();
            let expected = if stage == 0 {
                initial.to_string()
            } else {
                format!(
                    "{} café 日本語",
                    initial.replacen("[ ]", if stage >= 2 { "[x]" } else { "[ ]" }, 1)
                )
            };
            assert_eq!(text(), expected, "{label}: buffer text");
            assert_eq!(
                session
                    .body
                    .text(&session.body.start_iter(), &session.body.end_iter(), true),
                &expected[6..],
                "{label}: GTK contains item text, without marker characters"
            );
            let mut scan = session.body.start_iter();
            while !scan.is_end() {
                assert!(!scan.tags().iter().any(|tag| tag.is_invisible()));
                scan.forward_char();
            }
            let anchor = session.body.start_iter().child_anchor().unwrap();
            for view in [&editor.body, &second.body] {
                let check = anchor
                    .widgets()
                    .into_iter()
                    .find(|widget| {
                        widget.ancestor(gtk::TextView::static_type()).as_ref()
                            == Some(view.upcast_ref())
                    })
                    .unwrap()
                    .downcast::<gtk::CheckButton>()
                    .unwrap();
                assert_eq!(check.is_active(), stage >= 2, "{label}: shared checkbox");
            }
            let visible = editor.body.visible_rect();
            assert!(visible.width() > 100 && visible.height() > 50);
            // Prove that the fixture exercises soft wrapping.
            assert!(
                editor
                    .body
                    .cursor_locations(Some(&session.body.end_iter()))
                    .0
                    .y()
                    > editor
                        .body
                        .cursor_locations(Some(&session.body.start_iter()))
                        .0
                        .y(),
                "{label}: checklist wraps"
            );
            for y in visible.y()..visible.y() + visible.height() {
                for x in [
                    visible.x(),
                    visible.x() + visible.width() / 2,
                    visible.x() + visible.width() - 1,
                ] {
                    // An interior caret splits GTK's text segments. Without it,
                    // an invalid visible-byte index can escape this regression.
                    let interior = session.body.iter_at_offset(20);
                    if stage == 3 {
                        session
                            .body
                            .select_range(&interior, &session.body.end_iter());
                    } else {
                        session.body.place_cursor(&interior);
                    }
                    if let Some((at, _)) = editor.body.iter_at_position(x, y) {
                        assert!(at.offset() <= session.body.char_count());
                    }
                }
            }
            // The safe wrapper discards the returned iterator outside text.
            // Inspect the C out-parameter to verify below-paragraph mapping too.
            for x in [visible.x(), visible.x() + visible.width() - 1] {
                let mut at = session.body.start_iter();
                let mut trailing = -1;
                let inside = unsafe {
                    gtk::ffi::gtk_text_view_get_iter_at_position(
                        editor.body.to_glib_none().0,
                        at.to_glib_none_mut().0,
                        &mut trailing,
                        x,
                        visible.y() + visible.height() + 100,
                    )
                };
                assert_eq!(inside, 0, "{label}: below paragraph");
                assert_eq!(at.offset(), session.body.char_count(), "{label}: line end");
                assert_eq!(trailing, 0, "{label}: trailing");
            }
            eprintln!(
                "PASS {label}: text, shared checkboxes, pointer grid, below-paragraph end/trailing"
            );
        }
        session.body.place_cursor(&session.body.end_iter());
        session.edit_action(|| editor.body.emit_insert_at_cursor("!"));
        assert!(
            crate::checklist::text(
                &session.body,
                &session.body.start_iter(),
                &session.body.end_iter()
            )
            .ends_with('!')
        );
        eprintln!("PASS edit: appended !");
        session.undo(false);
        assert!(
            !crate::checklist::text(
                &session.body,
                &session.body.start_iter(),
                &session.body.end_iter()
            )
            .ends_with('!')
        );
        eprintln!("PASS undo: removed !");
        session.undo(true);
        assert!(text().ends_with('!'), "redo restored !");
        assert!(session.flush());
        assert_eq!(
            session.storage.load_note(session.id()).unwrap().body,
            format!("{} café 日本語!", initial.replacen("[ ]", "[x]", 1)),
            "saved checklist preserves completion and Unicode without anchors"
        );
        eprintln!(
            "PASS redo/save: restored !, flush succeeded, exact completed Unicode body persisted"
        );
        window.destroy();
        drop(second);
        drop(editor);
        drop(session);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "requires a GTK display; uses a disposable database and clipboard"]
    fn checklist_anchors_preserve_editing_clipboard_and_saved_format() {
        use crate::text_editing::{Mark, Span, iter, spans};

        gtk::init().unwrap();
        let root =
            std::env::temp_dir().join(format!("stickies-anchor-repair-{}", std::process::id()));
        let storage = Rc::new(Storage::open(&root.join("notes.db")).unwrap());
        let original = "- [ ] café 日本語 👩🏽‍💻\n- [x] Second\nPlain";
        let note = storage
            .create_note("Anchors", original, NoteColor::Yellow)
            .unwrap();
        // Also preserve legacy formatting whose boundaries fall inside markers.
        let formatting = vec![
            Span {
                start: 0,
                end: 10,
                mark: Mark::Bold,
            },
            Span {
                start: 2,
                end: 4,
                mark: Mark::Italic,
            },
            Span {
                start: 6,
                end: 10,
                mark: Mark::Underline,
            },
        ];
        storage.update_formatted_note(&note, &formatting).unwrap();
        let session = NoteSession::new(note, storage.clone(), || {});
        let view = crate::note_text::view(Some(&session.body));
        crate::editor::connect_checklist_backspace(&view);
        session.attach_view(&view);
        let weak = Rc::downgrade(&session);
        crate::text_editing::bind_history(&view, move || weak.upgrade());
        let second = crate::note_text::view(Some(&session.body));
        session.attach_view(&second);
        let text = || {
            crate::checklist::text(
                &session.body,
                &session.body.start_iter(),
                &session.body.end_iter(),
            )
        };
        let settle = || {
            while glib::MainContext::default().iteration(false) {}
        };
        let window = gtk::Window::new();
        window.set_default_size(320, 376);
        window.set_child(Some(&view));
        window.present();
        settle();
        assert_eq!(text(), original);
        assert_eq!(spans(&session.body), formatting);
        assert_eq!(
            session
                .body
                .text(&session.body.start_iter(), &session.body.end_iter(), true),
            "café 日本語 👩🏽‍💻\nSecond\nPlain"
        );
        assert!(session.body.tag_table().lookup("check-marker").is_none());
        assert_eq!(iter(&session.body, 6).offset(), 1);
        for offset in [0, 6, 10, original.chars().count() as i32] {
            assert_eq!(
                crate::text_editing::offset(&session.body, &iter(&session.body, offset)),
                offset
            );
        }
        session
            .body
            .select_range(&iter(&session.body, 6), &iter(&session.body, 10));
        let selection = session.body.selection_bounds().unwrap();
        let anchor = session.body.start_iter().child_anchor().unwrap();
        let checks: Vec<_> = anchor
            .widgets()
            .into_iter()
            .map(|w| w.downcast::<gtk::CheckButton>().unwrap())
            .collect();
        assert_eq!(checks.len(), 2);
        checks[0].set_active(true);
        assert!(checks.iter().all(|check| check.is_active()));
        assert_eq!(session.body.selection_bounds().unwrap(), selection);
        assert_eq!(spans(&session.body), formatting);
        session.undo(false);
        assert_eq!(text(), original);
        assert_eq!(spans(&session.body), formatting);
        session.undo(true);
        assert!(text().starts_with("- [x] café"));
        session.undo(false);

        // Preserve GTK's keyboard anchor copy/cut range without a selection.
        session.body.place_cursor(&session.body.end_iter());
        let keyboard_anchor =
            session
                .body
                .create_mark(Some("anchor"), &session.body.start_iter(), true);
        view.emit_by_name::<()>("copy-clipboard", &[]);
        assert_eq!(
            glib::MainContext::default()
                .block_on(view.clipboard().read_text_future())
                .unwrap()
                .unwrap(),
            original
        );
        view.emit_by_name::<()>("cut-clipboard", &[]);
        assert_eq!(text(), "");
        session.body.delete_mark(&keyboard_anchor);
        session.undo(false);
        assert_eq!(text(), original);
        assert_eq!(spans(&session.body), formatting);

        // Copy and cut carry canonical plain text, including selected anchors.
        session
            .body
            .select_range(&session.body.start_iter(), &session.body.end_iter());
        view.emit_by_name::<()>("copy-clipboard", &[]);
        let copied = glib::MainContext::default()
            .block_on(view.clipboard().read_text_future())
            .unwrap()
            .unwrap();
        assert_eq!(copied, original);
        view.emit_by_name::<()>("cut-clipboard", &[]);
        assert_eq!(text(), "");
        session.undo(false);
        assert_eq!(text(), original);
        assert_eq!(spans(&session.body), formatting);
        // Same-session paste retains formatting as GTK did before the repair.
        session.body.place_cursor(&session.body.end_iter());
        session.edit_action(|| view.emit_insert_at_cursor("\n"));
        view.emit_by_name::<()>("paste-clipboard", &[]);
        let expected = format!("{original}\n{original}");
        let until = Instant::now() + Duration::from_secs(2);
        while text() != expected && Instant::now() < until {
            settle();
            std::thread::sleep(Duration::from_millis(1));
        }
        settle();
        assert_eq!(text(), expected);
        let shift = original.chars().count() as i32 + 1;
        let mut duplicated = formatting.clone();
        duplicated.extend(formatting.iter().map(|span| Span {
            start: span.start + shift,
            end: span.end + shift,
            mark: span.mark,
        }));
        duplicated.sort_by_key(|span| (span.mark as u8, span.start));
        assert_eq!(spans(&session.body), duplicated);
        session.undo(false);
        session.undo(false);
        assert_eq!(text(), original);
        assert_eq!(spans(&session.body), formatting);
        session.body.place_cursor(&session.body.end_iter());
        view.clipboard()
            .set_text("\n- [ ] Pasted café 日本語\n- [x] Done");
        view.emit_by_name::<()>("paste-clipboard", &[]);
        let until = Instant::now() + Duration::from_secs(2);
        while !text().ends_with("- [x] Done") && Instant::now() < until {
            settle();
            std::thread::sleep(Duration::from_millis(1));
        }
        settle();
        assert_eq!(
            text(),
            format!("{original}\n- [ ] Pasted café 日本語\n- [x] Done")
        );
        assert!(
            session
                .body
                .iter_at_line(3)
                .unwrap()
                .child_anchor()
                .is_some()
        );
        assert_eq!(
            crate::checklist::checked(&session.body.iter_at_line(4).unwrap()),
            Some(true)
        );
        session.undo(false);
        assert_eq!(text(), original);
        assert_eq!(spans(&session.body), formatting);

        // Removing a newline turns the joined checkbox into ordinary marker text.
        let mut line = session.body.iter_at_line(1).unwrap();
        let mut before = line;
        before.backward_char();
        session.edit_action(|| session.body.delete(&mut before, &mut line));
        settle();
        assert_eq!(text(), original.replacen('\n', "", 1));
        assert!(
            session
                .body
                .text(&session.body.start_iter(), &session.body.end_iter(), true)
                .contains("- [x] Second")
        );
        session.undo(false);
        assert_eq!(text(), original);
        assert_eq!(spans(&session.body), formatting);

        // A bullet replaces the full checkbox. Formatting on the item survives.
        // Undo must also recover formatting inside the old marker.
        session.body.place_cursor(&iter(&session.body, 6));
        session.edit_action(|| crate::editor::toggle_line(&view, "- "));
        settle();
        assert_eq!(text(), original.replacen("- [ ] ", "- ", 1));
        let converted = spans(&session.body);
        assert!(!converted.iter().any(|span| span.mark == Mark::Italic));
        assert!(converted.contains(&Span {
            start: 2,
            end: 6,
            mark: Mark::Underline
        }));
        session.undo(false);
        assert_eq!(text(), original);
        assert_eq!(spans(&session.body), formatting);

        // Footer removal and Backspace remove the checkbox, preserving item text.
        session.body.place_cursor(&iter(&session.body, 6));
        session.edit_action(|| crate::editor::toggle_checklist(&view));
        settle();
        assert_eq!(text(), original.replacen("- [ ] ", "", 1));
        session.undo(false);
        session.body.place_cursor(&iter(&session.body, 6));
        view.emit_backspace();
        settle();
        assert_eq!(text(), original.replacen("- [ ] ", "", 1));
        session.undo(false);
        assert_eq!(text(), original);

        // A completed item's continuation is unchecked; an empty item exits.
        session.body.place_cursor(&session.body.end_iter());
        session.edit_action(|| view.emit_insert_at_cursor("\n- [x] Continue"));
        settle();
        session.body.place_cursor(&session.body.end_iter());
        assert!(session.edit_action(|| crate::editor::continue_list(&view)));
        settle();
        assert!(text().ends_with("- [x] Continue\n- [ ] "));
        assert!(session.edit_action(|| crate::editor::continue_list(&view)));
        settle();
        assert!(text().ends_with("- [x] Continue\n"));
        for _ in 0..3 {
            session.undo(false);
        }
        assert_eq!(text(), original);
        assert_eq!(spans(&session.body), formatting);
        assert!(session.flush());
        let saved = storage.load_note(session.id()).unwrap();
        assert_eq!(saved.body, original);
        assert_eq!(storage.load_formatting(session.id()).unwrap(), formatting);
        let reopened = NoteSession::new(saved, storage.clone(), || {});
        assert_eq!(
            crate::checklist::text(
                &reopened.body,
                &reopened.body.start_iter(),
                &reopened.body.end_iter()
            ),
            original
        );
        assert_eq!(spans(&reopened.body), formatting);

        // Archived snapshots use the same anchor representation and formatting.
        let archived = crate::note_text::view(None);
        archived.buffer().set_text(original);
        crate::text_editing::apply(&archived.buffer(), &formatting);
        readonly_checklists(&archived);
        archived.set_editable(false);
        let buffer = archived.buffer();
        assert_eq!(
            crate::checklist::text(&buffer, &buffer.start_iter(), &buffer.end_iter()),
            original
        );
        assert_eq!(spans(&buffer), formatting);
        assert!(buffer.tag_table().lookup("check-marker").is_none());
        for line in 0..2 {
            let check = buffer
                .iter_at_line(line)
                .unwrap()
                .child_anchor()
                .unwrap()
                .widgets()[0]
                .clone()
                .downcast::<gtk::CheckButton>()
                .unwrap();
            assert_eq!(check.is_active(), line == 1);
            assert!(!check.can_target() && !check.is_focusable());
        }
        crate::text_editing::copy_text(&archived);
        assert_eq!(
            glib::MainContext::default()
                .block_on(archived.clipboard().read_text_future())
                .unwrap()
                .unwrap(),
            original
        );
        // Cutting the read-only preview copies the selection without deleting it.
        let item = crate::text_editing::iter(&buffer, 6);
        buffer.select_range(&buffer.start_iter(), &item);
        archived.emit_by_name::<()>("cut-clipboard", &[]);
        assert_eq!(
            glib::MainContext::default()
                .block_on(archived.clipboard().read_text_future())
                .unwrap()
                .unwrap(),
            "- [ ] "
        );
        assert_eq!(
            crate::checklist::text(&buffer, &buffer.start_iter(), &buffer.end_iter()),
            original
        );
        window.destroy();
        drop(archived);
        drop(reopened);
        drop(second);
        drop(view);
        drop(session);
        drop(storage);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "requires a GTK display; uses a disposable database"]
    fn typing_groups_follow_gtk_actions_in_title_and_body() {
        gtk::init().unwrap();
        let root = std::env::temp_dir().join(format!("stickies-grouping-{}", std::process::id()));
        let storage = Rc::new(Storage::open(&root.join("notes.db")).unwrap());
        let note = storage.create_note("", "", NoteColor::Yellow).unwrap();
        let time = Rc::new(Cell::new(Duration::ZERO));
        let clock = time.clone();
        let session =
            NoteSession::new_with_clock(note, storage.clone(), || {}, move || clock.get());
        let body = crate::note_text::view(Some(&session.body));
        crate::editor::connect_checklist_backspace(&body);
        let title = gtk::Entry::with_buffer(&session.title);
        session.attach_view(&body);
        session.attach_title(&title);
        let weak = Rc::downgrade(&session);
        crate::text_editing::bind_history(&body, move || weak.upgrade());
        let weak = Rc::downgrade(&session);
        crate::text_editing::bind_title_history(&title, move || weak.upgrade());
        let layout = gtk::Box::new(gtk::Orientation::Vertical, 0);
        layout.append(&title);
        layout.append(&body);
        let window = gtk::Window::new();
        window.set_child(Some(&layout));
        window.present();
        let wait = |done: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(2);
            while !done() && Instant::now() < deadline {
                while glib::MainContext::default().iteration(false) {}
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(done());
        };
        wait(&|| window.is_mapped());
        body.grab_focus();
        let text = || {
            crate::checklist::text(
                &session.body,
                &session.body.start_iter(),
                &session.body.end_iter(),
            )
        };
        let type_body = |input: &str| {
            for c in input.chars() {
                time.set(time.get() + Duration::from_millis(20));
                body.emit_insert_at_cursor(&c.to_string());
            }
        };
        type_body("hello world");
        session.undo(false);
        assert_eq!(text(), "");
        session.undo(true);
        assert_eq!(text(), "hello world");
        assert_eq!(session.body.cursor_position(), 11);
        time.set(time.get() + Duration::from_millis(1200));
        type_body("!");
        session.undo(false);
        assert_eq!(text(), "hello world");
        session.undo(true);
        type_body("\nnext");
        session.undo(false);
        assert_eq!(text(), "hello world!\n");
        session.undo(false);
        assert_eq!(text(), "hello world!");
        session.undo(true);
        session.undo(true);
        for _ in 0..3 {
            body.emit_backspace();
        }
        assert_eq!(text(), "hello world!\nn");
        session.undo(false);
        assert_eq!(text(), "hello world!\nnext");
        body.clipboard().set_text(" PASTE");
        body.emit_by_name::<()>("paste-clipboard", &[]);
        wait(&|| text().ends_with(" PASTE"));
        session.undo(false);
        assert_eq!(text(), "hello world!\nnext");
        type_body("z");
        session.undo(true);
        assert_eq!(
            text(),
            "hello world!\nnextz",
            "new typing must discard paste redo"
        );
        session.body.select_range(
            &session.body.start_iter(),
            &crate::text_editing::iter(&session.body, 5),
        );
        body.emit_by_name::<()>("cut-clipboard", &[]);
        assert_eq!(text(), " world!\nnextz");
        session.undo(false);
        assert_eq!(text(), "hello world!\nnextz");
        session.body.select_range(
            &session.body.start_iter(),
            &crate::text_editing::iter(&session.body, 5),
        );
        session.toggle_mark(crate::text_editing::Mark::Bold);
        assert_eq!(crate::text_editing::spans(&session.body).len(), 1);
        session.undo(false);
        assert_eq!(text(), "hello world!\nnextz");
        assert!(crate::text_editing::spans(&session.body).is_empty());
        session.undo(true);
        assert_eq!(crate::text_editing::spans(&session.body)[0].end, 5);
        title.grab_focus();
        let entry = title.delegate().unwrap().downcast::<gtk::Text>().unwrap();
        for c in "café 東京".chars() {
            entry.emit_insert_at_cursor(c.to_string());
        }
        let keys = title
            .observe_controllers()
            .iter::<glib::Object>()
            .flatten()
            .filter_map(|c| c.downcast::<gtk::EventControllerKey>().ok())
            .find(|c| c.propagation_phase() == gtk::PropagationPhase::Capture)
            .unwrap();
        assert!(keys.emit_by_name::<bool>(
            "key-pressed",
            &[
                &gtk::gdk::Key::z,
                &0u32,
                &gtk::gdk::ModifierType::CONTROL_MASK
            ]
        ));
        assert_eq!(title.text(), "");
        assert_eq!(title.position(), 0);
        assert!(keys.emit_by_name::<bool>(
            "key-pressed",
            &[
                &gtk::gdk::Key::y,
                &0u32,
                &gtk::gdk::ModifierType::CONTROL_MASK
            ]
        ));
        assert_eq!(title.text(), "café 東京");
        assert_eq!(title.position(), 7);
        entry.emit_insert_at_cursor("a");
        entry.emit_move_cursor(gtk::MovementStep::LogicalPositions, -1, false);
        entry.emit_move_cursor(gtk::MovementStep::LogicalPositions, 1, false);
        entry.emit_insert_at_cursor("b");
        session.undo(false);
        assert_eq!(title.text(), "café 東京a");
        session.undo(false);
        assert_eq!(title.text(), "café 東京");
        title.clipboard().set_text(" title paste");
        entry.emit_paste_clipboard();
        wait(&|| title.text().ends_with(" title paste"));
        session.undo(false);
        assert_eq!(title.text(), "café 東京");
        title.select_region(0, 4);
        entry.emit_cut_clipboard();
        assert_eq!(title.text(), " 東京");
        session.undo(false);
        assert_eq!(title.text(), "café 東京");
        assert_eq!(title.position(), 4);
        title.set_position(-1);
        entry.emit_insert_at_cursor("a");
        title.emit_by_name::<()>("activate", &[]);
        entry.emit_insert_at_cursor("b");
        session.undo(false);
        assert_eq!(title.text(), "café 東京a");
        session.undo(false);
        assert_eq!(title.text(), "café 東京");
        session.body.set_text("Item");
        session.body.place_cursor(&session.body.end_iter());
        session.edit_action(|| crate::editor::toggle_line(&body, "- "));
        session.body.place_cursor(&session.body.end_iter());
        assert!(session.edit_action(|| crate::editor::continue_list(&body)));
        assert_eq!(text(), "- Item\n- ");
        session.undo(false);
        assert_eq!(text(), "- Item");
        session.undo(false);
        assert_eq!(text(), "Item");
        session.body.set_text("- [ ] Item");
        while glib::MainContext::default().iteration(false) {}
        let check = session.body.start_iter().child_anchor().unwrap().widgets()[0]
            .clone()
            .downcast::<gtk::CheckButton>()
            .unwrap();
        check.set_active(true);
        assert_eq!(text(), "- [x] Item");
        session.undo(false);
        assert_eq!(text(), "- [ ] Item");
        session
            .body
            .place_cursor(&crate::text_editing::iter(&session.body, 6));
        body.emit_backspace();
        assert_eq!(text(), "Item");
        session.undo(false);
        assert_eq!(text(), "- [ ] Item");
        // A click/Home can leave the insertion mark before the checkbox anchor.
        // The next native edit must start after the serialized marker, not split it.
        session.body.place_cursor(&session.body.start_iter());
        // Match GTK's IM commit path, which begins the action before resolving
        // the insertion iter. insert-at-cursor alone resolves it too early.
        session.body.begin_user_action();
        body.emit_insert_at_cursor("New ");
        session.body.end_user_action();
        assert_eq!(text(), "- [ ] New Item");
        session.undo(false);
        assert_eq!(text(), "- [ ] Item");
        let anchor = session.body.start_iter().child_anchor().unwrap();
        let check = anchor.widgets()[0]
            .clone()
            .downcast::<gtk::CheckButton>()
            .unwrap();
        session.body.place_cursor(&session.body.end_iter());
        let caret = session.body.cursor_position();
        check.set_active(true);
        assert_eq!(session.body.cursor_position(), caret);
        body.emit_insert_at_cursor("!");
        assert_eq!(text(), "- [x] Item!");
        // The existing native menus must use the same shared history as keys.
        body.activate_action("menu.popup", None).unwrap();
        let popup = |widget: &gtk::Widget| {
            let mut child = widget.first_child();
            while let Some(current) = child {
                if let Ok(menu) = current.clone().downcast::<gtk::PopoverMenu>() {
                    return menu;
                }
                child = current.next_sibling();
            }
            panic!("native edit menu missing");
        };
        let menu = popup(body.upcast_ref());
        menu.activate_action("text.undo", None).unwrap();
        assert_eq!(text(), "- [x] Item");
        menu.popdown();
        let title_text = title.delegate().unwrap().downcast::<gtk::Text>().unwrap();
        title_text.activate_action("menu.popup", None).unwrap();
        let menu = popup(title_text.upcast_ref());
        menu.activate_action("text.redo", None).unwrap();
        assert_eq!(text(), "- [x] Item!");
        menu.popdown();
        assert!(session.flush());
        window.close();
        drop(session);
        drop(storage);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "requires a GTK display; uses a disposable database"]
    fn shared_editors_keep_one_save_owner_and_retain_failed_edits() {
        crate::ui_assets::register().unwrap();
        gtk::init().unwrap();
        let path = std::env::temp_dir().join(format!(
            "stickies-session-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let storage = Rc::new(Storage::open(&path).unwrap());
        let note = storage
            .create_note("Title", "Original", NoteColor::Yellow)
            .unwrap();
        let id = note.id;
        let saves = Rc::new(Cell::new(0));
        let count = saves.clone();
        let session = NoteSession::new(note, storage.clone(), move || count.set(count.get() + 1));
        let config = Rc::new(RefCell::new(crate::config::Config::default()));
        let first = crate::editor::Editor::new(session.clone(), config.clone(), true, || {});
        let second = crate::editor::Editor::new(session.clone(), config, false, || {});
        assert_eq!(first.body.buffer(), second.body.buffer());
        assert_eq!(first.title.buffer(), second.title.buffer());
        first.title.set_text("Shared title");
        second.body.buffer().set_text("- [x] Shared body");
        while glib::MainContext::default().iteration(false) {}
        assert_eq!(first.title.text(), "Shared title");
        assert!(
            first
                .body
                .buffer()
                .iter_at_offset(7)
                .has_tag(&session.body.tag_table().lookup("completed").unwrap())
        );

        let anchor = session.body.iter_at_offset(0).child_anchor().unwrap();
        let checks: Vec<gtk::CheckButton> = anchor
            .widgets()
            .into_iter()
            .filter_map(|w| w.downcast().ok())
            .collect();
        assert_eq!(checks.len(), 2);
        checks[0].set_active(false);
        assert!(checks.iter().all(|b| !b.is_active()));
        checks[1].set_active(true);
        assert!(checks.iter().all(|b| b.is_active()));
        assert_eq!(
            crate::checklist::text(
                &session.body,
                &session.body.start_iter(),
                &session.body.end_iter()
            ),
            "- [x] Shared body"
        );

        let window = gtk::Window::builder()
            .child(&second.root)
            .resizable(false)
            .build();
        window.present();
        let layout = glib::MainLoop::new(None, false);
        let finish = layout.clone();
        glib::timeout_add_local_once(Duration::from_millis(100), move || finish.quit());
        layout.run();
        let check = checks
            .iter()
            .find(|check| {
                check.ancestor(gtk::TextView::static_type()).as_ref()
                    == Some(second.body.upcast_ref())
            })
            .unwrap();
        let bounds = check.compute_bounds(&second.body).unwrap();
        assert!(
            bounds.x() >= 0. && bounds.y() >= 0.,
            "first checkbox must be laid out inside the view: {bounds:?}"
        );

        fn swatch(widget: &gtk::Widget, label: &str) -> Option<gtk::ToggleButton> {
            if widget.tooltip_text().as_deref() == Some(label) {
                return widget.clone().downcast().ok();
            }
            let mut child = widget.first_child();
            while let Some(widget) = child {
                if let Some(button) = swatch(&widget, label) {
                    return Some(button);
                }
                child = widget.next_sibling();
            }
            None
        }
        swatch(first.root.upcast_ref(), "Blue")
            .unwrap()
            .emit_clicked();
        assert!(
            swatch(second.root.upcast_ref(), "Blue")
                .unwrap()
                .is_active()
        );
        assert!(
            !swatch(second.root.upcast_ref(), "Amber")
                .unwrap()
                .is_active()
        );

        for color in NoteColor::ALL {
            swatch(second.root.upcast_ref(), color.label())
                .unwrap()
                .emit_clicked();
            assert_eq!(session.color(), color);
            assert!(
                swatch(first.root.upcast_ref(), color.label())
                    .unwrap()
                    .is_active()
            );
            assert!(session.flush());
            assert_eq!(
                Storage::open(&path).unwrap().load_note(id).unwrap().color,
                color
            );
        }
        // Leave one pending color edit for the closing-view autosave check.
        swatch(second.root.upcast_ref(), "Blue")
            .unwrap()
            .emit_clicked();

        first.keep.set_active(true);
        assert!(!second.keep.is_active(), "Always open belongs to one view");
        assert!(!session.pinned(), "individual Pin must not change ordering");
        assert!(!storage.load_note(id).unwrap().pinned);
        first.keep.set_active(false);

        swatch(first.root.upcast_ref(), "Large text")
            .unwrap()
            .emit_clicked();
        // Existing whole-note bold data survives subsequent appearance edits.
        let mut legacy = session.style();
        legacy.legacy_text_weight = crate::config::LegacyTextWeight::Bold;
        session.set_style(legacy);
        let text_style = session.style();
        assert_eq!(text_style.text_size, crate::config::NoteTextSize::Large);
        assert_eq!(
            text_style.legacy_text_weight,
            crate::config::LegacyTextWeight::Bold
        );
        assert_eq!(storage.load_note_style(id).unwrap(), text_style);
        assert!(
            swatch(second.root.upcast_ref(), "Large text")
                .unwrap()
                .is_active()
        );
        assert!(
            !swatch(second.root.upcast_ref(), "Medium text")
                .unwrap()
                .is_active()
        );
        // Count content saves separately from these immediate style writes.
        saves.set(0);
        // A view that stays open keeps the shared buffer's selection.
        session
            .body
            .select_range(&session.body.start_iter(), &session.body.end_iter());
        // A closing view must not cancel the other view's pending autosave.
        first.stop();
        drop(first);
        assert!(session.body.has_selection(), "open view keeps selection");
        session.body.place_cursor(&session.body.end_iter());
        let main_loop = glib::MainLoop::new(None, false);
        let finish = main_loop.clone();
        glib::timeout_add_local_once(Duration::from_millis(850), move || finish.quit());
        main_loop.run();
        assert_eq!(saves.get(), 1);
        let saved = storage.load_note(id).unwrap();
        assert_eq!(saved.title, "Shared title");
        assert_eq!(saved.body, "- [x] Shared body");
        let reopened = NoteSession::new(saved, storage.clone(), || {});
        assert_eq!(reopened.style(), text_style);
        assert_eq!(
            Storage::open(&path).unwrap().load_note_style(id).unwrap(),
            text_style
        );
        let reopened_view = gtk::TextView::with_buffer(&reopened.body);
        reopened.attach_view(&reopened_view);
        let reopened_check = reopened
            .body
            .iter_at_offset(0)
            .child_anchor()
            .unwrap()
            .widgets()[0]
            .clone()
            .downcast::<gtk::CheckButton>()
            .unwrap();
        assert!(reopened_check.is_active());
        drop(reopened_view);
        drop(reopened);

        let connection = rusqlite::Connection::open(&path).unwrap();
        connection.execute_batch("CREATE TRIGGER reject_edit BEFORE UPDATE ON notes BEGIN SELECT RAISE(FAIL, 'test write failure'); END;").unwrap();
        second.body.buffer().set_text("Must survive failure");
        assert!(!second.flush());
        assert!(session.dirty.get());
        assert!(session.error().is_some());
        assert_eq!(storage.load_note(id).unwrap().body, "- [x] Shared body");
        connection
            .execute_batch("DROP TRIGGER reject_edit;")
            .unwrap();
        assert!(second.flush());
        assert!(!session.dirty.get());
        assert!(session.error().is_none());
        assert_eq!(storage.load_note(id).unwrap().body, "Must survive failure");
        assert_eq!(saves.get(), 2);

        // Ordinary editing must preserve the serialized marker and remove it when
        // backspacing over the checkbox at the start of the visible line.
        session.body.set_text("- [ ] AB");
        while glib::MainContext::default().iteration(false) {}
        session
            .body
            .place_cursor(&crate::text_editing::iter(&session.body, 7));
        second.body.emit_by_name::<()>("backspace", &[]);
        while glib::MainContext::default().iteration(false) {}
        assert_eq!(
            crate::checklist::text(
                &session.body,
                &session.body.start_iter(),
                &session.body.end_iter()
            ),
            "- [ ] B"
        );
        session
            .body
            .place_cursor(&crate::text_editing::iter(&session.body, 6));
        second.body.emit_by_name::<()>("backspace", &[]);
        while glib::MainContext::default().iteration(false) {}
        assert_eq!(
            crate::checklist::text(
                &session.body,
                &session.body.start_iter(),
                &session.body.end_iter()
            ),
            "B"
        );

        session.body.set_text("- [ ] First\n- [x] Second");
        while glib::MainContext::default().iteration(false) {}
        session
            .body
            .select_range(&session.body.start_iter(), &session.body.end_iter());
        session.body.delete_selection(true, true);
        session.body.insert_at_cursor("- [ ] Replacement");
        while glib::MainContext::default().iteration(false) {}
        assert_eq!(
            session
                .body
                .iter_at_offset(0)
                .child_anchor()
                .unwrap()
                .widgets()
                .len(),
            1
        );
        assert!(session.flush());
        assert_eq!(storage.load_note(id).unwrap().body, "- [ ] Replacement");

        connection.execute_batch("CREATE TRIGGER reject_pin BEFORE UPDATE ON notes BEGIN SELECT RAISE(FAIL, 'pin failure'); END;").unwrap();
        assert!(session.set_pinned(true).is_err());
        assert!(session.error().unwrap().contains("Could not change pin"));
        session.body.insert_at_cursor("!");
        assert!(!session.flush());
        connection
            .execute_batch("DROP TRIGGER reject_pin;")
            .unwrap();
        session.set_pinned(true).unwrap();
        assert!(
            session.error().unwrap().contains("Keep this note open"),
            "pin retry must not hide body-save failure"
        );
        assert!(session.flush());
        assert!(session.error().is_none());
        // A failed pin reload is reported; the next successful one clears it.
        let row = id.value().to_string();
        let archive = format!("UPDATE notes SET archived_at = 0 WHERE id = {row}");
        connection.execute_batch(&archive).unwrap();
        session.sync_pin();
        assert!(session.error().unwrap().contains("Could not refresh pin"));
        let restore = format!("UPDATE notes SET archived_at = NULL WHERE id = {row}");
        connection.execute_batch(&restore).unwrap();
        session.sync_pin();
        assert!(session.pinned());
        assert!(session.error().is_none());
        // A failed draft lookup is reported rather than passing silently.
        let lost = storage
            .create_note("Vanished", "Body", NoteColor::Yellow)
            .unwrap();
        let remove = format!(
            "UPDATE notes SET deleted_at = 0 WHERE id = {}",
            lost.id.value()
        );
        connection.execute_batch(&remove).unwrap();
        let lost = NoteSession::new(lost, storage.clone(), || {});
        assert!(lost.error().unwrap().contains("draft state"));
        drop(lost);

        connection.execute_batch("CREATE TRIGGER reject_style BEFORE INSERT ON note_styles BEGIN SELECT RAISE(FAIL, 'style failure'); END;").unwrap();
        session.set_style(NoteStyle::default());
        assert!(
            session
                .error()
                .unwrap()
                .contains("Could not save appearance")
        );
        assert_eq!(
            session.style(),
            text_style,
            "failed style writes retain the previous style"
        );
        swatch(second.root.upcast_ref(), "Small text")
            .unwrap()
            .emit_clicked();
        assert!(
            swatch(second.root.upcast_ref(), "Large text")
                .unwrap()
                .is_active()
        );
        connection
            .execute_batch("DROP TRIGGER reject_style;")
            .unwrap();
        session.set_style(NoteStyle::default());
        assert!(session.error().is_none());

        let other = storage
            .create_note("Other", "- [ ] Other", NoteColor::Yellow)
            .unwrap();
        let other = NoteSession::new(other, storage.clone(), || {});
        second.body.set_buffer(Some(&other.body));
        other.attach_view(&second.body);
        second.body.set_buffer(Some(&session.body));
        session.attach_view(&second.body);
        assert_eq!(
            session
                .body
                .start_iter()
                .child_anchor()
                .unwrap()
                .widgets()
                .len(),
            1
        );
        drop(other);
        window.set_child(None::<&gtk::Widget>);
        window.close();
        second.stop();
        drop(second);
        let weak = Rc::downgrade(&session);
        drop(session);
        assert!(
            weak.upgrade().is_none(),
            "subscriptions must not retain closed views"
        );
        drop(connection);
        drop(storage);
        std::fs::remove_file(path).unwrap();
    }
}
