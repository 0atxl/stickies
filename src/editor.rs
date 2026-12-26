use crate::{
    app::NoteColor,
    appearance,
    config::{Config, Theme},
    note_controls::{NoteControls, Surface},
    note_session::NoteSession,
    ui_assets,
};
use gtk::{glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

pub const WIDTH: i32 = 280;
pub const HEIGHT: i32 = 310;
pub const MIN_WIDTH: i32 = 268;
pub const MIN_HEIGHT: i32 = 240;
pub const MAX_WIDTH: i32 = 640;
pub const MAX_HEIGHT: i32 = 720;

pub fn constrain_size(widget: &impl IsA<gtk::Widget>, width: i32, height: i32) -> (i32, i32) {
    let s = crate::edge_surface::scale_px;
    let available = widget
        .as_ref()
        .native()
        .and_then(|native| native.surface())
        .and_then(|surface| surface.display().monitor_at_surface(&surface))
        .map(|monitor| {
            let geometry = monitor.geometry();
            (geometry.width() - s(48), geometry.height() - s(48))
        })
        .unwrap_or((s(MAX_WIDTH), s(MAX_HEIGHT)));
    (
        width.clamp(
            s(MIN_WIDTH),
            s(MAX_WIDTH).min(available.0).max(s(MIN_WIDTH)),
        ),
        height.clamp(
            s(MIN_HEIGHT),
            s(MAX_HEIGHT).min(available.1).max(s(MIN_HEIGHT)),
        ),
    )
}

#[derive(Clone, PartialEq)]
struct EditorVisualKey {
    global_theme: Theme,
    resolved_theme: Theme,
    resolved_dark: bool,
    playful_edges: crate::config::PlayfulEdges,
    shape: crate::config::Shape,
    paper: crate::config::Paper,
    font: crate::config::Font,
    style: crate::config::NoteStyle,
    color: NoteColor,
}

pub struct Editor {
    pub root: gtk::Overlay,
    pub title: gtk::Entry,
    pub body: gtk::TextView,
    pub close: gtk::Button,
    pub separate: Option<gtk::Button>,
    pub keep: gtk::ToggleButton,
    pub resize: gtk::Box,
    docked: bool,
    docked_size: Cell<(i32, i32)>,
    syncing_style: Cell<bool>,
    session: Rc<NoteSession>,
    subscription: RefCell<Option<Rc<dyn Fn()>>>,
    config: Rc<RefCell<Config>>,
    resolved: Rc<RefCell<Config>>,
    font_css: appearance::FontCss,
    text_size: Rc<Cell<crate::config::NoteTextSize>>,
    background: gtk::DrawingArea,
    color: Rc<Cell<NoteColor>>,
    toast: adw::ToastOverlay,
    last_error: RefCell<Option<String>>,
    error_toast: RefCell<Option<adw::Toast>>,
    pub(crate) controls: NoteControls,
    pub(crate) selection: crate::text_editing::SelectionTools,
    applied_visual: RefCell<Option<EditorVisualKey>>,
    last_activity: Cell<Option<Instant>>,
    armed_seconds: Cell<u64>,
    timeout: RefCell<Option<glib::SourceId>>,
    on_timeout: Box<dyn Fn()>,
    stopped: Cell<bool>,
}

impl Editor {
    pub fn new(
        session: Rc<NoteSession>,
        config: Rc<RefCell<Config>>,
        docked: bool,
        on_timeout: impl Fn() + 'static,
    ) -> Rc<Self> {
        let s = crate::edge_surface::scale_px;
        let root = gtk::Overlay::new();
        root.set_size_request(s(MIN_WIDTH), s(MIN_HEIGHT));
        root.set_hexpand(true);
        root.set_vexpand(true);
        root.add_css_class("individual");
        let color = Rc::new(Cell::new(session.color()));
        let style = session.style();
        let resolved = Rc::new(RefCell::new(style.resolve(&config.borrow())));
        let text_size = Rc::new(Cell::new(style.text_size));
        let rule_sync: Rc<RefCell<Option<appearance::RuleSync>>> = Rc::new(RefCell::new(None));
        let background = appearance::paper_background_synced(
            resolved.clone(),
            color.clone(),
            Rc::new(Cell::new(session.id().value())),
            move |config| {
                if docked {
                    crate::notebook::Binding::Tape {
                        bottom: config.edge == crate::config::ScreenEdge::Top,
                    }
                } else {
                    crate::notebook::Binding::Clip
                }
            },
            rule_sync.clone(),
        );
        let sheet = gtk::Overlay::new();
        sheet.set_hexpand(true);
        sheet.set_vexpand(true);
        sheet.set_child(Some(&background));
        let content = gtk::Box::new(gtk::Orientation::Vertical, s(8));
        content.add_css_class("editor-card");
        let header = gtk::Box::new(gtk::Orientation::Horizontal, s(4));
        let title = gtk::Entry::new();
        title.add_css_class("editor-title");
        title.set_hexpand(true);
        title.set_width_chars(1);
        title.set_placeholder_text(Some("Untitled note"));
        title.set_buffer(&session.title);
        // An idle title reads from the beginning, even after narrowing the note
        // or updating its shared buffer from another editor.
        title.set_position(0);
        if let Some(text) = title.delegate().and_downcast::<gtk::Text>() {
            text.connect_cursor_position_notify(|text| {
                if !text.has_focus() && text.position() != 0 {
                    text.set_position(0);
                }
            });
            let focus = gtk::EventControllerFocus::new();
            let weak_text = text.downgrade();
            focus.connect_leave(move |_| {
                if let Some(text) = weak_text.upgrade() {
                    text.set_position(0);
                }
            });
            title.add_controller(focus);
        }
        session.attach_title(&title);
        let weak_session = Rc::downgrade(&session);
        crate::text_editing::bind_title_history(&title, move || weak_session.upgrade());
        let close = ui_assets::icon("close", "Close note");
        header.append(&title);
        header.append(&close);
        let body = crate::note_text::view(Some(&session.body));
        body.add_css_class("editor-body");
        connect_checklist_backspace(&body);
        crate::note_session::bind_checklist_gutter(&body);
        body.set_wrap_mode(gtk::WrapMode::WordChar);
        body.set_top_margin(s(6));
        body.set_bottom_margin(s(8));
        body.set_left_margin(0);
        body.set_right_margin(s(4));
        session.attach_view(&body);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .vexpand(true)
            .child(&body)
            .build();
        appearance::attach_rule_sync(
            &background,
            &rule_sync,
            resolved.clone(),
            appearance::RuleSync {
                body: body.clone(),
                vadj: scroll.vadjustment(),
                text_size: text_size.clone(),
            },
        );
        let controls = NoteControls::new(if docked {
            Surface::Docked
        } else {
            Surface::Detached
        });
        controls.bind_checklist(&body);
        let emoji_config = config.clone();
        let emoji_pages = controls.pages.downgrade();
        crate::text_editing::bind_emoji_placement(
            &title,
            &body,
            &sheet,
            move || {
                if let Some(pages) = emoji_pages.upgrade()
                    && matches!(
                        pages.visible_child_name().as_deref(),
                        Some("color" | "font" | "more")
                    )
                {
                    pages.set_visible_child_name("settings");
                }
            },
            move || {
                if !docked {
                    return gtk::PositionType::Left;
                }
                match emoji_config.borrow().edge {
                    crate::config::ScreenEdge::Right => gtk::PositionType::Left,
                    crate::config::ScreenEdge::Left => gtk::PositionType::Right,
                    crate::config::ScreenEdge::Top => gtk::PositionType::Bottom,
                    crate::config::ScreenEdge::Bottom => gtk::PositionType::Top,
                }
            },
        );
        let keep = controls.pin.clone();
        let checklist = controls.checklist.clone();
        let bullet = controls.bullet.clone().unwrap();
        let numbered = controls.numbered.clone().unwrap();
        let separate = controls.separate.clone();
        let toast = adw::ToastOverlay::new();
        toast.set_child(Some(&sheet));
        root.set_child(Some(&toast));
        let window_handle = gtk::WindowHandle::new();
        window_handle.set_child(Some(&header));
        content.append(&window_handle);
        let weak_session = Rc::downgrade(&session);
        crate::text_editing::bind_history(&body, move || weak_session.upgrade());
        content.append(&scroll);
        content.append(&controls.root);
        sheet.add_overlay(&content);
        sheet.set_measure_overlay(&content, true);
        if !docked {
            let handle = gtk::WindowHandle::new();
            handle.add_css_class("note-drag-handle");
            handle.set_halign(gtk::Align::Center);
            handle.set_valign(gtk::Align::Start);
            handle.set_margin_top(s(9));
            handle.set_size_request(s(40), s(14));
            handle.set_cursor_from_name(Some("grab"));
            handle.set_tooltip_text(Some("Drag to move note"));
            handle.update_property(&[gtk::accessible::Property::Label("Drag to move note")]);
            let grip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            grip.add_css_class("note-drag-grip");
            grip.set_can_target(false);
            grip.set_size_request(s(24), s(3));
            grip.set_halign(gtk::Align::Center);
            grip.set_valign(gtk::Align::Center);
            handle.set_child(Some(&grip));
            sheet.add_overlay(&handle);
        }

        let resize = gtk::Box::new(gtk::Orientation::Vertical, 0);
        resize.set_size_request(s(16), s(16));
        resize.set_margin_end(s(12));
        resize.set_margin_bottom(s(12));
        resize.set_halign(gtk::Align::End);
        resize.set_valign(gtk::Align::End);
        resize.set_cursor_from_name(Some("se-resize"));
        let mark = gtk::DrawingArea::new();
        mark.set_size_request(s(16), s(16));
        mark.set_can_target(false);
        mark.add_css_class("note-resize-grip");
        mark.set_draw_func(|area, cr, w, h| {
            let _ = cr.save();
            let color = area.color();
            cr.set_source_rgba(
                color.red().into(),
                color.green().into(),
                color.blue().into(),
                1.,
            );
            if let Some(corner) = area.parent() {
                if corner.halign() == gtk::Align::Start {
                    cr.translate(f64::from(w), 0.);
                    cr.scale(-1., 1.);
                }
                if corner.valign() == gtk::Align::Start {
                    cr.translate(0., f64::from(h));
                    cr.scale(1., -1.);
                }
            }
            let scale = crate::edge_surface::ui_scale();
            cr.scale(scale, scale);
            cr.set_line_width(1.4);
            cr.set_line_cap(gtk::cairo::LineCap::Round);
            for inset in [3., 8.] {
                cr.move_to(inset, 13.);
                cr.line_to(13., inset);
            }
            let _ = cr.stroke();
            let _ = cr.restore();
        });
        resize.append(&mark);
        sheet.add_overlay(&resize);
        let weak_session = Rc::downgrade(&session);
        let selection =
            crate::text_editing::SelectionTools::new(&body, &controls.pages, move || {
                weak_session.upgrade()
            });
        let font_css = appearance::note_font_provider(
            &root,
            &title,
            &body,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 3,
        );
        let editor = Rc::new(Self {
            root,
            title,
            body,
            close,
            separate,
            keep,
            resize,
            docked_size: Cell::new((s(WIDTH), s(HEIGHT))),
            syncing_style: Cell::new(false),
            session: session.clone(),
            subscription: RefCell::new(None),
            config,
            resolved,
            font_css,
            text_size,
            background,
            color,
            toast,
            last_error: RefCell::new(None),
            error_toast: RefCell::new(None),
            docked,
            selection,
            controls,
            applied_visual: RefCell::new(None),
            last_activity: Cell::new(None),
            armed_seconds: Cell::new(0),
            timeout: RefCell::new(None),
            on_timeout: Box::new(on_timeout),
            stopped: Cell::new(false),
        });
        // Handle Escape while focus is inside the inline footer pill.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(&editor);
        keys.connect_key_pressed(move |_, key, _, _| {
            if let Some(editor) = weak.upgrade() {
                if key == gtk::gdk::Key::Escape {
                    editor.escape();
                    return glib::Propagation::Stop;
                }
                editor.activity();
            }
            glib::Propagation::Proceed
        });
        editor.controls.root.add_controller(keys);
        editor.controls.bind_dismissal(&editor.root);
        {
            let weak = Rc::downgrade(&editor);
            editor.controls.font_cycle.connect_clicked(move |_| {
                if let Some(editor) = weak.upgrade()
                    && !editor.syncing_style.get()
                {
                    let mut style = editor.session.style();
                    let next = crate::note_controls::next_font(
                        style.font.unwrap_or(crate::config::Font::Theme),
                    );
                    style.font = (next != crate::config::Font::Theme).then_some(next);
                    editor.session.set_style(style);
                    editor.activity();
                }
            });
        }
        for (button, size) in &editor.controls.sizes {
            let size = *size;
            let weak = Rc::downgrade(&editor);
            button.connect_toggled(move |button| {
                if let Some(editor) = weak.upgrade()
                    && button.is_active()
                    && !editor.syncing_style.get()
                {
                    let mut style = editor.session.style();
                    style.text_size = size;
                    editor.session.set_style(style);
                    editor.activity();
                }
            });
        }
        {
            let weak = Rc::downgrade(&editor);
            editor.controls.pattern_cycle.connect_clicked(move |_| {
                if let Some(editor) = weak.upgrade()
                    && !editor.syncing_style.get()
                {
                    let mut style = editor.session.style();
                    let next = crate::note_controls::next_paper(
                        style.paper.unwrap_or(crate::config::Paper::Plain),
                    );
                    style.paper = Some(next);
                    editor.session.set_style(style);
                    editor.activity();
                }
            });
        }
        let weak = Rc::downgrade(&editor);
        editor.controls.copy.connect_clicked(move |_| {
            if let Some(editor) = weak.upgrade() {
                crate::text_editing::copy_text(&editor.body);
            }
        });
        let weak = Rc::downgrade(&editor);
        editor.subscription.replace(Some(session.subscribe(move || {
            if let Some(editor) = weak.upgrade() {
                editor.refresh_appearance();
            }
        })));
        {
            let weak = Rc::downgrade(&editor);
            editor.keep.connect_toggled(move |_| {
                if let Some(e) = weak.upgrade() {
                    e.refresh_appearance();
                    e.activity();
                }
            });
        }
        for (button, color) in &editor.controls.colors {
            let color = *color;
            let weak = Rc::downgrade(&editor);
            button.connect_clicked(move |_| {
                if let Some(e) = weak.upgrade() {
                    e.session.set_color(color);
                    e.activity();
                }
            });
        }
        let weak = Rc::downgrade(&editor);
        checklist.connect_clicked(move |_| {
            if let Some(editor) = weak.upgrade() {
                editor
                    .session
                    .edit_action(|| toggle_checklist(&editor.body));
                editor.controls.sync_checklist(&editor.body);
                editor.body.grab_focus();
            }
        });
        for (button, prefix) in [(bullet, "- "), (numbered, "1. ")] {
            let weak = Rc::downgrade(&editor);
            button.connect_clicked(move |_| {
                if let Some(e) = weak.upgrade() {
                    e.toggle_line(prefix);
                    e.body.grab_focus();
                }
            });
        }
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        {
            let weak = Rc::downgrade(&editor);
            keys.connect_key_pressed(move |_, key, _, modifiers| {
                if let Some(e) = weak.upgrade() {
                    e.activity();
                    if key == gtk::gdk::Key::Return
                        && !modifiers.contains(gtk::gdk::ModifierType::SHIFT_MASK)
                        && e.body.has_focus()
                        && e.continue_list()
                    {
                        return glib::Propagation::Stop;
                    }
                }
                glib::Propagation::Proceed
            });
        }
        editor.root.add_controller(keys);
        let click = gtk::GestureClick::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        {
            let weak = Rc::downgrade(&editor);
            click.connect_pressed(move |_, _, _, _| {
                if let Some(e) = weak.upgrade() {
                    e.activity();
                }
            });
        }
        editor.root.add_controller(click);
        let scrolling = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        {
            let weak = Rc::downgrade(&editor);
            scrolling.connect_scroll(move |_, _, _| {
                if let Some(e) = weak.upgrade() {
                    e.activity();
                }
                glib::Propagation::Proceed
            });
        }
        editor.root.add_controller(scrolling);
        for target in [
            editor.root.clone().upcast::<gtk::Widget>(),
            editor.controls.root.clone().upcast(),
        ] {
            let motion = gtk::EventControllerMotion::new();
            motion.set_propagation_phase(gtk::PropagationPhase::Capture);
            let weak = Rc::downgrade(&editor);
            motion.connect_enter(move |_, _, _| {
                if let Some(editor) = weak.upgrade() {
                    editor.activity();
                }
            });
            let weak = Rc::downgrade(&editor);
            motion.connect_motion(move |_, _, _| {
                if let Some(editor) = weak.upgrade() {
                    editor.activity();
                }
            });
            target.add_controller(motion);
        }
        editor.refresh_appearance();
        editor.activity();
        editor
    }

    #[cfg(test)]
    pub fn id(&self) -> crate::app::NoteId {
        self.session.id()
    }
    pub fn connect_size_changed(&self, callback: impl Fn() + 'static) {
        self.background.connect_resize(move |_, _, _| callback());
    }
    pub fn docked_size(&self) -> (i32, i32) {
        self.docked_size.get()
    }
    pub fn set_docked_size(&self, width: i32, height: i32) {
        let size = constrain_size(&self.root, width, height);
        self.docked_size.set(size);
        self.root.set_size_request(size.0, size.1);
    }
    pub fn set_resize_edge(&self, edge: gtk::gdk::SurfaceEdge) {
        let s = crate::edge_surface::scale_px;
        let (left, top, cursor) = match edge {
            gtk::gdk::SurfaceEdge::NorthWest => (true, true, "nw-resize"),
            gtk::gdk::SurfaceEdge::SouthWest => (true, false, "sw-resize"),
            _ => (false, false, "se-resize"),
        };
        // Leave 2 px after the 26 px grip or 32 px Windows hit box, including 18 px of padding.
        let title_inset = if cfg!(target_os = "windows") { 16 } else { 10 };
        self.title
            .set_margin_start(if top { s(title_inset) } else { 0 });
        self.resize.set_halign(if left {
            gtk::Align::Start
        } else {
            gtk::Align::End
        });
        self.resize.set_valign(if top {
            gtk::Align::Start
        } else {
            gtk::Align::End
        });
        let inset = s(if top { 10 } else { 12 });
        self.resize.set_margin_start(if left { inset } else { 0 });
        self.resize.set_margin_end(if left { 0 } else { inset });
        self.resize.set_margin_top(if top { inset } else { 0 });
        self.resize.set_margin_bottom(if top { 0 } else { inset });
        self.resize.set_cursor_from_name(Some(cursor));
        self.resize.queue_draw();
        if let Some(mark) = self.resize.first_child() {
            mark.queue_draw();
        }
    }
    pub fn flush(&self) -> bool {
        self.session.flush()
    }
    pub fn escape(self: &Rc<Self>) {
        self.activity();
        let selected = self.selection.dismiss();
        if self.controls.dismiss() || selected {
        } else {
            self.close.emit_clicked();
        }
    }
    pub fn stop(&self) -> bool {
        if !self.session.release_view(&self.body) {
            return false;
        }
        self.controls.dismiss();
        // A view that stays on the shared buffer keeps the selection it shows.
        if !self.session.has_other_view(&self.body) {
            self.selection.dismiss();
        }
        self.stopped.set(true);
        if let Some(s) = self.timeout.borrow_mut().take() {
            s.remove();
        }
        true
    }
    pub fn refresh_appearance(self: &Rc<Self>) {
        let style = self.session.style();
        self.controls.sync_checklist(&self.body);
        let global = self.config.borrow().clone();
        let resolved_cfg = style.resolve(&global);
        let note_color = self.session.color();
        let key = EditorVisualKey {
            global_theme: global.theme,
            resolved_theme: resolved_cfg.theme,
            resolved_dark: appearance::dark(&resolved_cfg),
            playful_edges: resolved_cfg.playful_edges,
            shape: resolved_cfg.shape,
            paper: resolved_cfg.paper,
            font: resolved_cfg.font,
            style: style.clone(),
            color: note_color,
        };
        let needs_visual = self.applied_visual.borrow().as_ref() != Some(&key);
        if needs_visual {
            let needs_layout = self.applied_visual.borrow().as_ref().is_none_or(|prev| {
                prev.resolved_theme != key.resolved_theme
                    || prev.paper != key.paper
                    || prev.font != key.font
                    || prev.style.text_size != key.style.text_size
                    || prev.style.legacy_text_weight != key.style.legacy_text_weight
            });
            self.applied_visual.replace(Some(key));
            self.syncing_style.set(true);
            self.controls.sync(&style, note_color, global.theme);
            self.syncing_style.set(false);
            self.resolved.replace(resolved_cfg.clone());
            self.text_size.set(style.text_size);
            self.font_css.apply(&resolved_cfg, &style);
            if needs_layout {
                crate::note_session::set_checklist_indent(&self.body.buffer(), style.text_size);
                crate::note_session::refresh_list_indents(&self.body);
                crate::note_text::sync_line_spacing(&self.body, &resolved_cfg, style.text_size);
                let weak_body = self.body.downgrade();
                let weak_bg = self.background.downgrade();
                let size = style.text_size;
                let cfg = resolved_cfg.clone();
                glib::idle_add_local_once(move || {
                    if let Some(body) = weak_body.upgrade() {
                        crate::note_text::sync_line_spacing(&body, &cfg, size);
                        crate::note_session::refresh_list_indents(&body);
                    }
                    if let Some(bg) = weak_bg.upgrade() {
                        bg.queue_draw();
                    }
                });
            }
            crate::note_session::style_checklists(&self.body.buffer(), &resolved_cfg);
            self.color.set(note_color);
            self.background.queue_draw();
            for (class, enabled) in [
                ("minimal", resolved_cfg.theme == Theme::Minimal),
                (
                    "minimal-dark",
                    resolved_cfg.theme == Theme::Minimal && appearance::dark(&resolved_cfg),
                ),
                ("playful", resolved_cfg.theme == Theme::Playful),
                (
                    "playful-wavy",
                    resolved_cfg.theme == Theme::Playful && !resolved_cfg.clean_playful(),
                ),
                ("notebook", resolved_cfg.theme == Theme::Notebook),
            ] {
                if enabled {
                    self.root.add_css_class(class);
                } else {
                    self.root.remove_css_class(class);
                }
            }
            ui_assets::refresh_icons(
                self.root.upcast_ref(),
                resolved_cfg.theme == Theme::Playful,
                true,
            );
        }
        let error = self.session.error();
        if *self.last_error.borrow() != error {
            self.last_error.replace(error.clone());
            if let Some(toast) = self.error_toast.borrow_mut().take() {
                toast.dismiss();
            }
            if let Some(error) = error {
                let toast = ui_assets::note_error_toast(&error);
                self.toast.add_toast(toast.clone());
                self.error_toast.replace(Some(toast));
            }
        }
    }
    pub fn message(&self, text: &str) {
        self.toast.add_toast(adw::Toast::new(text));
    }
    pub fn activity(self: &Rc<Self>) {
        let seconds = self.config.borrow().inactivity_seconds;
        if !self.docked || seconds == 0 || self.keep.is_active() || self.stopped.get() {
            if let Some(source) = self.timeout.borrow_mut().take() {
                source.remove();
            }
            self.armed_seconds.set(0);
            return;
        }
        self.last_activity.set(Some(Instant::now()));
        if self.timeout.borrow().is_some() && self.armed_seconds.get() == seconds {
            return;
        }
        if let Some(source) = self.timeout.borrow_mut().take() {
            source.remove();
        }
        self.arm_inactivity(seconds, Duration::from_secs(seconds));
    }
    fn arm_inactivity(self: &Rc<Self>, seconds: u64, wait: Duration) {
        self.armed_seconds.set(seconds);
        let weak = Rc::downgrade(self);
        self.timeout
            .replace(Some(glib::timeout_add_local_once(wait, move || {
                let Some(e) = weak.upgrade() else {
                    return;
                };
                e.timeout.borrow_mut().take();
                let current_seconds = e.config.borrow().inactivity_seconds;
                if !e.docked || current_seconds == 0 || e.keep.is_active() || e.stopped.get() {
                    e.armed_seconds.set(0);
                    return;
                }
                if let Some(last) = e.last_activity.get() {
                    let target = Duration::from_secs(current_seconds);
                    let elapsed = last.elapsed();
                    if elapsed + Duration::from_millis(50) < target {
                        e.arm_inactivity(current_seconds, target - elapsed);
                        return;
                    }
                }
                e.armed_seconds.set(0);
                (e.on_timeout)();
            })));
    }
    fn toggle_line(&self, prefix: &str) {
        self.session.edit_action(|| toggle_line(&self.body, prefix));
    }
    fn continue_list(&self) -> bool {
        self.session.edit_action(|| continue_list(&self.body))
    }
}

pub fn toggle_checklist(body: &gtk::TextView) {
    let (mut start, _, text) = current_line(body);
    if text.starts_with("- [ ] ") || text.starts_with("- [x] ") {
        let buffer = body.buffer();
        let mut end = start;
        if crate::checklist::checked(&end).is_some() {
            end.forward_char();
        } else {
            end.forward_chars(6);
        }
        buffer.begin_user_action();
        buffer.delete(&mut start, &mut end);
        buffer.end_user_action();
    } else {
        toggle_line(body, "- [ ] ");
    }
}

pub fn connect_checklist_backspace(body: &gtk::TextView) {
    body.connect_backspace(|body| {
        let buffer = body.buffer();
        if !body.is_editable() || buffer.has_selection() {
            return;
        }
        let (mut start, _, text) = current_line(body);
        let cursor = buffer.cursor_position() - start.offset();
        let prefix_len = if crate::checklist::checked(&start).is_some() {
            1
        } else {
            6
        };
        if (text.starts_with("- [ ] ") || text.starts_with("- [x] "))
            && (1..=prefix_len).contains(&cursor)
        {
            let mut end = start;
            if crate::checklist::checked(&end).is_some() {
                end.forward_char();
            } else {
                end.forward_chars(6);
            }
            buffer.begin_user_action();
            buffer.delete(&mut start, &mut end);
            buffer.end_user_action();
            body.stop_signal_emission_by_name("backspace");
        }
    });
}

fn current_line(body: &gtk::TextView) -> (gtk::TextIter, gtk::TextIter, String) {
    let buffer = body.buffer();
    let mut start = buffer.iter_at_offset(buffer.cursor_position());
    start.set_line_offset(0);
    let mut end = start;
    end.forward_to_line_end();
    let text = crate::checklist::text(&buffer, &start, &end);
    (start, end, text)
}
pub fn toggle_line(body: &gtk::TextView, prefix: &str) {
    let buffer = body.buffer();
    let (mut start, _, text) = current_line(body);
    if prefix == "- [ ] "
        && let Some(checked) = crate::checklist::checked(&start)
    {
        buffer.begin_user_action();
        crate::checklist::set_checked(&buffer, &start, !checked);
        buffer.end_user_action();
        return;
    }
    let replacement = toggle_line_replacement(&text, prefix);
    // Change only the prefix so inline formatting on the item's text survives.
    let old_chars: Vec<char> = text.chars().collect();
    let new_chars: Vec<char> = replacement.chars().collect();
    let common = old_chars
        .iter()
        .rev()
        .zip(new_chars.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    buffer.begin_user_action();
    let position = start.offset();
    crate::checklist::expand(&buffer, &mut start);
    start = buffer.iter_at_offset(position);
    let mut end = crate::checklist::iter(
        &buffer,
        crate::checklist::offset(&buffer, &start) + (old_chars.len() - common) as i32,
    );
    let prefix: String = new_chars[..new_chars.len() - common].iter().collect();
    buffer.delete(&mut start, &mut end);
    buffer.insert(&mut start, &prefix);
    buffer.end_user_action();
}
fn toggle_line_replacement(text: &str, prefix: &str) -> String {
    if prefix == "- [ ] " && text.starts_with("- [ ] ") {
        text.replacen("- [ ] ", "- [x] ", 1)
    } else if prefix == "- [ ] " && text.starts_with("- [x] ") {
        text.replacen("- [x] ", "- [ ] ", 1)
    } else if let Some(rest) = text
        .strip_prefix("- [ ] ")
        .or_else(|| text.strip_prefix("- [x] "))
    {
        format!("{prefix}{rest}")
    } else if prefix == "1. " {
        text.split_once(". ")
            .filter(|(number, _)| number.bytes().all(|byte| byte.is_ascii_digit()))
            .filter(|(number, _)| number.parse::<u32>().is_ok())
            .map_or_else(|| format!("{prefix}{text}"), |(_, rest)| rest.to_owned())
    } else if prefix == "- " && text.starts_with("* ") {
        // "* " is a bullet prefix too, as in next_list_line.
        text[2..].to_owned()
    } else if let Some(rest) = text.strip_prefix(prefix) {
        rest.to_owned()
    } else {
        format!("{prefix}{text}")
    }
}

pub fn continue_list(body: &gtk::TextView) -> bool {
    let buffer = body.buffer();
    if buffer.has_selection() {
        return false;
    }
    let (mut start, mut end, text) = current_line(body);
    if buffer.cursor_position() != end.offset() {
        return false;
    }
    let Some((prefix, content)) = next_list_line(&text) else {
        return false;
    };
    buffer.begin_user_action();
    if content.is_empty() {
        buffer.delete(&mut start, &mut end);
    } else {
        buffer.insert_at_cursor(&format!("\n{prefix}"));
    }
    buffer.end_user_action();
    true
}

fn next_list_line(text: &str) -> Option<(String, &str)> {
    for prefix in ["- [ ] ", "- [x] ", "- ", "* "] {
        if let Some(content) = text.strip_prefix(prefix) {
            return Some((
                if prefix == "- [x] " { "- [ ] " } else { prefix }.into(),
                content,
            ));
        }
    }
    let (number, content) = text.split_once(". ")?;
    let number = number.parse::<u32>().ok()?.checked_add(1)?;
    Some((format!("{number}. "), content))
}

#[cfg(test)]
mod tests {
    use super::next_list_line;
    #[test]
    #[ignore = "requires a GTK display"]
    fn numbered_toggle_removes_continued_prefixes_and_undo_restores_them() {
        use super::*;
        adw::init().unwrap();
        let body = gtk::TextView::new();
        let buffer = body.buffer();
        buffer.set_enable_undo(true);
        for (text, expected) in [
            ("Call supplier", "1. Call supplier"),
            ("1. Call supplier", "Call supplier"),
            ("2. Call supplier", "Call supplier"),
            ("12. 東京 🛒", "東京 🛒"),
            ("4294967295. Last", "Last"),
            ("2. ", ""),
            ("Version 2.1", "1. Version 2.1"),
            ("-2. Negative", "1. -2. Negative"),
        ] {
            buffer.set_text(text);
            toggle_line(&body, "1. ");
            assert_eq!(
                buffer.text(&buffer.start_iter(), &buffer.end_iter(), true),
                expected
            );
            buffer.undo();
            assert_eq!(
                buffer.text(&buffer.start_iter(), &buffer.end_iter(), true),
                text
            );
        }
    }

    #[test]
    fn bullet_and_numbered_toggles_replace_checklist_prefixes() {
        use super::toggle_line_replacement;
        assert_eq!(
            toggle_line_replacement("- [ ] Buy milk", "- "),
            "- Buy milk"
        );
        assert_eq!(
            toggle_line_replacement("- [x] Buy milk", "1. "),
            "1. Buy milk"
        );
        assert_eq!(toggle_line_replacement("- [ ] ", "- "), "- ");
        assert_eq!(toggle_line_replacement("- Buy milk", "- "), "Buy milk");
        assert_eq!(toggle_line_replacement("3. Buy milk", "1. "), "Buy milk");
        assert_eq!(toggle_line_replacement("* Buy milk", "- "), "Buy milk");
        assert_eq!(
            toggle_line_replacement("+1. Call supplier", "1. "),
            "1. +1. Call supplier"
        );
    }

    #[test]
    fn continues_lists_without_completing_the_next_checkbox() {
        assert_eq!(
            next_list_line("- [x] Done"),
            Some(("- [ ] ".into(), "Done"))
        );
        assert_eq!(next_list_line("12. Task"), Some(("13. ".into(), "Task")));
        assert_eq!(next_list_line("- "), Some(("- ".into(), "")));
        assert_eq!(next_list_line("Ordinary text"), None);
    }

    #[test]
    #[ignore = "requires a GTK display; uses a disposable database"]
    fn only_docked_notes_time_out_and_pointer_activity_restarts_the_timer() {
        use super::*;

        crate::ui_assets::register().unwrap();
        adw::init().unwrap();
        let path = std::env::temp_dir().join(format!(
            "stickies-editor-timeout-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let storage = Rc::new(crate::storage::Storage::open(&path).unwrap());
        let note = storage
            .create_note("Read me", "Body", NoteColor::Blue)
            .unwrap();
        let session = NoteSession::new(note, storage.clone(), || {});
        let config = Rc::new(RefCell::new(Config::default()));
        let docked_closes = Rc::new(Cell::new(0));
        let count = docked_closes.clone();
        let docked = Editor::new(session.clone(), config.clone(), true, move || {
            count.set(count.get() + 1);
        });
        let separate_closes = Rc::new(Cell::new(0));
        let count = separate_closes.clone();
        let separate = Editor::new(session.clone(), config.clone(), false, move || {
            count.set(count.get() + 1);
        });
        let timer = |editor: &Editor| {
            editor
                .timeout
                .borrow()
                .as_ref()
                .and_then(|id| glib::MainContext::default().find_source_by_id(id))
        };
        assert!(timer(&docked).is_some());
        assert!(timer(&separate).is_none());
        for target in [
            docked.root.upcast_ref::<gtk::Widget>(),
            docked.controls.root.upcast_ref(),
        ] {
            let controllers = target.observe_controllers();
            let motion = (0..controllers.n_items())
                .find_map(|index| {
                    controllers
                        .item(index)
                        .and_downcast::<gtk::EventControllerMotion>()
                })
                .unwrap();
            for signal in ["enter", "motion"] {
                let previous = timer(&docked).unwrap();
                let before = docked.last_activity.get();
                std::thread::sleep(Duration::from_millis(2));
                motion.emit_by_name::<()>(signal, &[&0f64, &0f64]);
                assert!(
                    !previous.is_destroyed(),
                    "{signal} must reuse the armed timer"
                );
                assert!(
                    docked.last_activity.get() > before,
                    "{signal} must record fresh activity"
                );
                assert!(timer(&docked).is_some());
                assert!(timer(&separate).is_none());
            }
        }
        let previous = timer(&docked).unwrap();
        docked.keep.set_active(true);
        assert!(previous.is_destroyed());
        docked.activity();
        assert!(timer(&docked).is_none());
        docked.keep.set_active(false);
        assert!(timer(&docked).is_some());
        for seconds in [0, 60, 120, 300] {
            config.borrow_mut().inactivity_seconds = seconds;
            docked.activity();
            separate.activity();
            assert!(timer(&separate).is_none());
            if seconds == 0 {
                assert!(timer(&docked).is_none());
            } else {
                let remaining = timer(&docked).unwrap().ready_time() - glib::monotonic_time();
                let expected = seconds as i64 * 1_000_000;
                assert!((expected - 1_000_000..=expected).contains(&remaining));
            }
        }
        // Shorten only the in-memory test config to exercise the actual callback.
        config.borrow_mut().inactivity_seconds = 1;
        docked.activity();
        separate.activity();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while docked_closes.get() == 0 && std::time::Instant::now() < deadline {
            while glib::MainContext::default().pending() {
                glib::MainContext::default().iteration(false);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(docked_closes.get(), 1);
        assert_eq!(separate_closes.get(), 0);
        assert!(timer(&docked).is_none());
        assert!(docked.stop());
        docked.activity();
        assert!(timer(&docked).is_none());
        assert!(separate.stop());
        drop(docked);
        drop(separate);
        drop(session);
        drop(storage);
        std::fs::remove_file(path).unwrap();
    }
}
