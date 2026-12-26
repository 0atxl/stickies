#[cfg(test)]
use crate::app::NoteColor;
use crate::edge_surface::{Edge, KeyboardMode, Layer, LayerShell};
use crate::{
    Ui,
    app::{Action, NoteId},
    appearance,
    config::{self, Config, ScreenEdge},
    editor, motion,
    storage::NoteCollection,
    ui_assets,
};
use gtk::{glib, prelude::*, subclass::prelude::ObjectSubclassIsExt};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::Duration,
};

// Keep transformed children out of the tab group's measurement. GtkFixed uses
// its layout manager directly, so overriding Widget::measure alone has no effect.
mod stacked_tabs {
    use gtk::{glib, prelude::*, subclass::prelude::*};
    #[derive(Default)]
    pub struct TabLayout {
        pub pointer: std::cell::Cell<f64>,
        pub front: std::cell::Cell<Option<usize>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for TabLayout {
        const NAME: &'static str = "StickiesTabLayout";
        type Type = super::TabLayout;
        type ParentType = gtk::Fixed;
        fn class_init(klass: &mut Self::Class) {
            klass.set_layout_manager_type::<super::TabMeasure>();
        }
    }
    impl ObjectImpl for TabLayout {}
    impl WidgetImpl for TabLayout {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let mut children = Vec::new();
            let mut child = widget.first_child();
            while let Some(tab) = child {
                child = tab.next_sibling();
                children.push(tab);
            }
            let front = self.front.get();
            for index in super::tab_draw_order(children.len(), front) {
                widget.snapshot_child(&children[index], snapshot);
            }
        }
    }
    impl FixedImpl for TabLayout {}

    #[derive(Default)]
    pub struct TabMeasure;
    #[glib::object_subclass]
    impl ObjectSubclass for TabMeasure {
        const NAME: &'static str = "StickiesTabMeasure";
        type Type = super::TabMeasure;
        type ParentType = gtk::LayoutManager;
    }
    impl ObjectImpl for TabMeasure {}
    impl LayoutManagerImpl for TabMeasure {
        fn layout_child_type() -> Option<glib::Type> {
            Some(gtk::FixedLayoutChild::static_type())
        }
        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            _for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let size = if orientation == gtk::Orientation::Horizontal {
                widget.width_request()
            } else {
                widget.height_request()
            }
            .max(0);
            (size, size, -1, -1)
        }
        fn allocate(&self, widget: &gtk::Widget, _width: i32, _height: i32, _baseline: i32) {
            let mut child = widget.first_child();
            while let Some(tab) = child {
                child = tab.next_sibling();
                let layout = self
                    .obj()
                    .layout_child(&tab)
                    .downcast::<gtk::FixedLayoutChild>()
                    .unwrap();
                tab.allocate(
                    tab.width_request(),
                    tab.height_request(),
                    -1,
                    layout.transform(),
                );
            }
        }
    }
}
glib::wrapper! {
    pub struct TabLayout(ObjectSubclass<stacked_tabs::TabLayout>)
        @extends gtk::Fixed, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
glib::wrapper! {
    pub struct TabMeasure(ObjectSubclass<stacked_tabs::TabMeasure>) @extends gtk::LayoutManager;
}

const WIDTH: i32 = 420;
const HEIGHT: i32 = 500;
const SEARCH_MARGIN: i32 = 6;
// Gap between tabs and inset at each end. Only Stacked needs room for the wave.
fn tab_spacing(config: &Config) -> (i32, i32) {
    let s = crate::edge_surface::scale_px;
    match config.tab_layout {
        config::TabLayout::Classic => (s(3), s(4)),
        config::TabLayout::Stacked => (-s(6), s(18)),
    }
}
const TAB_MAGNIFICATION: f64 = 0.24;

// Draw toward the hovered tab from either end. A neighbor must not be trapped
// behind both the hovered tab and a more distant tab. Clicks use the reverse.
fn tab_draw_order(count: usize, front: Option<usize>) -> Vec<usize> {
    let mut order: Vec<_> = (0..count).collect();
    if let Some(front) = front {
        order.sort_by_key(|index| std::cmp::Reverse(index.abs_diff(front)));
    }
    order
}

fn tab_hover_target(index: usize, position: f64, layout: config::TabLayout) -> f64 {
    if !position.is_finite() {
        return 0.;
    }
    if layout == config::TabLayout::Classic {
        return if index == position.round() as usize {
            1.
        } else {
            0.
        };
    }
    let distance = ((index as f64 - position).abs() / 1.5).min(1.);
    (1. + (distance * std::f64::consts::PI).cos()) / 2.
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum EdgeState {
    Dormant,
    Tabs,
    Search,
    Docked(NoteId),
    Reposition,
}

impl EdgeState {
    pub(super) fn is_revealed(self) -> bool {
        self != Self::Dormant
    }
    pub(super) fn is_searching(self) -> bool {
        self == Self::Search
    }
    pub(super) fn is_repositioning(self) -> bool {
        self == Self::Reposition
    }
    pub(super) fn docked_id(self) -> Option<NoteId> {
        if let Self::Docked(id) = self {
            Some(id)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum EdgeEvent {
    Reveal,
    Collapse,
    Search,
    CloseSearch,
    Dock(NoteId),
    CloseDocked,
    Reposition,
    FinishReposition,
    Refresh,
    FocusWindow,
    FocusStrip,
    WindowFocused,
    StripFocused,
    Visibility,
}

#[derive(Clone, Copy)]
struct Policy {
    transient_visible: bool,
    hide_in_fullscreen: bool,
    window_active: bool,
    strip_active: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StripInput {
    Marker,
    Tabs,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Effects {
    marker_visible: bool,
    tabs_visible: bool,
    panel: Option<&'static str>,
    pointer_visible: bool,
    strip_visible: bool,
    window_visible: bool,
    strip_keyboard: KeyboardMode,
    window_keyboard: KeyboardMode,
    strip_input: StripInput,
    panel_input: bool,
    strip_layer: Layer,
    window_layer: Layer,
}

// Save/close checks happen in the coordinator before it submits a transition.
// This function needs no GTK objects or display.
fn transition(state: EdgeState, event: EdgeEvent, policy: Policy) -> (EdgeState, Effects) {
    use EdgeEvent as Event;
    use EdgeState as State;
    let state = match (state, event) {
        (State::Dormant, Event::Reveal) => State::Tabs,
        (State::Dormant | State::Tabs, Event::Collapse) => State::Dormant,
        (State::Dormant | State::Tabs | State::Search, Event::Search) => State::Search,
        (State::Search, Event::CloseSearch) | (State::Docked(_), Event::CloseDocked) => State::Tabs,
        (State::Dormant | State::Tabs | State::Search | State::Docked(_), Event::Dock(id)) => {
            State::Docked(id)
        }
        (State::Dormant | State::Tabs, Event::Reposition) => State::Reposition,
        (State::Reposition, Event::FinishReposition) => State::Dormant,
        _ => state,
    };
    let panel = match state {
        State::Search => Some("search"),
        State::Docked(_) => Some("editor"),
        State::Reposition => Some("reposition"),
        State::Dormant | State::Tabs => None,
    };
    let transient_layer = if policy.hide_in_fullscreen {
        Layer::Top
    } else {
        Layer::Overlay
    };
    let mut effects = Effects {
        marker_visible: state == State::Dormant,
        tabs_visible: state.is_revealed(),
        panel,
        pointer_visible: matches!(state, State::Search),
        strip_visible: policy.transient_visible,
        window_visible: state.docked_id().is_some() || policy.transient_visible,
        strip_keyboard: if state == State::Tabs {
            KeyboardMode::OnDemand
        } else {
            KeyboardMode::None
        },
        window_keyboard: if panel.is_some() {
            KeyboardMode::OnDemand
        } else {
            KeyboardMode::None
        },
        strip_input: if state == State::Dormant {
            StripInput::Marker
        } else {
            StripInput::Tabs
        },
        panel_input: panel.is_some(),
        strip_layer: transient_layer,
        window_layer: if state.docked_id().is_some() {
            Layer::Overlay
        } else {
            transient_layer
        },
    };
    match event {
        Event::FocusWindow if !policy.window_active && effects.window_visible => {
            effects.window_keyboard = KeyboardMode::Exclusive
        }
        Event::FocusStrip if !policy.strip_active && effects.strip_visible => {
            effects.strip_keyboard = KeyboardMode::Exclusive
        }
        Event::WindowFocused => effects.window_keyboard = KeyboardMode::OnDemand,
        Event::StripFocused => effects.strip_keyboard = KeyboardMode::OnDemand,
        _ => (),
    }
    (state, effects)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StripPhase {
    Settled,
    Revealing,
    Collapsing,
}

type TabPaintState = (f32, f32, f32, f64);

pub(super) struct Strip {
    monitor: RefCell<Option<gtk::gdk::Monitor>>,
    monitor_handlers: RefCell<Vec<(glib::Object, glib::SignalHandlerId)>>,
    monitor_list_handler: RefCell<Option<(gtk::gio::ListModel, glib::SignalHandlerId)>>,
    monitor_update: RefCell<Option<glib::SourceId>>,
    layout_update: RefCell<Option<glib::SourceId>>,
    layout_handlers: RefCell<[Vec<(glib::Object, glib::SignalHandlerId)>; 2]>,
    layout_size: Cell<(i32, i32)>,
    recovery_focus: RefCell<Option<(EdgeState, glib::WeakRef<gtk::Widget>)>>,
    search_popup_request: Cell<Option<bool>>,
    search_size_dirty: Cell<bool>,
    search_selection_pending: Cell<bool>,
    search_size: Cell<(i32, i32)>,
    search_placement: Cell<Option<(i32, i32, i32, i32)>>,
    remapping: Cell<bool>,
    monitor_layout_dirty: Cell<bool>,
    monitor_stopped: Cell<bool>,
    pub(super) window: gtk::ApplicationWindow,
    pub(super) root: gtk::Overlay,
    pub(super) strip_window: gtk::ApplicationWindow,
    pub(super) strip_root: gtk::Overlay,
    pub(super) strip_offset: Cell<Option<i32>>,
    pub(super) horizontal_tab_width: Cell<i32>,
    // Tab count and available width that horizontal_tab_width was measured for.
    horizontal_tab_layout: Cell<(i32, i32)>,
    pub(super) reposition_error: gtk::Label,
    pub(super) strip_bounds: Cell<(i32, i32, i32, i32)>,
    pub(super) panel_bounds: Cell<(i32, i32, i32, i32)>,
    pub(super) hit_area: gtk::DrawingArea,
    pub(super) stack: gtk::Stack,
    pub(super) marker: gtk::Box,
    pub(super) marker_bg: gtk::DrawingArea,
    pub(super) tabs: gtk::Box,
    pub(super) edge_search: gtk::SearchEntry,
    search_popover: gtk::Popover,
    search_panel: gtk::Box,
    pub(super) search_results: gtk::ListBox,
    search_scroll: gtk::ScrolledWindow,
    pub(super) search_ids: RefCell<Vec<NoteId>>,
    pub(super) search_create: gtk::Button,
    pub(super) pointer: gtk::DrawingArea,
    pub(super) pointer_origin: Cell<Option<i32>>,
    pub(super) docked: RefCell<Option<Rc<editor::Editor>>>,
    pub(super) docked_offset: Cell<Option<(ScreenEdge, i32)>>,
    delete_toast: gtk::Box,
    undo_delete: gtk::Button,
    close_delete_toast: gtk::Button,
    toast_note: Cell<Option<NoteId>>,
    toast_bounds: Cell<(i32, i32, i32, i32)>,
    toast_timeout: RefCell<Option<glib::SourceId>>,
    toast_motion: motion::Motion,
    toast_generation: Cell<u64>,
    pub(super) cancel_reposition: gtk::Button,
    pub(super) done_reposition: gtk::Button,
    state: Cell<EdgeState>,
    generation: Cell<u64>,
    reveal_armed: Cell<bool>,
    hide_armed: Cell<bool>,
    pub(super) pointer_inside_edge: Cell<bool>,
    pub(super) suppress_reveal_until_settled: Cell<bool>,
    preview_offset: Cell<f64>,
    strip_phase: Cell<StripPhase>,
    pending_motion: Cell<Option<EdgeState>>,
    deferred_hide: Cell<Option<u64>>,
    refresh_pending: Cell<bool>,
    marker_bounds: Cell<(i32, i32, i32, i32)>,
    marker_bg_origin: Cell<(i32, i32)>,
    tab_hover: RefCell<Vec<Rc<motion::FollowSlot>>>,
    tab_hover_driver: motion::FollowDriver,
    tab_paint_cache: RefCell<Vec<Option<TabPaintState>>>,
    strip_motion: motion::Motion,
    panel_motion: motion::Motion,
    outgoing_panel: RefCell<Option<gtk::Widget>>,
    outgoing_origin: Cell<Option<i32>>,
    outgoing_session: RefCell<Option<Rc<crate::note_session::NoteSession>>>,
}

fn usable_monitor(monitor: &gtk::gdk::Monitor) -> bool {
    let geometry = monitor.geometry();
    monitor.is_valid() && geometry.width() > 0 && geometry.height() > 0
}

impl Drop for Strip {
    fn drop(&mut self) {
        self.disconnect_monitors();
    }
}

impl Strip {
    pub(super) fn output_suspended(&self) -> bool {
        self.remapping.get() || !self.monitor.borrow().as_ref().is_some_and(usable_monitor)
    }

    fn cancel_search_popup(&self) {
        self.search_popup_request.set(None);
    }

    fn disconnect_layout(&self, index: usize) {
        for (object, handler) in self.layout_handlers.borrow_mut()[index].drain(..) {
            object.disconnect(handler);
        }
    }

    pub(super) fn disconnect_monitors(&self) {
        self.monitor_stopped.set(true);
        self.cancel_search_popup();
        if let Some(source) = self.layout_update.borrow_mut().take() {
            source.remove();
        }
        for index in 0..2 {
            self.disconnect_layout(index);
        }
        self.recovery_focus.borrow_mut().take();
        if let Some(source) = self.monitor_update.borrow_mut().take() {
            source.remove();
        }
        for (object, handler) in self.monitor_handlers.borrow_mut().drain(..) {
            object.disconnect(handler);
        }
        if let Some((list, handler)) = self.monitor_list_handler.borrow_mut().take() {
            list.disconnect(handler);
        }
    }

    pub(super) fn new(application: &gtk::Application) -> Self {
        let (_, initial) = transition(
            EdgeState::Dormant,
            EdgeEvent::Refresh,
            Policy {
                transient_visible: true,
                hide_in_fullscreen: false,
                window_active: false,
                strip_active: false,
            },
        );
        let window = gtk::ApplicationWindow::builder()
            .application(application)
            .decorated(false)
            .resizable(false)
            .default_width(WIDTH)
            .default_height(HEIGHT)
            .build();
        window.add_css_class("edge-window");
        window.init_layer_shell();
        window.set_namespace(Some("stickies"));
        // Position against the screen bounds used by our clamps, without reserving space.
        window.set_exclusive_zone(-1);
        window.set_keyboard_mode(initial.window_keyboard);
        let strip_window = gtk::ApplicationWindow::builder()
            .application(application)
            .decorated(false)
            .resizable(false)
            .build();
        strip_window.add_css_class("edge-window");
        strip_window.init_layer_shell();
        strip_window.set_namespace(Some("stickies-strip"));
        strip_window.set_exclusive_zone(-1);
        strip_window.set_keyboard_mode(initial.strip_keyboard);
        let monitor = gtk::prelude::WidgetExt::display(&window)
            .monitors()
            .iter::<gtk::gdk::Monitor>()
            .filter_map(Result::ok)
            .find(usable_monitor);
        for window in [&window, &strip_window] {
            window.set_monitor(monitor.as_ref());
            window.set_anchor(Edge::Left, true);
            window.set_anchor(Edge::Top, true);
            window.set_anchor(Edge::Right, false);
            window.set_anchor(Edge::Bottom, false);
        }
        let strip_root = gtk::Overlay::new();
        strip_root.set_child(Some(&gtk::Box::new(gtk::Orientation::Vertical, 0)));
        let root = gtk::Overlay::new();
        // Keep a transparent render node even when the last panel is hidden.
        // An empty snapshot can leave the previous buffer visible on the compositor.
        let hit_area = gtk::DrawingArea::new();
        hit_area.set_halign(gtk::Align::Start);
        hit_area.set_valign(gtk::Align::Start);
        hit_area.set_size_request(1, 1);
        hit_area.set_draw_func(|_, cr, _, _| {
            cr.set_operator(gtk::cairo::Operator::Clear);
            let _ = cr.paint();
        });
        hit_area.add_css_class("hit-area");
        root.set_child(Some(&hit_area));
        let stack = gtk::Stack::new();
        stack.set_hhomogeneous(false);
        stack.set_vhomogeneous(false);
        // Different child sizes must switch together with the Layer Shell allocation.
        stack.set_transition_type(gtk::StackTransitionType::None);
        stack.set_transition_duration(0);
        stack.set_visible(initial.panel.is_some());
        let s = crate::edge_surface::scale_px;
        let tabs = gtk::Box::new(gtk::Orientation::Vertical, s(6));
        tabs.set_visible(initial.tabs_visible);
        root.add_overlay(&stack);
        let search_panel = gtk::Box::new(gtk::Orientation::Vertical, s(6));
        search_panel.add_css_class("edge-search");
        search_panel.set_width_request(s(224));
        let edge_search = gtk::SearchEntry::new();
        edge_search.set_placeholder_text(Some("Search active notes"));
        edge_search.set_hexpand(true);
        search_panel.append(&edge_search);
        let search_results = gtk::ListBox::new();
        search_results.set_activate_on_single_click(true);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::External)
            .propagate_natural_height(false)
            .min_content_height(s(128))
            .max_content_height(s(128))
            .child(&search_results)
            .build();
        // Reserve the full results area for every query. The create action
        // occupies that same space rather than adding another row below it.
        let search_content = gtk::Overlay::new();
        search_content.set_child(Some(&scroll));
        search_panel.append(&search_content);
        let search_create = gtk::Button::with_label("No active notes");
        search_create.add_css_class("edge-create-result");
        search_create.set_valign(gtk::Align::Start);
        search_content.add_overlay(&search_create);
        // Keep the existing panel geometry and motion clock. The native popup
        // supplies outside-click dismissal without treating pointer focus as a click.
        let search_anchor = gtk::Box::new(gtk::Orientation::Vertical, 0);
        stack.add_named(&search_anchor, Some("search"));
        // Paint over the panel border, on the same native surface as the
        // search results. Leave room for the arrow and the Wavy shadow.
        let margin = s(SEARCH_MARGIN);
        search_panel.set_margin_start(margin);
        search_panel.set_margin_end(margin);
        search_panel.set_margin_top(margin);
        search_panel.set_margin_bottom(margin);
        let search_frame = gtk::Overlay::new();
        search_frame.set_child(Some(&search_panel));
        let pointer = gtk::DrawingArea::new();
        pointer.add_css_class("search-pointer");
        pointer.set_can_target(false);
        pointer.set_visible(initial.pointer_visible);
        search_frame.add_overlay(&pointer);
        let search_popover = gtk::Popover::builder()
            .has_arrow(false)
            .autohide(true)
            .position(gtk::PositionType::Bottom)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Start)
            .child(&search_frame)
            .build();
        search_popover.add_css_class("edge-search-popover");
        #[cfg(target_os = "windows")]
        crate::edge_surface::bind_note_popover(&search_popover);
        root.add_overlay(&search_popover);
        stack
            .bind_property("opacity", &search_popover, "opacity")
            .sync_create()
            .build();
        let reposition_panel = gtk::Box::new(gtk::Orientation::Vertical, s(12));
        reposition_panel.add_css_class("edge-search");
        reposition_panel.set_width_request(s(240));
        let instruction = gtk::Label::new(Some("Drag the strip along the edge."));
        instruction.set_wrap(true);
        reposition_panel.append(&instruction);
        let reposition_error = gtk::Label::new(None);
        reposition_error.set_wrap(true);
        reposition_error.set_max_width_chars(28);
        reposition_error.add_css_class("save-error");
        reposition_error.set_visible(false);
        reposition_panel.append(&reposition_error);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, s(8));
        let cancel_reposition = gtk::Button::with_label("Cancel");
        let done_reposition = gtk::Button::with_label("Done");
        for button in [&cancel_reposition, &done_reposition] {
            button.set_hexpand(true);
            actions.append(button);
        }
        reposition_panel.append(&actions);
        stack.add_named(&reposition_panel, Some("reposition"));
        let marker = gtk::Box::new(gtk::Orientation::Vertical, s(6));
        marker.add_css_class("edge-marker");

        marker.set_can_target(false);
        let marker_bg = gtk::DrawingArea::new();
        marker_bg.set_can_target(false);
        marker_bg.set_halign(gtk::Align::Start);
        marker_bg.set_valign(gtk::Align::Start);
        marker_bg.set_visible(false);
        marker
            .bind_property("opacity", &marker_bg, "opacity")
            .sync_create()
            .build();
        strip_root.add_overlay(&marker_bg);
        strip_root.add_overlay(&marker);
        strip_root.add_overlay(&tabs);
        let delete_toast = gtk::Box::new(gtk::Orientation::Horizontal, s(8));
        delete_toast.add_css_class("edge-delete-toast");
        delete_toast.set_halign(gtk::Align::Start);
        delete_toast.set_valign(gtk::Align::Start);
        delete_toast.append(&gtk::Label::new(Some("Note deleted")));
        let toast_actions = gtk::Box::new(gtk::Orientation::Horizontal, s(4));
        toast_actions.set_valign(gtk::Align::Center);
        let undo_delete = gtk::Button::with_label("Undo");
        let close_delete_toast = gtk::Button::new();
        close_delete_toast.add_css_class("toast-close");
        close_delete_toast.set_child(Some(&ui_assets::sized_image("close", 10)));
        close_delete_toast.set_tooltip_text(Some("Dismiss"));
        close_delete_toast.update_property(&[gtk::accessible::Property::Label("Dismiss")]);
        close_delete_toast.set_valign(gtk::Align::Center);
        toast_actions.append(&undo_delete);
        toast_actions.append(&close_delete_toast);
        delete_toast.append(&toast_actions);
        delete_toast.set_visible(false);
        delete_toast.set_opacity(0.);
        strip_root.add_overlay(&delete_toast);
        // CSS ancestry must exist before the first layout measurement.
        strip_window.set_child(Some(&strip_root));
        window.set_child(Some(&root));
        Self {
            monitor: RefCell::new(monitor),
            monitor_handlers: RefCell::new(Vec::new()),
            monitor_list_handler: RefCell::new(None),
            monitor_update: RefCell::new(None),
            layout_update: RefCell::new(None),
            layout_handlers: RefCell::new([Vec::new(), Vec::new()]),
            layout_size: Cell::new((0, 0)),
            recovery_focus: RefCell::new(None),
            search_popup_request: Cell::new(None),
            search_size_dirty: Cell::new(true),
            search_selection_pending: Cell::new(false),
            search_size: Cell::new((s(224), 1)),
            search_placement: Cell::new(None),
            remapping: Cell::new(false),
            monitor_layout_dirty: Cell::new(false),
            monitor_stopped: Cell::new(false),
            window,
            root,
            strip_window,
            strip_root,
            strip_offset: Cell::new(None),
            horizontal_tab_width: Cell::new(0),
            horizontal_tab_layout: Cell::new((0, 0)),
            reposition_error,
            strip_bounds: Cell::new((0, 0, 0, 0)),
            panel_bounds: Cell::new((0, 0, 0, 0)),
            hit_area,
            stack,
            marker,
            marker_bg,
            tabs,
            edge_search,
            search_popover,
            search_panel,
            search_results,
            search_scroll: scroll,
            search_ids: RefCell::new(Vec::new()),
            search_create,
            pointer,
            pointer_origin: Cell::new(None),
            docked: RefCell::new(None),
            docked_offset: Cell::new(None),
            delete_toast,
            undo_delete,
            close_delete_toast,
            toast_note: Cell::new(None),
            toast_bounds: Cell::new((0, 0, 0, 0)),
            toast_timeout: RefCell::new(None),
            toast_motion: motion::Motion::new(0.),
            toast_generation: Cell::new(0),
            cancel_reposition,
            done_reposition,
            state: Cell::new(EdgeState::Dormant),
            generation: Cell::new(0),
            reveal_armed: Cell::new(false),
            hide_armed: Cell::new(false),
            pointer_inside_edge: Cell::new(false),
            suppress_reveal_until_settled: Cell::new(false),
            preview_offset: Cell::new(0.),
            strip_phase: Cell::new(StripPhase::Settled),
            pending_motion: Cell::new(None),
            deferred_hide: Cell::new(None),
            refresh_pending: Cell::new(false),
            marker_bounds: Cell::new((0, 0, 0, 0)),
            marker_bg_origin: Cell::new((0, 0)),
            tab_hover: RefCell::new(Vec::new()),
            tab_hover_driver: motion::FollowDriver::new(),
            tab_paint_cache: RefCell::new(Vec::new()),
            strip_motion: motion::Motion::new(0.),
            panel_motion: motion::Motion::new(0.),
            outgoing_panel: RefCell::new(None),
            outgoing_origin: Cell::new(None),
            outgoing_session: RefCell::new(None),
        }
    }
    pub(super) fn state(&self) -> EdgeState {
        self.state.get()
    }
    pub(super) fn reposition_offset(&self) -> Option<f64> {
        self.state()
            .is_repositioning()
            .then(|| self.preview_offset.get())
    }
    pub(super) fn cancel_timers(&self) -> u64 {
        self.reveal_armed.set(false);
        self.hide_armed.set(false);
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        generation
    }
    fn policy(&self, config: &Config, dnd: bool) -> Policy {
        Policy {
            transient_visible: !(config.hide_in_dnd && dnd),
            hide_in_fullscreen: config.hide_in_fullscreen,
            window_active: self.window.is_active(),
            strip_active: self.strip_window.is_active(),
        }
    }
    fn effects(&self, config: &Config, dnd: bool) -> Effects {
        transition(self.state(), EdgeEvent::Refresh, self.policy(config, dnd)).1
    }
    fn apply(&self, effects: Effects) {
        let moving = self.strip_phase.get() != StripPhase::Settled;
        let show_marker = effects.marker_visible || moving;
        self.marker.set_visible(show_marker);
        self.marker_bg
            .set_visible(show_marker && self.marker.has_css_class("dot-capsule"));
        self.tabs.set_visible(effects.tabs_visible || moving);
        if let Some(panel) = effects.panel {
            self.stack.set_visible_child_name(panel);
        }
        let outgoing = self.outgoing_panel.borrow().is_some();
        let retiring_search =
            self.outgoing_panel.borrow().as_ref() == self.stack.child_by_name("search").as_ref();
        if effects.panel != Some("search") && !retiring_search {
            self.search_popover.popdown();
        }
        self.stack.set_visible(effects.panel.is_some() || outgoing);
        self.pointer
            .set_visible(effects.pointer_visible || retiring_search);
        self.tabs.set_sensitive(effects.panel != Some("reposition"));
        self.strip_root
            .set_cursor_from_name((effects.panel == Some("reposition")).then_some("grab"));
        self.strip_window
            .set_layer(if self.toast_note.get().is_some() {
                Layer::Overlay
            } else {
                effects.strip_layer
            });
        self.window.set_layer(effects.window_layer);
        self.strip_window.set_keyboard_mode(effects.strip_keyboard);
        self.window.set_keyboard_mode(effects.window_keyboard);
    }
}

impl Ui {
    // Use the sizes that build the strip, before hidden children have their first
    // allocation. Native button padding must not become the reveal's geometry.
    fn strip_size(&self) -> (i32, i32) {
        let horizontal = matches!(
            self.config.borrow().edge,
            ScreenEdge::Top | ScreenEdge::Bottom
        );
        let fixed = self.edge.tabs.first_child().and_downcast::<gtk::Fixed>();
        let (fw, fh) = fixed.as_ref().map_or((0, 0), |fixed| {
            (fixed.width_request(), fixed.height_request())
        });
        let mut widths = Vec::new();
        let mut heights = Vec::new();
        let group = self.edge.tabs.last_child();
        let mut child = group.as_ref().and_then(|group| group.first_child());
        while let Some(button) = child {
            widths.push(button.width_request());
            heights.push(button.height_request());
            child = button.next_sibling();
        }
        let gap = group
            .and_downcast::<gtk::Box>()
            .map_or(0, |group| group.spacing())
            * (widths.len() as i32 - 1).max(0);
        let group_gap = if fixed.is_some() {
            self.edge.tabs.spacing()
        } else {
            0
        };
        if horizontal {
            (
                fw + group_gap + widths.iter().sum::<i32>() + gap,
                fh.max(heights.into_iter().max().unwrap_or(0)),
            )
        } else {
            (
                fw.max(widths.into_iter().max().unwrap_or(0)),
                fh + group_gap + heights.iter().sum::<i32>() + gap,
            )
        }
    }
    #[cfg(test)]
    pub(super) fn edge_motion_running(&self) -> bool {
        self.edge.strip_phase.get() != StripPhase::Settled
            || self.edge.panel_motion.is_running()
            || self.edge.stack.is_transition_running()
    }
    fn motion_enabled(&self) -> bool {
        !self.config.borrow().reduced_motion
            && gtk::Settings::default().is_some_and(|settings| settings.is_gtk_enable_animations())
    }
    fn note_switching(&self) -> bool {
        self.edge.stack.child_by_name("outgoing-editor").is_some()
    }
    pub(super) fn begin_note_switch(&self, outgoing: &gtk::Widget) {
        self.finish_panel_motion();
        self.edge.stack.page(outgoing).set_name("outgoing-editor");
        self.edge.outgoing_panel.replace(Some(outgoing.clone()));
        // The old view has passed its save/release guards. It remains only for
        // the stack's crossfade and must not accept input while retiring.
        outgoing.set_can_target(false);
    }
    pub(super) fn finish_note_switch(&self) {
        if self.note_switching() {
            self.finish_panel_motion();
        }
    }
    fn prepare_motion(self: &Rc<Self>, previous: EdgeState, state: EdgeState) {
        let enabled = self.motion_enabled();
        match (previous, state) {
            (EdgeState::Dormant, EdgeState::Tabs) if enabled => {
                self.edge.strip_phase.set(StripPhase::Revealing)
            }
            (EdgeState::Tabs, EdgeState::Dormant) if enabled => {
                self.edge.strip_phase.set(StripPhase::Collapsing)
            }
            _ => self.finish_strip_motion(),
        }
        if matches!(
            (previous, state),
            (EdgeState::Docked(_), EdgeState::Docked(_))
        ) && self.note_switching()
        {
            // Keep the sheet opaque and stationary while GtkStack blends its
            // two children. The panel clock releases the outgoing child.
            self.edge.panel_motion.jump(0.);
            self.edge.stack.set_opacity(1.);
            self.edge.stack.set_transition_duration(motion::PANEL_MS);
            self.edge.stack.set_transition_type(if enabled {
                gtk::StackTransitionType::Crossfade
            } else {
                gtk::StackTransitionType::None
            });
        } else if matches!(previous, EdgeState::Docked(_) | EdgeState::Search)
            && state == EdgeState::Tabs
        {
            self.edge.panel_motion.cancel();
            self.edge
                .outgoing_origin
                .set(self.edge.pointer_origin.get());
            self.edge
                .outgoing_panel
                .replace(self.edge.stack.visible_child());
            self.edge.outgoing_session.replace(
                previous
                    .docked_id()
                    .and_then(|id| self.sessions.borrow().get(&id).and_then(Weak::upgrade)),
            );
            if !enabled {
                self.finish_panel_motion();
            }
        } else if previous == EdgeState::Tabs
            && state == EdgeState::Search
            && enabled
            && self
                .edge
                .outgoing_panel
                .borrow()
                .as_ref()
                .is_some_and(|outgoing| {
                    self.edge.stack.child_by_name("search").as_ref() == Some(outgoing)
                })
        {
            // Reopening the same child reverses its fade from the painted value.
            self.edge.panel_motion.cancel();
            self.edge.outgoing_panel.borrow_mut().take();
            self.edge.outgoing_session.borrow_mut().take();
            self.edge.outgoing_origin.set(None);
        } else {
            self.finish_panel_motion();
            if matches!(state, EdgeState::Docked(_) | EdgeState::Search) && enabled {
                self.edge.panel_motion.jump(0.);
                self.edge.stack.set_opacity(0.);
            }
        }
    }
    fn animate_transition(self: &Rc<Self>, state: EdgeState) {
        if self.edge.strip_phase.get() != StripPhase::Settled {
            self.animate_strip();
        }
        if self.note_switching() {
            if !self.motion_enabled()
                || !self.edge.stack.is_mapped()
                || !self.edge.stack.is_transition_running()
            {
                self.finish_panel_motion();
            }
            return;
        }
        if matches!(state, EdgeState::Docked(_) | EdgeState::Search)
            || self.edge.outgoing_panel.borrow().is_some()
        {
            let to = if matches!(state, EdgeState::Docked(_) | EdgeState::Search) {
                1.
            } else {
                0.
            };
            let update = Rc::downgrade(self);
            let done = Rc::downgrade(self);
            self.edge.panel_motion.animate(
                &self.edge.window,
                to,
                motion::PANEL_MS,
                self.motion_enabled(),
                move |value| {
                    if let Some(ui) = update.upgrade()
                        && !ui.note_switching()
                    {
                        ui.edge.stack.set_opacity(value);
                    }
                },
                move || {
                    if let Some(ui) = done.upgrade() {
                        ui.finish_panel_motion();
                    }
                },
            );
        }
    }
    fn paint_tab(
        fixed: &gtk::Fixed,
        tab: &gtk::Widget,
        config: &Config,
        index: usize,
        progress: f64,
        hovers: &[Rc<motion::FollowSlot>],
        cache: &mut Option<TabPaintState>,
    ) {
        let (gap, inset) = tab_spacing(config);
        let stacked = config.tab_layout == config::TabLayout::Stacked;
        let edge = config.edge;
        let (length, depth) = if matches!(edge, ScreenEdge::Top | ScreenEdge::Bottom) {
            (tab.width_request(), fixed.height_request())
        } else {
            (tab.height_request(), fixed.width_request())
        };
        // Derive spacing from painted sizes, never from the raw pointer. The
        // stack keeps its overlap while growing around its fixed center.
        let spread: f64 = if stacked {
            hovers
                .iter()
                .enumerate()
                .map(|(i, hover)| {
                    let direction = match i.cmp(&index) {
                        std::cmp::Ordering::Less => 1.,
                        std::cmp::Ordering::Equal => 0.,
                        std::cmp::Ordering::Greater => -1.,
                    };
                    direction * hover.value() * TAB_MAGNIFICATION * f64::from(length) / 2.
                })
                .sum()
        } else {
            0.
        };
        let inset = inset as f32 + spread as f32;
        let distance = (f64::from(depth) * (1. - progress)) as f32;
        let hover = hovers.get(index).map_or(0., |hover| hover.value());
        let is_active = tab.has_css_class("current-note");
        let pull_pad = if stacked {
            0.
        } else {
            crate::edge_surface::scale_px(4) as f32
        };
        let pull = if is_active {
            pull_pad
        } else {
            pull_pad * hover as f32
        };
        let (x, y) = match edge {
            ScreenEdge::Left => (
                -distance + pull - pull_pad,
                inset + index as f32 * (tab.height_request() + gap) as f32,
            ),
            ScreenEdge::Right => (
                distance - pull,
                inset + index as f32 * (tab.height_request() + gap) as f32,
            ),
            ScreenEdge::Top => (
                inset + index as f32 * (tab.width_request() + gap) as f32,
                -distance + pull - pull_pad,
            ),
            ScreenEdge::Bottom => (
                inset + index as f32 * (tab.width_request() + gap) as f32,
                distance - pull,
            ),
        };
        let (width, height) = (tab.width_request() as f32, tab.height_request() as f32);
        let (cx, cy) = match edge {
            ScreenEdge::Left => (0., height / 2.),
            ScreenEdge::Right => (width, height / 2.),
            ScreenEdge::Top => (width / 2., 0.),
            ScreenEdge::Bottom => (width / 2., height),
        };
        let scale = if stacked {
            (1. + TAB_MAGNIFICATION * hover) as f32
        } else {
            1.
        };
        let prev = *cache;
        let transform_changed = prev.is_none_or(|(px, py, ps, _)| {
            (x - px).abs() > 1e-4 || (y - py).abs() > 1e-4 || (scale - ps).abs() > 1e-4
        });
        let opacity_changed = prev.is_none_or(|(_, _, _, po)| (progress - po).abs() > 1e-4);
        if transform_changed {
            let transform = gtk::gsk::Transform::new()
                .translate(&gtk::graphene::Point::new(x, y))
                .translate(&gtk::graphene::Point::new(cx, cy))
                .scale(scale, scale)
                .translate(&gtk::graphene::Point::new(-cx, -cy));
            fixed.set_child_transform(tab, Some(&transform));
        }
        if opacity_changed {
            tab.set_opacity(progress);
        }
        *cache = Some((x, y, scale, progress));
    }
    fn animate_tab_hovers(self: &Rc<Self>, targets: &[f64]) {
        let slots = self.edge.tab_hover.borrow().clone();
        let enabled = self.motion_enabled() && !self.edge.state().is_repositioning();
        let weak = Rc::downgrade(self);
        self.edge.tab_hover_driver.set_targets(
            &self.edge.strip_window,
            &slots,
            targets,
            enabled,
            move || {
                if let Some(ui) = weak.upgrade() {
                    ui.paint_hover_tabs();
                }
            },
        );
    }
    fn paint_hover_tabs(&self) {
        let Some(fixed) = self.edge.tabs.first_child().and_downcast::<gtk::Fixed>() else {
            return;
        };
        let hovers = self.edge.tab_hover.borrow();
        let mut caches = self.edge.tab_paint_cache.borrow_mut();
        if caches.len() != hovers.len() {
            caches.resize(hovers.len(), None);
        }
        let layout = fixed.downcast_ref::<TabLayout>().unwrap().imp();
        if !layout.pointer.get().is_finite() && hovers.iter().all(|hover| hover.value() == 0.) {
            layout.front.set(None);
            fixed.queue_draw();
        }
        let config = self.config.borrow();
        let progress = self.edge.strip_motion.value();
        let mut child = fixed.first_child();
        for index in 0..hovers.len() {
            let Some(tab) = child else { break };
            child = tab.next_sibling();
            Self::paint_tab(
                &fixed,
                &tab,
                &config,
                index,
                progress,
                &hovers,
                &mut caches[index],
            );
        }
    }
    fn finish_hover_motion(self: &Rc<Self>) {
        self.edge.tab_hover_driver.cancel();
        if let Some(fixed) = self.edge.tabs.first_child().and_downcast::<TabLayout>() {
            let position =
                if self.edge.state().is_revealed() && !self.edge.state().is_repositioning() {
                    fixed.imp().pointer.get()
                } else {
                    fixed.imp().pointer.set(f64::NAN);
                    f64::NAN
                };
            for (index, hover) in self.edge.tab_hover.borrow().iter().enumerate() {
                hover.jump(tab_hover_target(
                    index,
                    position,
                    self.config.borrow().tab_layout,
                ));
            }
            self.paint_hover_tabs();
        }
    }
    fn paint_strip(&self, progress: f64) {
        self.paint_hover_tabs();
        self.edge.marker.set_opacity(1. - progress);
        if let Some(utilities) = self.edge.tabs.last_child() {
            utilities.set_opacity(progress);
        }
    }
    fn animate_strip(self: &Rc<Self>) {
        let revealing = self.edge.strip_phase.get() == StripPhase::Revealing;
        let update = Rc::downgrade(self);
        let done = Rc::downgrade(self);
        self.edge.strip_motion.animate(
            &self.edge.strip_window,
            if revealing { 1. } else { 0. },
            if revealing {
                motion::REVEAL_MS
            } else {
                motion::COLLAPSE_MS
            },
            self.motion_enabled(),
            move |progress| {
                if let Some(ui) = update.upgrade() {
                    ui.paint_strip(progress);
                }
            },
            move || {
                if let Some(ui) = done.upgrade() {
                    ui.finish_strip_motion();
                }
            },
        );
    }
    fn finish_strip_motion(self: &Rc<Self>) {
        let revealed = self.edge.state().is_revealed();
        let progress = if revealed { 1. } else { 0. };
        self.edge.strip_phase.set(StripPhase::Settled);
        if !revealed || self.edge.state().is_repositioning() {
            self.edge.tab_hover_driver.cancel();
            for hover in self.edge.tab_hover.borrow().iter() {
                hover.jump(0.);
            }
            if let Some(fixed) = self.edge.tabs.first_child().and_downcast::<TabLayout>() {
                fixed.imp().pointer.set(f64::NAN);
                fixed.imp().front.set(None);
                fixed.queue_draw();
            }
        }
        self.edge.strip_motion.jump(progress);
        self.paint_strip(progress);
        self.edge.marker.set_visible(!revealed);
        self.edge
            .marker_bg
            .set_visible(!revealed && self.edge.marker.has_css_class("dot-capsule"));
        self.edge.tabs.set_visible(revealed);
        if !revealed {
            self.edge.strip_bounds.set(self.edge.marker_bounds.get());
            self.edge.strip_offset.set(None);
            self.edge.suppress_reveal_until_settled.set(false);
        }
        self.set_input();
        if self.edge.refresh_pending.get() {
            self.refresh_tabs();
        }
        if let Some(generation) = self.edge.deferred_hide.take()
            && self.edge.generation.get() == generation
            && revealed
        {
            self.arm_hide(generation);
        }
    }
    pub(super) fn finish_panel_motion(&self) {
        self.edge.panel_motion.cancel();
        let outgoing = self.edge.outgoing_panel.borrow_mut().take();
        self.edge
            .stack
            .set_transition_type(gtk::StackTransitionType::None);
        if let Some(outgoing) = outgoing
            && (self.edge.stack.child_by_name("editor").as_ref() == Some(&outgoing)
                || self.edge.stack.child_by_name("outgoing-editor").as_ref() == Some(&outgoing))
        {
            self.edge.stack.remove(&outgoing);
        }
        self.edge.outgoing_session.borrow_mut().take();
        self.edge.outgoing_origin.set(None);
        let effects = self.edge.effects(&self.config.borrow(), self.dnd.get());
        let opacity = if effects.panel.is_some() { 1. } else { 0. };
        self.edge.panel_motion.jump(opacity);
        self.edge.stack.set_opacity(opacity);
        self.edge.stack.set_visible(effects.panel.is_some());
        if !self.edge.state().is_searching() {
            self.edge.search_popover.popdown();
        }
        self.edge.pointer.set_visible(effects.pointer_visible);
        if effects.pointer_visible {
            self.edge.pointer.queue_draw();
        }
        if effects.panel.is_none() {
            self.edge.hit_area.queue_draw();
        }
    }
    fn clear_tab_hover(self: &Rc<Self>) {
        if let Some(fixed) = self.edge.tabs.first_child().and_downcast::<TabLayout>()
            && fixed.imp().pointer.get().is_finite()
        {
            fixed.imp().pointer.set(f64::NAN);
            fixed.queue_draw();
            let count = self.edge.tab_hover.borrow().len();
            self.animate_tab_hovers(&vec![0.; count]);
        }
    }
    pub(super) fn finish_edge_motion(self: &Rc<Self>) {
        self.edge.pending_motion.set(None);
        self.finish_strip_motion();
        self.finish_hover_motion();
        self.finish_panel_motion();
    }
    fn resize_docked(
        self: &Rc<Self>,
        editor: &editor::Editor,
        (width, height): (i32, i32),
        dx: i32,
        dy: i32,
    ) {
        let s = crate::edge_surface::scale_px;
        let edge = self.config.borrow().edge;
        let (dx, dy) = match edge {
            ScreenEdge::Right => (-dx, dy),
            ScreenEdge::Bottom => (-dx, -dy),
            _ => (dx, dy),
        };
        let (max_width, max_height) = self.note_limits();
        // The drag delta is relative to the start, but the offset already
        // includes earlier updates. Anchor to the current right edge.
        let right = match self.edge.docked_offset.get() {
            Some((ScreenEdge::Bottom, x)) if edge == ScreenEdge::Bottom => {
                Some(x + editor.docked_size().0)
            }
            _ => None,
        };
        let max_width = right.unwrap_or(max_width).min(max_width);
        editor.set_docked_size(
            (width + dx).clamp(s(editor::MIN_WIDTH), max_width.max(s(editor::MIN_WIDTH))),
            (height + dy).clamp(s(editor::MIN_HEIGHT), max_height.max(s(editor::MIN_HEIGHT))),
        );
        if let Some(right) = right {
            self.edge
                .docked_offset
                .set(Some((edge, right - editor.docked_size().0)));
        }
        self.place_edge();
    }
    pub(super) fn configure_docked_editor(self: &Rc<Self>, editor: &Rc<editor::Editor>) {
        let s = crate::edge_surface::scale_px;
        editor.set_docked_size(s(editor::WIDTH), s(editor::HEIGHT));
        #[cfg(target_os = "linux")]
        {
            let drag = gtk::GestureDrag::new();
            drag.set_button(1);
            drag.set_propagation_phase(gtk::PropagationPhase::Capture);
            let start = Rc::new(Cell::new((s(editor::WIDTH), s(editor::HEIGHT))));
            let pointer_start = Rc::new(Cell::new((0., 0.)));
            let initial = start.clone();
            let initial_pointer = pointer_start.clone();
            let weak = Rc::downgrade(self);
            let weak_editor = Rc::downgrade(editor);
            drag.connect_drag_begin(move |gesture, _, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                if let Some(editor) = weak_editor.upgrade()
                    && let Some(ui) = weak.upgrade()
                    && let Some(pointer) = ui.docked_pointer(gesture)
                {
                    initial.set(editor.docked_size());
                    initial_pointer.set(pointer);
                    editor.activity();
                }
            });
            let weak = Rc::downgrade(self);
            let weak_editor = Rc::downgrade(editor);
            drag.connect_drag_update(move |gesture, _, _| {
                if let Some(ui) = weak.upgrade()
                    && let Some(editor) = weak_editor.upgrade()
                    && let Some((x, y)) = ui.docked_pointer(gesture)
                {
                    let (start_x, start_y) = pointer_start.get();
                    let (dx, dy) = (x - start_x, y - start_y);
                    ui.resize_docked(&editor, start.get(), dx as i32, dy as i32);
                }
            });
            editor.resize.add_controller(drag);
        }
        #[cfg(target_os = "windows")]
        {
            let begin_editor = Rc::downgrade(editor);
            let update_ui = Rc::downgrade(self);
            let update_editor = Rc::downgrade(editor);
            crate::edge_surface::connect_resize_drag(
                &editor.resize,
                &self.edge.window,
                move || {
                    if let Some(editor) = begin_editor.upgrade() {
                        editor.activity();
                        editor.docked_size()
                    } else {
                        (s(editor::WIDTH), s(editor::HEIGHT))
                    }
                },
                move |width, height, dx, dy| {
                    if let (Some(ui), Some(editor)) = (update_ui.upgrade(), update_editor.upgrade())
                    {
                        editor.activity();
                        ui.resize_docked(&editor, (width, height), dx, dy);
                    }
                },
            );
        }
        let weak = Rc::downgrade(self);
        editor.connect_size_changed(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_input();
            }
        });
    }
    fn watch_selected_monitor(self: &Rc<Self>) {
        for (object, handler) in self.edge.monitor_handlers.borrow_mut().drain(..) {
            object.disconnect(handler);
        }
        let Some(monitor) = self.edge.monitor.borrow().clone() else {
            return;
        };
        for property in ["geometry", "scale-factor", "scale"] {
            // Fractional scale is a property on GTK 4.14+. Keep the GTK 4.10 floor.
            if monitor.find_property(property).is_none() {
                continue;
            }
            let weak = Rc::downgrade(self);
            let handler = monitor.connect_notify_local(Some(property), move |_, _| {
                if let Some(ui) = weak.upgrade() {
                    ui.queue_monitor_update(true);
                }
            });
            self.edge
                .monitor_handlers
                .borrow_mut()
                .push((monitor.clone().upcast(), handler));
        }
        let weak = Rc::downgrade(self);
        let handler = monitor.connect_invalidate(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.queue_monitor_update(false);
            }
        });
        self.edge
            .monitor_handlers
            .borrow_mut()
            .push((monitor.upcast(), handler));
    }

    fn queue_monitor_update(self: &Rc<Self>, layout_changed: bool) {
        if self.edge.monitor_stopped.get() {
            return;
        }
        self.edge
            .monitor_layout_dirty
            .set(self.edge.monitor_layout_dirty.get() || layout_changed);
        if self.edge.monitor_update.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        self.edge
            .monitor_update
            .replace(Some(glib::idle_add_local_once(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.edge.monitor_update.borrow_mut().take();
                    ui.recover_monitor();
                }
            })));
    }

    fn recover_monitor(self: &Rc<Self>) {
        let monitors = gtk::prelude::WidgetExt::display(&self.edge.window).monitors();
        let available: Vec<_> = monitors
            .iter::<gtk::gdk::Monitor>()
            .filter_map(Result::ok)
            .filter(usable_monitor)
            .collect();
        let previous = self.edge.monitor.borrow().clone();
        let selected = previous
            .as_ref()
            .filter(|monitor| available.contains(monitor))
            .cloned()
            .or_else(|| available.first().cloned());
        let changed = previous != selected;
        let layout_changed = self.edge.monitor_layout_dirty.replace(false);
        if !changed && !layout_changed && !self.edge.remapping.get() {
            return;
        }

        if changed || selected.is_none() || self.edge.remapping.get() {
            self.edge.cancel_search_popup();
        }
        self.edge.cancel_timers();
        self.finish_edge_motion();
        // Keep widget focus locally. Never issue an exclusive keyboard request
        // merely because an output changed, even if another app took focus meanwhile.
        if !self.edge.remapping.get() && changed && self.edge.window.is_active() {
            self.edge.recovery_focus.replace(
                gtk::prelude::GtkWindowExt::focus(&self.edge.window)
                    .map(|focus| (self.edge.state(), focus.downgrade())),
            );
        }
        if changed || selected.is_none() || self.edge.remapping.get() {
            self.edge.remapping.set(true);
            self.edge.search_popover.popdown();
            self.edge.window.set_visible(false);
            self.edge.strip_window.set_visible(false);
        }
        self.edge.monitor.replace(selected.clone());
        if changed {
            self.watch_selected_monitor();
            // Both are hidden while their outputs change. No compositor-chosen
            // output is used during a temporary gap in the monitor list.
            self.edge.window.set_monitor(selected.as_ref());
            self.edge.strip_window.set_monitor(selected.as_ref());
        }
        if selected.is_none() {
            if let Some(source) = self.edge.layout_update.borrow_mut().take() {
                source.remove();
            }
            return;
        }
        self.edge.search_size_dirty.set(true);
        self.refresh_tabs_inner(false);
        self.transition_edge(EdgeEvent::Visibility);
        self.queue_edge_layout();
        // Canceling the timers above also dropped a pending collapse. Tabs that
        // stay revealed must still hide once the pointer is outside the edge.
        self.schedule_idle_tabs_hide();
    }

    // One idle pass per burst of content/configure/allocation events. A pass
    // never schedules itself; subsequent work requires an actual layout change.
    fn queue_edge_layout(self: &Rc<Self>) {
        if self.edge.monitor_stopped.get() || self.edge.layout_update.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        self.edge
            .layout_update
            .replace(Some(glib::idle_add_local_once(move || {
                let Some(ui) = weak.upgrade() else { return };
                ui.edge.layout_update.borrow_mut().take();
                if !ui
                    .edge
                    .monitor
                    .borrow()
                    .as_ref()
                    .is_some_and(usable_monitor)
                {
                    return;
                }
                ui.apply_edge_classes(&ui.config.borrow());
                if ui.edge.state().is_searching() && ui.edge.search_size_dirty.replace(false) {
                    ui.measure_edge_search();
                }
                let size = ui.note_limits();
                if ui.edge.layout_size.replace(size) != size {
                    ui.refresh_tabs_inner(false);
                } else {
                    ui.place_edge();
                }
                if ui.edge.remapping.get()
                    && ui.edge.monitor_update.borrow().is_none()
                    && ui.edge_allocation_ready()
                {
                    ui.edge.remapping.set(false);
                    if let Some(editor) = ui.edge.docked.borrow().as_ref() {
                        editor.activity();
                    }
                    if ui.edge.state().is_searching() {
                        ui.edge.search_popup_request.set(Some(false));
                    }
                    let focus = ui.edge.recovery_focus.borrow_mut().take();
                    if let Some((state, focus)) = focus
                        && ui.edge.state() == state
                        && let Some(focus) = focus.upgrade()
                        && focus.is_ancestor(&ui.edge.root)
                    {
                        gtk::prelude::GtkWindowExt::set_focus(&ui.edge.window, Some(&focus));
                    }
                }
                if ui.edge.state().is_searching()
                    && !ui.edge.output_suspended()
                    && let Some(request_focus) = ui.edge.search_popup_request.get()
                    && ui.popup_edge_search(request_focus)
                {
                    ui.edge.search_popup_request.set(None);
                }
            })));
    }

    fn measure_edge_search(&self) {
        // The results area always reserves 128 logical pixels, including when
        // the create action is shown. Query changes do not change panel size.
        let (_, width, _, _) = self
            .edge
            .search_panel
            .measure(gtk::Orientation::Horizontal, -1);
        let (_, height, _, _) = self
            .edge
            .search_panel
            .measure(gtk::Orientation::Vertical, width);
        self.edge.search_size.set((width, height));
    }

    fn edge_allocation_ready(&self) -> bool {
        let (width, height) = self.note_limits();
        [
            (&self.edge.window, &self.edge.root),
            (&self.edge.strip_window, &self.edge.strip_root),
        ]
        .into_iter()
        .all(|(window, root)| {
            !window.is_visible()
                || (window.is_mapped()
                    && window.surface().is_some_and(|surface| {
                        // Oversized minimum layouts are allowed, but the native parent
                        // must agree with its widget allocation before a popup is mapped.
                        root.width() >= width.saturating_sub(2)
                            && root.height() >= height.saturating_sub(2)
                            && surface.width() == root.width()
                            && surface.height() == root.height()
                    }))
        })
    }

    pub(super) fn connect_edge(self: &Rc<Self>) {
        let monitors = gtk::prelude::WidgetExt::display(&self.edge.window).monitors();
        let weak = Rc::downgrade(self);
        let handler = monitors.connect_items_changed(move |_, _, _, _| {
            if let Some(ui) = weak.upgrade() {
                ui.queue_monitor_update(false);
            }
        });
        self.edge
            .monitor_list_handler
            .replace(Some((monitors, handler)));
        self.watch_selected_monitor();
        // Older gtk4-layer-shell releases forward compositor closure to GTK.
        // Output removal must not destroy the editor or either strip window.
        for window in [&self.edge.window, &self.edge.strip_window] {
            let weak = Rc::downgrade(self);
            window.connect_close_request(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.queue_monitor_update(false);
                }
                glib::Propagation::Stop
            });
        }

        let weak = Rc::downgrade(self);
        self.edge.undo_delete.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade()
                && let Some(id) = ui.edge.toast_note.get()
            {
                match ui.storage.undo_delete(id) {
                    Ok(()) => {
                        ui.finish_change(id, crate::manager::ManagerChange::Restore);
                        ui.hide_delete_toast();
                    }
                    Err(error) => ui.error(&format!("Could not undo deletion: {error}")),
                }
            }
        });
        {
            let weak = Rc::downgrade(self);
            self.edge.close_delete_toast.connect_clicked(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.hide_delete_toast();
                }
            });
            let hover = gtk::EventControllerMotion::new();
            let weak_enter = Rc::downgrade(self);
            hover.connect_enter(move |_, _, _| {
                if let Some(ui) = weak_enter.upgrade()
                    && let Some(timer) = ui.edge.toast_timeout.borrow_mut().take()
                {
                    timer.remove();
                }
            });
            let weak_leave = Rc::downgrade(self);
            hover.connect_leave(move |_| {
                if let Some(ui) = weak_leave.upgrade()
                    && ui.edge.toast_note.get().is_some()
                    && ui.edge.toast_timeout.borrow().is_none()
                {
                    ui.arm_delete_toast_timeout(ui.edge.toast_generation.get());
                }
            });
            self.edge.delete_toast.add_controller(hover);
        }

        if let Some(settings) = gtk::Settings::default() {
            let weak = Rc::downgrade(self);
            settings.connect_gtk_enable_animations_notify(move |settings| {
                if !settings.is_gtk_enable_animations()
                    && let Some(ui) = weak.upgrade()
                {
                    ui.finish_edge_motion();
                }
            });
        }
        let ui = self;
        let window = self.edge.window.clone();
        let strip_window = self.edge.strip_window.clone();
        let root = self.edge.root.clone();
        let strip_root = self.edge.strip_root.clone();
        for (button, save) in [
            (&ui.edge.cancel_reposition, false),
            (&ui.edge.done_reposition, true),
        ] {
            let weak = Rc::downgrade(ui);
            button.connect_clicked(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.finish_reposition(save).ok();
                }
            });
        }
        let weak = Rc::downgrade(ui);
        ui.edge.edge_search.connect_changed(move |_| {
            if let Some(ui) = weak.upgrade()
                && ui.edge.state().is_searching()
                && ui.edge.pending_motion.get().is_none()
                && ui.edge.panel_motion.is_running()
            {
                ui.finish_panel_motion();
            }
        });
        let weak = Rc::downgrade(ui);
        ui.edge.edge_search.connect_search_changed(move |_| {
            if let Some(ui) = weak.upgrade()
                && ui.edge.state().is_searching()
            {
                ui.refresh_edge_search();
            }
        });
        let weak = Rc::downgrade(ui);
        ui.edge.edge_search.connect_activate(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.activate_edge_search();
            }
        });
        let weak = Rc::downgrade(ui);
        ui.edge.search_popover.connect_closed(move |_| {
            if let Some(ui) = weak.upgrade()
                && ui.edge.state().is_searching()
                && !ui.edge.output_suspended()
            {
                ui.close_edge_search();
                // Autohide already removed the popover. Retire its arrow in the same frame.
                ui.finish_panel_motion();
            }
        });
        let weak = Rc::downgrade(ui);
        ui.edge.search_create.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.activate_edge_search();
            }
        });
        let weak = Rc::downgrade(ui);
        ui.edge.search_results.connect_row_activated(move |_, row| {
            if let Some(ui) = weak.upgrade() {
                let id = ui
                    .edge
                    .search_ids
                    .borrow()
                    .get(row.index() as usize)
                    .copied();
                if let Some(id) = id {
                    ui.open_docked(id);
                }
            }
        });
        for (window, event) in [
            (&ui.edge.window, EdgeEvent::WindowFocused),
            (&ui.edge.strip_window, EdgeEvent::StripFocused),
        ] {
            let weak = Rc::downgrade(ui);
            window.connect_is_active_notify(move |window| {
                // Request focus only for the explicit opening/closing action. Return
                // to on-demand immediately so another window can take focus normally.
                if window.is_active()
                    && window.keyboard_mode() == KeyboardMode::Exclusive
                    && let Some(ui) = weak.upgrade()
                {
                    ui.transition_edge(event);
                }
                // Native popup dismissal handles outside clicks. Pointer focus
                // changes and the strip/panel handoff do not dismiss search.
            });
        }
        let weak = Rc::downgrade(ui);
        ui.edge
            .stack
            .connect_transition_running_notify(move |stack| {
                if !stack.is_transition_running()
                    && let Some(ui) = weak.upgrade()
                    && ui.note_switching()
                {
                    ui.finish_panel_motion();
                }
            });
        let weak = Rc::downgrade(ui);
        ui.edge.pointer.set_draw_func(move |_, cr, _, _| {
            if let Some(ui) = weak.upgrade() {
                ui.draw_pointer(cr);
            }
        });
        let weak = Rc::downgrade(ui);
        ui.edge.marker_bg.set_draw_func(move |_, cr, _, _| {
            if let Some(ui) = weak.upgrade() {
                ui.draw_marker_bg(cr);
            }
        });
        ui.place_edge();
        ui.refresh_tabs();
        for (area, target_window, is_strip) in
            [(&root, &window, false), (&strip_root, &strip_window, true)]
        {
            let motion = gtk::EventControllerMotion::new();
            {
                let weak = Rc::downgrade(ui);
                let enter_window = target_window.clone();
                motion.connect_enter(move |_, _, _| {
                    if cfg!(target_os = "windows")
                        && !crate::edge_surface::is_pointer_in_window(&enter_window)
                    {
                        return;
                    }
                    if let Some(ui) = weak.upgrade() {
                        ui.edge.pointer_inside_edge.set(true);
                        if ui.edge.hide_armed.get() || ui.edge.deferred_hide.get().is_some() {
                            ui.edge.cancel_timers();
                            ui.edge.deferred_hide.set(None);
                        }
                        if is_strip
                            && ui.config.borrow().edge_hover_enabled
                            && ui.edge.toast_note.get().is_none()
                        {
                            ui.schedule_reveal();
                        }
                    }
                });
            }
            {
                let weak = Rc::downgrade(ui);
                let leave_window = target_window.clone();
                motion.connect_leave(move |_| {
                    if cfg!(target_os = "windows")
                        && crate::edge_surface::is_pointer_in_window(&leave_window)
                    {
                        return;
                    }
                    if let Some(ui) = weak.upgrade() {
                        ui.edge.pointer_inside_edge.set(false);
                        // Hover controls opening only. A click-opened strip
                        // still collapses on leave, and a pending reveal stops.
                        ui.schedule_hide();
                    }
                });
            }
            area.add_controller(motion);
        }
        {
            let weak = Rc::downgrade(ui);
            crate::edge_surface::connect_hover_fallback(&strip_window, move |in_strip| {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let in_panel = crate::edge_surface::is_pointer_in_window(&ui.edge.window);
                if !in_strip {
                    ui.clear_tab_hover();
                }
                if in_strip || in_panel {
                    ui.edge.pointer_inside_edge.set(true);
                    if ui.edge.hide_armed.get() || ui.edge.deferred_hide.get().is_some() {
                        ui.edge.cancel_timers();
                        ui.edge.deferred_hide.set(None);
                    }
                    if in_strip
                        && !ui.edge.suppress_reveal_until_settled.get()
                        && ui.config.borrow().edge_hover_enabled
                        && ui.edge.toast_note.get().is_none()
                        && (ui.edge.state() == EdgeState::Dormant
                            || ui.edge.strip_phase.get() == StripPhase::Collapsing)
                        && !ui.edge.reveal_armed.get()
                    {
                        ui.schedule_reveal();
                    }
                } else {
                    if ui.edge.reveal_armed.get() {
                        ui.edge.cancel_timers();
                    }
                    if ui.edge.pointer_inside_edge.get() {
                        if ui.edge.state() == EdgeState::Tabs {
                            if ui.edge.strip_phase.get() != StripPhase::Collapsing
                                && !ui.edge.hide_armed.get()
                                && ui.edge.deferred_hide.get().is_none()
                            {
                                ui.schedule_hide();
                            }
                        } else {
                            ui.edge.pointer_inside_edge.set(false);
                        }
                    }
                }
            });
        }
        let click = gtk::GestureClick::new();
        {
            let weak = Rc::downgrade(ui);
            click.connect_released(move |_, _, x, y| {
                if let Some(ui) = weak.upgrade() {
                    // The toast is an overlay child whose label has no click
                    // handler of its own. A click on it must not reveal the tabs.
                    let (left, top, width, height) = ui.edge.toast_bounds.get();
                    let point = gtk::graphene::Point::new(x as f32, y as f32);
                    let on_toast = ui.edge.toast_note.get().is_some()
                        && gtk::graphene::Rect::new(
                            left as f32,
                            top as f32,
                            width as f32,
                            height as f32,
                        )
                        .contains_point(&point);
                    if !on_toast {
                        ui.reveal();
                    }
                }
            });
        }
        strip_root.add_controller(click);
        let drag = gtk::GestureDrag::new();
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        // Each entry is (the drag began in Reposition, its start offset). Only
        // a drag that began on the dormant marker may save a position.
        let initial = Rc::new(Cell::new(None));
        {
            let weak = Rc::downgrade(ui);
            let initial = initial.clone();
            drag.connect_drag_begin(move |gesture, _, _| {
                initial.set(None);
                if let Some(ui) = weak.upgrade() {
                    if !ui.edge.state().is_repositioning()
                        && (ui.edge.state().is_revealed() || ui.edge.toast_note.get().is_some())
                    {
                        gesture.set_state(gtk::EventSequenceState::Denied);
                        return;
                    }
                    ui.edge.cancel_timers();
                    initial.set(Some((
                        ui.edge.state().is_repositioning(),
                        ui.edge
                            .reposition_offset()
                            .unwrap_or(ui.config.borrow().marker_offset),
                    )));
                }
            });
        }
        {
            let weak = Rc::downgrade(ui);
            let initial = initial.clone();
            drag.connect_drag_update(move |gesture, x, y| {
                if let Some(ui) = weak.upgrade()
                    && let Some((_, start)) = initial.get()
                    && ui.edge.state().is_repositioning()
                {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    ui.preview_reposition(start, x, y);
                }
            });
        }
        {
            let weak = Rc::downgrade(ui);
            drag.connect_drag_end(move |_, x, y| {
                let Some((repositioning, start)) = initial.take() else {
                    return;
                };
                if let Some(ui) = weak.upgrade()
                    && ui.config_valid
                {
                    if ui.edge.state().is_repositioning() {
                        ui.preview_reposition(start, x, y);
                    } else if !repositioning
                        && ui.edge.state().docked_id().is_none()
                        && x.hypot(y) >= f64::from(crate::edge_surface::scale_px(3))
                    {
                        let mut config = ui.config.borrow().clone();
                        let next = ui.dragged_offset(start, x, y);
                        if (next - config.marker_offset).abs() > f64::EPSILON {
                            config.marker_offset = next;
                            if let Err(error) = ui.change_settings(config) {
                                ui.error(&format!("Could not save position: {error}"));
                            }
                        }
                    }
                }
            });
        }
        strip_root.add_controller(drag);
        for target in [
            window.upcast_ref::<gtk::Widget>(),
            strip_window.upcast_ref(),
            ui.edge.search_popover.upcast_ref(),
        ] {
            let keys = gtk::EventControllerKey::new();
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            {
                let weak = Rc::downgrade(ui);
                keys.connect_key_pressed(move |_, key, _, _| {
                    if key == gtk::gdk::Key::Escape {
                        if let Some(ui) = weak.upgrade() {
                            if ui.edge.state().is_repositioning() {
                                ui.finish_reposition(false).ok();
                            } else if ui.edge.state().docked_id().is_some() {
                                let editor = ui.edge.docked.borrow().clone();
                                if let Some(editor) = editor {
                                    editor.escape();
                                }
                            } else if ui.edge.state().is_searching() {
                                ui.close_edge_search();
                                ui.transition_edge(EdgeEvent::FocusStrip);
                            } else {
                                ui.dormant();
                            }
                        }
                        glib::Propagation::Stop
                    } else if matches!(key, gtk::gdk::Key::Down | gtk::gdk::Key::Up) {
                        if let Some(ui) = weak.upgrade()
                            && ui.edge.state().is_searching()
                        {
                            let current = ui
                                .edge
                                .search_results
                                .selected_row()
                                .map_or(0, |row| row.index());
                            let count = ui.edge.search_ids.borrow().len() as i32;
                            let next = (current + if key == gtk::gdk::Key::Down { 1 } else { -1 })
                                .clamp(0, (count - 1).max(0));
                            ui.edge
                                .search_results
                                .select_row(ui.edge.search_results.row_at_index(next).as_ref());
                            ui.keep_search_selection_visible();
                            return glib::Propagation::Stop;
                        }
                        glib::Propagation::Proceed
                    } else {
                        glib::Propagation::Proceed
                    }
                });
            }
            target.add_controller(keys);
        }
        for (index, window) in [&window, &strip_window].into_iter().enumerate() {
            let weak = Rc::downgrade(ui);
            window.connect_map(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.queue_edge_layout();
                }
            });
            let weak = Rc::downgrade(ui);
            window.connect_realize(move |window| {
                let Some(ui) = weak.upgrade() else { return };
                ui.edge.disconnect_layout(index);
                if let Some(surface) = window.surface() {
                    let last_size = Cell::new((surface.width(), surface.height()));
                    let weak = weak.clone();
                    let handler = surface.connect_layout(move |_, width, height| {
                        let changed = last_size.replace((width, height)) != (width, height);
                        if let Some(ui) = weak.upgrade()
                            && (changed || ui.edge.remapping.get())
                        {
                            ui.queue_edge_layout();
                        }
                    });
                    ui.edge.layout_handlers.borrow_mut()[index].push((surface.upcast(), handler));
                }
                if let Some(clock) = window.frame_clock() {
                    let last_size = Cell::new((0, 0));
                    let weak = weak.clone();
                    let handler = clock.connect_after_paint(move |_| {
                        if let Some(ui) = weak.upgrade() {
                            let root = if index == 0 {
                                &ui.edge.root
                            } else {
                                &ui.edge.strip_root
                            };
                            let size = (root.width(), root.height());
                            if last_size.replace(size) != size {
                                ui.queue_edge_layout();
                            }
                            if index == 0
                                && ui.edge.search_selection_pending.get()
                                && !ui.edge.output_suspended()
                                && ui.keep_search_selection_visible()
                            {
                                ui.edge.search_selection_pending.set(false);
                            }
                        }
                    });
                    ui.edge.layout_handlers.borrow_mut()[index].push((clock.upcast(), handler));
                }
            });
            let weak = Rc::downgrade(ui);
            window.connect_unrealize(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.edge.disconnect_layout(index);
                }
            });
        }
    }

    pub(super) fn transition_edge(self: &Rc<Self>, event: EdgeEvent) {
        let previous = self.edge.state();
        let (state, effects) = transition(
            previous,
            event,
            self.edge.policy(&self.config.borrow(), self.dnd.get()),
        );
        self.edge.state.set(state);
        if previous.is_searching() && !state.is_searching() {
            self.edge.cancel_search_popup();
            self.edge.search_selection_pending.set(false);
        }
        if state != previous {
            self.prepare_motion(previous, state);
            self.edge.pending_motion.set(Some(state));
        }
        if self.edge.output_suspended()
            && matches!(event, EdgeEvent::FocusWindow | EdgeEvent::FocusStrip)
        {
            return;
        }
        match event {
            EdgeEvent::FocusWindow | EdgeEvent::WindowFocused => {
                self.edge.window.set_keyboard_mode(effects.window_keyboard)
            }
            EdgeEvent::FocusStrip | EdgeEvent::StripFocused => self
                .edge
                .strip_window
                .set_keyboard_mode(effects.strip_keyboard),
            EdgeEvent::Visibility => {
                self.edge.strip_window.set_visible(
                    self.edge
                        .monitor
                        .borrow()
                        .as_ref()
                        .is_some_and(usable_monitor)
                        && (effects.strip_visible || self.edge.toast_note.get().is_some()),
                );
                self.edge
                    .strip_window
                    .set_layer(if self.edge.toast_note.get().is_some() {
                        Layer::Overlay
                    } else {
                        effects.strip_layer
                    });
                self.edge.window.set_visible(
                    self.edge
                        .monitor
                        .borrow()
                        .as_ref()
                        .is_some_and(usable_monitor)
                        && effects.window_visible,
                );
            }
            _ => self.edge.apply(effects),
        }
    }
    pub(super) fn refresh_tabs(self: &Rc<Self>) {
        self.refresh_tabs_inner(true);
    }

    fn refresh_tabs_inner(self: &Rc<Self>, refresh_search: bool) {
        // Saves can arrive during hover motion. Keep the current widgets and input
        // bounds until that motion settles, then apply the latest note data once.
        if self.edge.strip_phase.get() != StripPhase::Settled {
            self.edge.refresh_pending.set(true);
            return;
        }
        self.edge.refresh_pending.set(false);
        let focused_control = gtk::prelude::GtkWindowExt::focus(&self.edge.strip_window)
            .filter(|widget| widget.is_ancestor(&self.edge.tabs))
            .map(|widget| widget.widget_name());
        let config = self.config.borrow().clone();
        let (notes, loaded) = match self
            .storage
            .load_deck_notes(config.visible_notes, self.edge_sort.get())
        {
            Ok(notes) => (notes, true),
            Err(error) => {
                self.error(&format!("Could not load edge notes: {error}"));
                // Keep the last good strip once one exists. A first load that
                // fails still needs the neutral marker and utility buttons.
                if self.edge.marker.first_child().is_some() {
                    return;
                }
                (Vec::new(), false)
            }
        };
        self.edge.tab_hover_driver.cancel();
        self.edge.tab_hover.borrow_mut().clear();
        self.edge.tab_paint_cache.borrow_mut().clear();
        while let Some(child) = self.edge.tabs.first_child() {
            self.edge.tabs.remove(&child);
        }
        while let Some(child) = self.edge.marker.first_child() {
            self.edge.marker.remove(&child);
        }
        // The deck retains the open note during editing. Render the saved query
        // directly so changing the slot count also works with a note docked.
        // A failed read must not replace the deck with an empty list.
        if loaded {
            self.deck.borrow_mut().replace_notes(notes.clone());
        }
        let horizontal = matches!(config.edge, ScreenEdge::Top | ScreenEdge::Bottom);
        let orientation = if horizontal {
            gtk::Orientation::Horizontal
        } else {
            gtk::Orientation::Vertical
        };
        self.edge.tabs.set_orientation(orientation);
        self.edge.marker.set_orientation(orientation);
        let s = crate::edge_surface::scale_px;
        let depth = s(22);
        let stacked = config.tab_layout == config::TabLayout::Stacked;
        let pull_pad = if stacked { 0 } else { s(4) };
        let (gap, inset) = tab_spacing(&config);
        let util_along = s(22);
        let count = config.visible_notes as i32;
        let reserved = (count - 1) * gap
            + 2 * inset
            + self.edge.tabs.spacing()
            + 3 * util_along
            + 2 * s(motion::HOVER_PAD);
        // Measure the upright titles, but cap their contribution so a long title
        // cannot widen the whole strip. Both orientations use a 22px visible depth.
        let tab_width = if horizontal {
            let font_desc =
                gtk::pango::FontDescription::from_string(&format!("Inter Semi-Bold {}px", s(10)));
            let tracking = gtk::pango::AttrList::new();
            tracking.insert(gtk::pango::AttrInt::new_letter_spacing(
                (0.04 * 10.0 * crate::edge_surface::ui_scale() * f64::from(gtk::pango::SCALE))
                    .round() as i32,
            ));
            let title_width = notes
                .iter()
                .map(|note| {
                    let title = if note.title.trim().is_empty() {
                        "Untitled note"
                    } else {
                        &note.title
                    };
                    let title = title.to_uppercase();
                    let layout = self.edge.tabs.create_pango_layout(Some(&title));
                    layout.set_font_description(Some(&font_desc));
                    layout.set_attributes(Some(&tracking));
                    layout.pixel_size().0
                })
                .max()
                .unwrap_or(0);
            let (screen_width, _) = self.note_limits();
            let available = ((screen_width - reserved) / count).max(depth);
            let layout = (notes.len() as i32, available);
            // Keep the revealed width while the same tabs share the same space,
            // so editing a title never moves the strip. Measure again when a
            // tab is added or removed or the available width changes.
            let width = if self.edge.state().is_revealed()
                && self.edge.horizontal_tab_width.get() > 0
                && self.edge.horizontal_tab_layout.get() == layout
            {
                self.edge.horizontal_tab_width.get()
            } else {
                (title_width + s(18)).clamp(s(64), s(90)).min(available)
            };
            self.edge.horizontal_tab_width.set(width);
            self.edge.horizontal_tab_layout.set(layout);
            width
        } else {
            self.edge.horizontal_tab_width.set(0);
            depth + pull_pad
        };
        let tab_height = if horizontal {
            depth + pull_pad
        } else {
            let (_, screen_height) = self.note_limits();
            let maximum = if stacked { s(84) } else { s(72) };
            ((screen_height - reserved) / count).clamp(depth, maximum)
        };
        let fixed = glib::Object::new::<TabLayout>().upcast::<gtk::Fixed>();
        fixed
            .downcast_ref::<TabLayout>()
            .unwrap()
            .imp()
            .pointer
            .set(f64::NAN);
        if stacked {
            fixed.add_css_class("stacked-tabs");
        }
        fixed.set_overflow(gtk::Overflow::Visible);
        fixed.set_size_request(
            if horizontal {
                (notes.len() as i32 * (tab_width + gap) - gap + 2 * inset).max(0)
            } else {
                depth
            },
            if horizontal {
                depth
            } else {
                (notes.len() as i32 * (tab_height + gap) - gap + 2 * inset).max(0)
            },
        );
        for (index, note) in notes.iter().enumerate() {
            let tab = gtk::Button::new();
            tab.add_css_class("note-tab");
            tab.set_widget_name(&format!("note-{:?}", note.id));
            appearance::set_color(&tab, note.color);
            let title = if note.title.trim().is_empty() {
                "Untitled note"
            } else {
                &note.title
            };
            tab.update_property(&[gtk::accessible::Property::Label(title)]);
            let label = gtk::Label::new(Some(&title.to_uppercase()));
            label.add_css_class("tab-title");
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_width_chars(1);
            // Let the tab's allocation determine ellipsis, including the fixed
            // rotated label. Natural text width must not escape its inset.
            label.set_max_width_chars(1);
            label.set_xalign(0.5);
            if horizontal {
                label.set_margin_start(s(6));
                label.set_margin_end(s(6));
                if config.edge == ScreenEdge::Top {
                    label.set_margin_top(pull_pad);
                } else {
                    label.set_margin_bottom(pull_pad);
                }
                tab.set_child(Some(&label));
            } else {
                let lh = s(13);
                let visible_w = depth - s(2);
                let tw = visible_w + pull_pad;
                label.set_size_request(tab_height - s(12), lh);
                let text = gtk::Fixed::new();
                text.set_size_request(tw, tab_height - s(2));
                text.put(&label, 0., 0.);
                let transform = if config.edge == ScreenEdge::Right {
                    gtk::gsk::Transform::new()
                        .translate(&gtk::graphene::Point::new(
                            ((visible_w + lh) as f32 / 2.0).round(),
                            s(5) as f32,
                        ))
                        .rotate(90.)
                } else {
                    gtk::gsk::Transform::new()
                        .translate(&gtk::graphene::Point::new(
                            (pull_pad as f32 + (visible_w - lh) as f32 / 2.0).round(),
                            (tab_height - s(7)) as f32,
                        ))
                        .rotate(-90.)
                };
                text.set_child_transform(&label, Some(&transform));
                tab.set_child(Some(&text));
            }
            tab.set_size_request(tab_width, tab_height);
            // Match paint_tab's resting inset before any hover frame arrives.
            let length = if horizontal { tab_width } else { tab_height };
            let along = f64::from(inset + index as i32 * (length + gap));
            let (x, y) = match config.edge {
                ScreenEdge::Left => (-f64::from(pull_pad), along),
                ScreenEdge::Right => (0., along),
                ScreenEdge::Top => (along, -f64::from(pull_pad)),
                ScreenEdge::Bottom => (along, 0.),
            };
            fixed.put(&tab, x, y);
            self.edge
                .tab_hover
                .borrow_mut()
                .push(Rc::new(motion::FollowSlot::new(0.)));
            let id = note.id;
            let weak = Rc::downgrade(self);
            tab.connect_clicked(move |tab| {
                if let Some(ui) = weak.upgrade() {
                    let editor = ui.edge.docked.borrow().clone();
                    if editor.is_some_and(|editor| !editor.flush()) {
                        return;
                    }
                    ui.remember_origin(tab.upcast_ref());
                    ui.open_docked(id);
                }
            });
        }
        self.edge.marker.remove_css_class("dot-capsule");
        self.edge.marker.remove_css_class("bar-marker");
        self.edge
            .marker
            .set_spacing(if config.marker_style == config::MarkerStyle::Dots {
                s(5)
            } else {
                0
            });
        match config.marker_style {
            config::MarkerStyle::Bar => {
                self.edge.marker.add_css_class("bar-marker");
                let line = gtk::Box::new(orientation, 0);
                line.add_css_class("marker-line");
                line.set_size_request(
                    if horizontal { s(36) } else { s(3) },
                    if horizontal { s(3) } else { s(36) },
                );
                self.edge.marker.append(&line);
            }
            config::MarkerStyle::Dots => {
                self.edge.marker.add_css_class("dot-capsule");
                let dot_count = notes.len().max(1);
                let len = 24.max(dot_count as i32 * 10 + 9);
                let dots_len = dot_count as i32 * 10 - 5;
                let pad_start = (len - dots_len) / 2;
                let pad_end = len - dots_len - pad_start;
                for index in 0..dot_count {
                    let dot = gtk::Box::new(orientation, 0);
                    dot.add_css_class("marker-dot");
                    dot.set_size_request(s(5), s(5));
                    match config.edge {
                        ScreenEdge::Right => {
                            dot.set_margin_start(s(5));
                            dot.set_margin_end(s(4));
                        }
                        ScreenEdge::Left => {
                            dot.set_margin_start(s(4));
                            dot.set_margin_end(s(5));
                        }
                        ScreenEdge::Bottom => {
                            dot.set_margin_top(s(5));
                            dot.set_margin_bottom(s(4));
                        }
                        ScreenEdge::Top => {
                            dot.set_margin_top(s(4));
                            dot.set_margin_bottom(s(5));
                        }
                    }
                    if index == 0 {
                        if horizontal {
                            dot.set_margin_start(s(pad_start));
                        } else {
                            dot.set_margin_top(s(pad_start));
                        }
                    }
                    if index + 1 == dot_count {
                        if horizontal {
                            dot.set_margin_end(s(pad_end));
                        } else {
                            dot.set_margin_bottom(s(pad_end));
                        }
                    }
                    if let Some(note) = notes.get(index) {
                        dot.add_css_class("edge-result-color");
                        appearance::set_color(&dot, note.color);
                    }
                    self.edge.marker.append(&dot);
                }
            }
        }
        let is_dots = config.marker_style == config::MarkerStyle::Dots;
        self.edge
            .marker_bg
            .set_visible(self.edge.marker.is_visible() && is_dots);
        self.edge.marker_bg.queue_draw();
        {
            let motion = gtk::EventControllerMotion::new();
            let weak = Rc::downgrade(self);
            let weak_fixed = fixed.downgrade();
            let count = notes.len();
            let update: Rc<dyn Fn(f64, f64)> = Rc::new(move |x, y| {
                let (Some(ui), Some(fixed)) = (weak.upgrade(), weak_fixed.upgrade()) else {
                    return;
                };
                if !crate::edge_surface::is_pointer_in_window(&ui.edge.strip_window) {
                    return;
                }
                if !ui.edge.state().is_revealed() || ui.edge.state().is_repositioning() {
                    return;
                }
                let size = if horizontal { tab_width } else { tab_height };
                // Use resting centers so the growing tabs cannot move their own
                // hover thresholds and oscillate under a stationary pointer.
                let position =
                    (((if horizontal { x } else { y }) - f64::from(inset) - f64::from(size) / 2.)
                        / f64::from(size + gap))
                    .clamp(0., count.saturating_sub(1) as f64);
                let layout = fixed.downcast_ref::<TabLayout>().unwrap().imp();
                layout.pointer.set(position);
                let front = Some(position.round() as usize);
                if layout.front.replace(front) != front {
                    fixed.queue_draw();
                }
                let layout = ui.config.borrow().tab_layout;
                let targets: Vec<f64> = (0..count)
                    .map(|i| tab_hover_target(i, position, layout))
                    .collect();
                ui.animate_tab_hovers(&targets);
            });
            let enter = update.clone();
            motion.connect_enter(move |_, x, y| enter(x, y));
            motion.connect_motion(move |_, x, y| update(x, y));
            let weak = Rc::downgrade(self);
            let weak_fixed = fixed.downgrade();
            motion.connect_leave(move |_| {
                if let Some(fixed) = weak_fixed.upgrade() {
                    fixed
                        .downcast_ref::<TabLayout>()
                        .unwrap()
                        .imp()
                        .pointer
                        .set(f64::NAN);
                    fixed.queue_draw();
                }
                if let Some(ui) = weak.upgrade() {
                    ui.animate_tab_hovers(&vec![0.; count]);
                }
            });
            fixed.add_controller(motion);
            // Route overlap clicks to the same frontmost tab used by snapshot.
            let click = gtk::GestureClick::new();
            click.set_button(1);
            click.set_propagation_phase(gtk::PropagationPhase::Capture);
            let weak_fixed = fixed.downgrade();
            click.connect_released(move |gesture, _, x, y| {
                let Some(fixed) = weak_fixed.upgrade() else {
                    return;
                };
                let front = fixed.downcast_ref::<TabLayout>().unwrap().imp().front.get();
                let mut tabs = Vec::new();
                let mut child = fixed.first_child();
                while let Some(tab) = child {
                    child = tab.next_sibling();
                    tabs.push(tab);
                }
                for i in tab_draw_order(tabs.len(), front).into_iter().rev() {
                    if let Some(tab) = tabs.get(i)
                        && tab.compute_bounds(&fixed).is_some_and(|bounds| {
                            bounds.contains_point(&gtk::graphene::Point::new(x as f32, y as f32))
                        })
                    {
                        if let Some(button) = tab.downcast_ref::<gtk::Button>() {
                            button.emit_clicked();
                            gesture.set_state(gtk::EventSequenceState::Claimed);
                        }
                        break;
                    }
                }
            });
            fixed.add_controller(click);
        }
        if !notes.is_empty() {
            self.edge.tabs.append(&fixed);
        }
        let utilities = gtk::Box::new(orientation, 0);
        utilities.add_css_class("edge-utilities");
        // GTK has no CSS overflow property. Clip utility feedback to the capsule.
        utilities.set_overflow(gtk::Overflow::Hidden);
        for (name, label) in [
            ("plus", "New note"),
            ("search", "Search notes"),
            ("grid", "All Notes"),
        ] {
            let button = ui_assets::edge_icon(name, label);
            button.set_widget_name(name);
            button.add_css_class("strip-control");
            button.set_size_request(
                if horizontal { util_along } else { depth },
                if horizontal { depth } else { util_along },
            );
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |button| {
                if let Some(ui) = weak.upgrade() {
                    let editor = ui.edge.docked.borrow().clone();
                    if editor.is_some_and(|editor| !editor.flush()) {
                        return;
                    }
                    match name {
                        "plus" => {
                            ui.remember_origin(button.upcast_ref());
                            ui.create_note();
                        }
                        "search" => {
                            if ui.edge.state().is_searching() {
                                ui.close_edge_search();
                            } else {
                                ui.remember_origin(button.upcast_ref());
                                ui.show_edge_search();
                            }
                        }
                        _ => ui.show_manager(),
                    }
                }
            });
            utilities.append(&button);
        }
        self.edge.tabs.append(&utilities);
        if let Some(name) = focused_control {
            let mut group = self.edge.tabs.first_child();
            while let Some(container) = group {
                let mut child = container.first_child();
                while let Some(widget) = child {
                    if widget.widget_name() == name {
                        gtk::prelude::GtkWindowExt::set_focus(
                            &self.edge.strip_window,
                            Some(&widget),
                        );
                    }
                    child = widget.next_sibling();
                }
                group = container.next_sibling();
            }
        }
        self.apply_edge_classes(&config);
        ui_assets::refresh_icons(
            self.edge.tabs.upcast_ref(),
            config.theme == config::Theme::Playful,
            false,
        );
        self.edge
            .strip_motion
            .jump(if self.edge.state().is_revealed() {
                1.
            } else {
                0.
            });
        self.paint_strip(self.edge.strip_motion.value());
        if refresh_search && self.edge.state().is_searching() {
            self.refresh_edge_search();
        }
        self.place_edge();
    }
    pub(super) fn remember_origin(&self, widget: &gtk::Widget) {
        if let Some(bounds) = widget.compute_bounds(&self.edge.strip_root) {
            let horizontal = matches!(
                self.config.borrow().edge,
                ScreenEdge::Top | ScreenEdge::Bottom
            );
            self.edge.pointer_origin.set(Some(if horizontal {
                (bounds.x() + bounds.width() / 2.) as i32
            } else {
                (bounds.y() + bounds.height() / 2.) as i32
            }));
        }
    }
    pub(super) fn show_edge_search(self: &Rc<Self>) {
        self.finish_reposition(false).ok();
        let origin = self.edge.pointer_origin.get();
        if !self.close_docked() {
            return;
        }
        self.edge.pointer_origin.set(origin);
        self.reveal();
        self.transition_edge(EdgeEvent::Search);
        self.edge.edge_search.set_text("");
        self.refresh_edge_search();
        self.queue_search_popup(true);
    }

    pub(super) fn queue_search_popup(self: &Rc<Self>, request_focus: bool) {
        self.edge.cancel_search_popup();
        if self.edge.output_suspended() {
            return;
        }
        self.edge.search_popup_request.set(Some(request_focus));
        self.queue_edge_layout();
    }

    fn popup_edge_search(self: &Rc<Self>, request_focus: bool) -> bool {
        let Some(surface) = self.edge.window.surface() else {
            return false;
        };
        let (x, y, width, height) = self.edge.panel_bounds.get();
        // Preserve the allocation -> placement -> focus -> popup sequence.
        if !self.edge.window.is_mapped()
            || self.edge.search_size_dirty.get()
            || self.edge.root.width() < x + width
            || self.edge.root.height() < y + height
            || surface.width() < x + width
            || surface.height() < y + height
        {
            return false;
        }
        self.place_edge();
        if request_focus {
            self.transition_edge(EdgeEvent::FocusWindow);
        }
        self.edge.search_popover.popup();
        if request_focus {
            self.edge.edge_search.grab_focus();
        }
        true
    }

    pub(super) fn close_edge_search(self: &Rc<Self>) {
        self.transition_edge(EdgeEvent::CloseSearch);
        self.edge.pointer_origin.set(None);
        self.place_edge();
        self.schedule_idle_tabs_hide();
    }

    pub(super) fn refresh_edge_search(self: &Rc<Self>) {
        let query = self.edge.edge_search.text();
        let notes = match self.storage.search_notes(
            NoteCollection::Active,
            query.as_str(),
            self.edge_sort.get(),
        ) {
            Ok(notes) => notes,
            Err(e) => {
                self.error(&format!("Could not search notes: {e}"));
                return;
            }
        };
        let previous = self.edge.search_results.selected_row().and_then(|row| {
            self.edge
                .search_ids
                .borrow()
                .get(row.index() as usize)
                .copied()
        });
        while let Some(child) = self.edge.search_results.first_child() {
            self.edge.search_results.remove(&child);
        }
        let mut ids = Vec::new();
        let spacing = crate::edge_surface::scale_px(10);
        for note in &notes {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, spacing);
            let dot = gtk::DrawingArea::new();
            let dot_size = crate::edge_surface::scale_px(10);
            dot.set_content_width(dot_size);
            dot.set_content_height(dot_size);
            dot.set_valign(gtk::Align::Center);
            dot.set_halign(gtk::Align::Center);
            let dot_color = note.color;
            let dot_config = self.config.clone();
            dot.set_draw_func(move |_, cr, width, height| {
                use crate::config::Theme;
                let config = dot_config.borrow();
                let (r, g, b) = if config.theme == Theme::Notebook {
                    let (r, g, b) = crate::notebook::palette(dot_color);
                    (
                        f64::from(r) / 255.,
                        f64::from(g) / 255.,
                        f64::from(b) / 255.,
                    )
                } else {
                    let (r, g, b) = dot_color.accent();
                    (
                        f64::from(r) / 255.,
                        f64::from(g) / 255.,
                        f64::from(b) / 255.,
                    )
                };
                let wavy = config.theme == Theme::Playful && !config.clean_playful();
                let (stroke_w, radius, sr, sg, sb, sa) = if wavy {
                    (1.5, 3.75, 32. / 255., 41. / 255., 35. / 255., 1.0)
                } else if config.theme == Theme::Playful {
                    (1.0, 4.0, 32. / 255., 41. / 255., 35. / 255., 0.18)
                } else if config.theme == Theme::Minimal && appearance::dark(&config) {
                    (1.0, 4.0, 237. / 255., 240. / 255., 244. / 255., 0.22)
                } else if config.theme == Theme::Minimal {
                    (1.0, 4.0, 37. / 255., 44. / 255., 52. / 255., 0.22)
                } else if config.theme == Theme::Notebook {
                    (1.0, 4.0, 42. / 255., 36. / 255., 32. / 255., 0.22)
                } else {
                    (1.0, 4.0, 48. / 255., 41. / 255., 34. / 255., 0.22)
                };
                cr.scale(f64::from(width) / 10., f64::from(height) / 10.);
                cr.arc(5., 5., radius, 0., std::f64::consts::TAU);
                cr.set_source_rgb(r, g, b);
                let _ = cr.fill_preserve();
                cr.set_source_rgba(sr, sg, sb, sa);
                cr.set_line_width(stroke_w);
                let _ = cr.stroke();
            });
            let title = gtk::Label::new(Some(if note.title.trim().is_empty() {
                "Untitled note"
            } else {
                &note.title
            }));
            title.add_css_class("edge-result-title");
            title.set_xalign(0.);
            title.set_ellipsize(gtk::pango::EllipsizeMode::End);
            title.set_width_chars(1);
            title.set_hexpand(true);
            row.append(&dot);
            row.append(&title);
            self.edge.search_results.append(&row);
            ids.push(note.id);
        }
        let selected = previous
            .and_then(|id| ids.iter().position(|i| *i == id))
            .unwrap_or(0);
        self.edge.search_ids.replace(ids);
        self.edge.search_results.select_row(
            self.edge
                .search_results
                .row_at_index(selected as i32)
                .as_ref(),
        );
        self.edge.search_create.set_visible(notes.is_empty());
        self.edge
            .search_create
            .set_sensitive(!query.trim().is_empty());
        self.edge
            .search_create
            .set_label(if query.trim().is_empty() {
                "No active notes"
            } else {
                "No matches. Create note"
            });
        self.edge.search_size_dirty.set(true);
        self.queue_edge_layout();
        // The existing frame clock's after-paint observer scrolls after GTK
        // allocates the rebuilt rows. Do not run a tick loop or queue stale idles.
        self.edge
            .search_selection_pending
            .set(self.edge.search_results.selected_row().is_some());
    }
    fn keep_search_selection_visible(&self) -> bool {
        if !self.edge.state().is_searching() {
            return true;
        }
        let Some(row) = self.edge.search_results.selected_row() else {
            return true;
        };
        let Some(bounds) = row.compute_bounds(&self.edge.search_results) else {
            return false;
        };
        if bounds.height() <= 0. {
            return false;
        }
        let adjustment = self.edge.search_scroll.vadjustment();
        let top = f64::from(bounds.y());
        let bottom = f64::from(bounds.y() + bounds.height());
        if adjustment.page_size() <= 0. || adjustment.upper() < bottom {
            return false;
        }
        adjustment.clamp_page(top, bottom);
        true
    }
    pub(super) fn activate_edge_search(self: &Rc<Self>) {
        self.refresh_edge_search();
        let id = self.edge.search_results.selected_row().and_then(|row| {
            self.edge
                .search_ids
                .borrow()
                .get(row.index() as usize)
                .copied()
        });
        if let Some(id) = id {
            self.open_docked(id);
        } else {
            let title = self.edge.edge_search.text();
            if !title.trim().is_empty() {
                self.edge.pointer_origin.set(None);
                self.create_note_with_title(title.trim());
            }
        }
    }
    pub(super) fn schedule_reveal(self: &Rc<Self>) {
        if self.edge.suppress_reveal_until_settled.get() {
            return;
        }
        let generation = self.edge.cancel_timers();
        self.edge.deferred_hide.set(None);
        if self.edge.strip_phase.get() == StripPhase::Collapsing {
            self.reveal();
            return;
        }
        self.edge.reveal_armed.set(true);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(140), move || {
            if let Some(ui) = weak.upgrade()
                && ui.edge.generation.get() == generation
            {
                ui.edge.reveal_armed.set(false);
                if ui.config.borrow().edge_hover_enabled && ui.edge.state() == EdgeState::Dormant {
                    ui.reveal();
                }
            }
        });
    }

    pub(super) fn reveal(self: &Rc<Self>) {
        if self.edge.state().docked_id().is_some() {
            return;
        }
        self.edge.suppress_reveal_until_settled.set(false);
        self.edge.cancel_timers();
        self.deck.borrow_mut().dispatch(Action::ShowTabs);
        self.transition_edge(EdgeEvent::Reveal);
        self.place_edge();
    }

    pub(super) fn dormant(self: &Rc<Self>) {
        let (state, _) = transition(
            self.edge.state(),
            EdgeEvent::Collapse,
            self.edge.policy(&self.config.borrow(), self.dnd.get()),
        );
        if state != EdgeState::Dormant {
            return;
        }
        self.deck.borrow_mut().dispatch(Action::CollapseDeck);
        self.transition_edge(EdgeEvent::Collapse);
        if self.edge.strip_phase.get() == StripPhase::Settled {
            self.edge.strip_offset.set(None);
            self.edge.suppress_reveal_until_settled.set(false);
        }
        self.place_edge();
    }

    // Leaving while an editor or Search was open may already have consumed
    // the leave timer. Returning to tabs won't generate another leave event.
    pub(super) fn schedule_idle_tabs_hide(self: &Rc<Self>) {
        if self.edge.state() == EdgeState::Tabs && !self.edge.pointer_inside_edge.get() {
            self.schedule_hide();
        }
    }

    pub(super) fn schedule_hide(self: &Rc<Self>) {
        let generation = self.edge.cancel_timers();
        if self.edge.strip_phase.get() == StripPhase::Revealing {
            self.edge.deferred_hide.set(Some(generation));
            return;
        }
        self.arm_hide(generation);
    }
    fn arm_hide(self: &Rc<Self>, generation: u64) {
        self.edge.hide_armed.set(true);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(350), move || {
            if let Some(ui) = weak.upgrade()
                && ui.edge.generation.get() == generation
            {
                ui.edge.hide_armed.set(false);
                ui.dormant();
            }
        });
    }

    pub(super) fn begin_reposition(self: &Rc<Self>) -> Result<(), String> {
        if !self.config_valid {
            return Err("Correct the invalid configuration before repositioning.".into());
        }
        if self.config.borrow().hide_in_dnd && self.dnd.get() {
            return Err("Turn off Do Not Disturb before repositioning the strip.".into());
        }
        if self.edge.state().is_repositioning() {
            return Ok(());
        }
        if !self.close_docked() {
            return Err(
                "The open note could not be saved. Retry saving it before repositioning.".into(),
            );
        }
        self.close_edge_search();
        self.edge
            .preview_offset
            .set(self.config.borrow().marker_offset);
        self.edge.reposition_error.set_visible(false);
        self.edge.pointer_origin.set(None);
        self.edge.docked_offset.set(None);
        self.reveal();
        self.transition_edge(EdgeEvent::Reposition);
        self.place_edge();
        self.update_visibility();
        self.transition_edge(EdgeEvent::FocusWindow);
        if let Some(done) = self
            .edge
            .stack
            .child_by_name("reposition")
            .and_then(|panel| panel.last_child())
            .and_then(|buttons| buttons.last_child())
        {
            done.grab_focus();
        }
        Ok(())
    }
    pub(super) fn finish_reposition(self: &Rc<Self>, save: bool) -> Result<(), String> {
        let Some(offset) = self.edge.reposition_offset() else {
            return Ok(());
        };
        if save {
            let mut config = self.config.borrow().clone();
            config.marker_offset = offset;
            if let Err(error) = config.save(&config::config_path()) {
                let message = format!("Could not save position: {error}");
                self.edge.reposition_error.set_text(&message);
                self.edge.reposition_error.set_visible(true);
                self.place_edge();
                return Err(message);
            }
            self.config.replace(config);
        }
        self.edge.strip_offset.set(None);
        self.transition_edge(EdgeEvent::FinishReposition);
        self.place_edge();
        if let Some(manager) = self.manager.borrow().as_ref() {
            manager.refresh_appearance();
        }
        self.dormant();
        Ok(())
    }
    pub(super) fn dragged_offset(&self, start: f64, x: f64, y: f64) -> f64 {
        let horizontal = matches!(
            self.config.borrow().edge,
            ScreenEdge::Top | ScreenEdge::Bottom
        );
        let (width, height) = self.note_limits();
        let (tab_width, tab_height) = self.strip_size();
        let available = if horizontal {
            width - tab_width
        } else {
            height - tab_height
        };
        if available <= 0 {
            return start;
        }
        (start + if horizontal { x } else { y } / f64::from(available)).clamp(0., 1.)
    }
    pub(super) fn preview_reposition(self: &Rc<Self>, start: f64, x: f64, y: f64) {
        if self.edge.state().is_repositioning() {
            self.edge
                .preview_offset
                .set(self.dragged_offset(start, x, y));
            self.edge.strip_offset.set(None);
            self.place_edge();
        }
    }
    pub(super) fn update_visibility(self: &Rc<Self>) {
        if self.config.borrow().hide_in_dnd && self.dnd.get() {
            self.finish_reposition(false).ok();
        }
        self.transition_edge(EdgeEvent::Visibility);
    }

    pub(super) fn apply_edge_classes(&self, config: &Config) {
        let edge = match config.edge {
            ScreenEdge::Left => "edge-left",
            ScreenEdge::Right => "edge-right",
            ScreenEdge::Top => "edge-top",
            ScreenEdge::Bottom => "edge-bottom",
        };
        let theme = match config.theme {
            config::Theme::Paper => "edge-paper",
            config::Theme::Playful => "edge-playful",
            config::Theme::Minimal if appearance::dark(config) => "edge-minimal-dark",
            config::Theme::Minimal => "edge-minimal",
            config::Theme::Notebook => "edge-notebook",
        };
        let wavy = config.theme == config::Theme::Playful && !config.clean_playful();
        for window in [&self.edge.window, &self.edge.strip_window] {
            for class in [
                "edge-left",
                "edge-right",
                "edge-top",
                "edge-bottom",
                "edge-paper",
                "edge-playful",
                "edge-playful-wavy",
                "edge-minimal",
                "edge-minimal-dark",
                "edge-notebook",
            ] {
                if class != edge && class != theme && !(wavy && class == "edge-playful-wavy") {
                    window.remove_css_class(class);
                }
            }
            window.add_css_class(edge);
            window.add_css_class(theme);
            if wavy {
                window.add_css_class("edge-playful-wavy");
            }
        }
    }

    pub(super) fn place_edge(self: &Rc<Self>) {
        if self.edge.state().is_searching() && self.edge.search_size_dirty.get() {
            self.queue_edge_layout();
            return;
        }
        if !self
            .edge
            .monitor
            .borrow()
            .as_ref()
            .is_some_and(usable_monitor)
        {
            return;
        }
        let config = self.config.borrow().clone();
        self.apply_edge_classes(&config);
        let s = crate::edge_surface::scale_px;
        let effects = self.edge.effects(&config, self.dnd.get());
        let (screen_width, screen_height) = self.note_limits();
        let horizontal = matches!(config.edge, ScreenEdge::Top | ScreenEdge::Bottom);
        // Both layer surfaces keep their origin and extent across every state.
        // Only child allocations and their disjoint input regions change.
        for (window, root) in [
            (&self.edge.window, &self.edge.root),
            (&self.edge.strip_window, &self.edge.strip_root),
        ] {
            if root.width_request() != screen_width || root.height_request() != screen_height {
                root.set_size_request(screen_width, screen_height);
                window.set_default_size(screen_width, screen_height);
            }
            crate::edge_surface::sync_surface_geometry(
                window,
                self.edge.monitor.borrow().as_ref(),
                screen_width,
                screen_height,
            );
        }
        let measure = |widget: &gtk::Widget| {
            let visible = widget.get_visible();
            widget.set_visible(true);
            let (_, width, _, _) = widget.measure(gtk::Orientation::Horizontal, -1);
            let (_, height, _, _) = widget.measure(gtk::Orientation::Vertical, width);
            widget.set_visible(visible);
            (
                width - widget.margin_start() - widget.margin_end(),
                height - widget.margin_top() - widget.margin_bottom(),
            )
        };
        let (tw, th) = self.strip_size();
        let available = if horizontal {
            screen_width - tw
        } else {
            screen_height - th
        }
        .max(0);
        let offset = self
            .edge
            .strip_offset
            .get()
            .unwrap_or(
                (f64::from(available)
                    * self
                        .edge
                        .reposition_offset()
                        .unwrap_or(config.marker_offset)) as i32,
            )
            .clamp(0, available);
        if self.edge.state().is_revealed() {
            self.edge.strip_offset.set(Some(offset));
        }
        let (tx, ty) = match config.edge {
            ScreenEdge::Left => (0, offset),
            ScreenEdge::Right => (screen_width - tw, offset),
            ScreenEdge::Top => (offset, 0),
            ScreenEdge::Bottom => (offset, screen_height - th),
        };
        let position = |widget: &gtk::Widget, x: i32, y: i32| {
            widget.set_halign(gtk::Align::Start);
            widget.set_valign(gtk::Align::Start);
            widget.set_margin_start(x.max(0));
            widget.set_margin_top(y.max(0));
        };
        // Measure without placement margins, which otherwise feed back into size.
        position(self.edge.tabs.upcast_ref(), tx, ty);
        let (mw, mh) = measure(self.edge.marker.upcast_ref());
        let (mx, my) = match config.edge {
            ScreenEdge::Left => (
                0,
                (offset + (th - mh) / 2).clamp(0, (screen_height - mh).max(0)),
            ),
            ScreenEdge::Right => (
                screen_width - mw,
                (offset + (th - mh) / 2).clamp(0, (screen_height - mh).max(0)),
            ),
            ScreenEdge::Top => (
                (offset + (tw - mw) / 2).clamp(0, (screen_width - mw).max(0)),
                0,
            ),
            ScreenEdge::Bottom => (
                (offset + (tw - mw) / 2).clamp(0, (screen_width - mw).max(0)),
                screen_height - mh,
            ),
        };
        position(self.edge.marker.upcast_ref(), mx, my);
        self.edge.marker_bounds.set((mx, my, mw, mh));
        let pad = s(8);
        let bx = (mx - pad).max(0);
        let by = (my - pad).max(0);
        let bw = ((mx + mw + pad).min(screen_width) - bx).max(1);
        let bh = ((my + mh + pad).min(screen_height) - by).max(1);
        position(self.edge.marker_bg.upcast_ref(), bx, by);
        if self.edge.marker_bg.width_request() != bw || self.edge.marker_bg.height_request() != bh {
            self.edge.marker_bg.set_size_request(bw, bh);
        }
        self.edge.marker_bg_origin.set((bx, by));
        if self.edge.marker_bg.is_visible() {
            self.edge.marker_bg.queue_draw();
        }
        self.edge.strip_bounds.set(
            if effects.strip_input == StripInput::Tabs
                || self.edge.strip_phase.get() == StripPhase::Collapsing
            {
                (tx, ty, tw, th)
            } else {
                (mx, my, mw, mh)
            },
        );
        let docked = self.edge.docked.borrow().clone();
        // Use the same tab sizes and spacing as refresh_tabs. Newly rebuilt tabs
        // may not have allocated positions yet. Overflow keeps its Search origin.
        if let Some(id) = self.edge.state().docked_id()
            && let Some(fixed) = self.edge.tabs.first_child().and_downcast::<gtk::Fixed>()
        {
            let selected = format!("note-{id:?}");
            let (gap, inset) = tab_spacing(&config);
            let mut child = fixed.first_child();
            let mut index = 0;
            while let Some(tab) = child {
                if tab.widget_name() == selected {
                    tab.add_css_class("current-note");
                    let length = if horizontal {
                        tab.width_request()
                    } else {
                        tab.height_request()
                    };
                    self.edge
                        .pointer_origin
                        .set(Some(offset + inset + index * (length + gap) + length / 2));
                } else {
                    tab.remove_css_class("current-note");
                }
                index += 1;
                child = tab.next_sibling();
            }
            self.paint_hover_tabs();
        } else {
            if let Some(fixed) = self.edge.tabs.first_child().and_downcast::<gtk::Fixed>() {
                let mut cleared = false;
                let mut child = fixed.first_child();
                while let Some(tab) = child {
                    if tab.has_css_class("current-note") {
                        tab.remove_css_class("current-note");
                        cleared = true;
                    }
                    child = tab.next_sibling();
                }
                if cleared {
                    self.paint_hover_tabs();
                }
            }
            if self.edge.state().is_searching()
                && let Some(utilities) = self.edge.tabs.last_child()
            {
                let (w, h) = measure(&utilities);
                self.edge.pointer_origin.set(Some(
                    offset + if horizontal { tw - w / 2 } else { th - h / 2 },
                ));
            }
        }
        if let Some(panel) = effects.panel {
            let gap = s(if self.edge.state().docked_id().is_some() {
                6
            } else if self.edge.state().is_searching() {
                10 - SEARCH_MARGIN
            } else {
                10
            });
            let (max_width, max_height) = if horizontal {
                (screen_width, screen_height - th - gap)
            } else {
                (screen_width - tw - gap, screen_height)
            };
            let (width, height) = if let (EdgeState::Docked(_), Some(editor)) =
                (self.edge.state(), docked.as_ref())
            {
                let (w, h) = editor.docked_size();
                editor.set_docked_size(w.min(max_width), h.min(max_height));
                editor.set_resize_edge(match config.edge {
                    ScreenEdge::Right => gtk::gdk::SurfaceEdge::SouthWest,
                    ScreenEdge::Bottom => gtk::gdk::SurfaceEdge::NorthWest,
                    _ => gtk::gdk::SurfaceEdge::SouthEast,
                });
                crate::edge_surface::sync_resize_grip(&editor.resize);
                editor.docked_size()
            } else if self.edge.state().is_searching() {
                let size = self.edge.search_size.get();
                self.edge
                    .stack
                    .child_by_name("search")
                    .unwrap()
                    .set_size_request(size.0, size.1);
                size
            } else {
                let Some(child) = self.edge.stack.child_by_name(panel) else {
                    return;
                };
                measure(child.upcast_ref())
            };
            let origin = self
                .edge
                .pointer_origin
                .get()
                .unwrap_or(offset + if horizontal { tw / 2 } else { th / 2 });
            let along = self
                .edge
                .docked_offset
                .get()
                .filter(|(edge, _)| *edge == config.edge)
                .map_or(
                    origin - if horizontal { width / 2 } else { height / 2 },
                    |(_, offset)| offset,
                );
            // Keep the selected tab inside the span of the sheet.
            let panel_length = if horizontal { width } else { height };
            let margin = s(30).min(panel_length / 2);
            let along = along.clamp(origin - panel_length + margin, origin - margin);
            let along = along.clamp(
                0,
                if horizontal {
                    screen_width - width
                } else {
                    screen_height - height
                }
                .max(0),
            );
            if self.edge.state().docked_id().is_some() {
                self.edge.docked_offset.set(Some((config.edge, along)));
            }
            let (x, y) = match config.edge {
                ScreenEdge::Left => (tw + gap, along),
                ScreenEdge::Right => (screen_width - tw - gap - width, along),
                ScreenEdge::Top => (along, th + gap),
                ScreenEdge::Bottom => (along, screen_height - th - gap - height),
            };
            let (x, y) = (x.max(0), y.max(0));
            position(self.edge.stack.upcast_ref(), x, y);
            self.edge.panel_bounds.set((x, y, width, height));
            if self.edge.state().is_searching()
                && self
                    .edge
                    .search_placement
                    .replace(Some((x, y, width, height)))
                    != Some((x, y, width, height))
            {
                self.edge
                    .search_popover
                    .set_pointing_to(Some(&gtk::gdk::Rectangle::new(x + width / 2, y - 1, 1, 1)));
                if self.edge.search_popover.is_visible() && !self.edge.output_suspended() {
                    self.edge.search_popover.present();
                }
            }
        }
        if self.edge.toast_note.get().is_some() {
            let (width, height) = measure(self.edge.delete_toast.upcast_ref());
            let (sx, sy, sw, sh) = self.edge.strip_bounds.get();
            let gap = s(8);
            let (x, y) = match config.edge {
                ScreenEdge::Left => (sx + sw + gap, sy + (sh - height) / 2),
                ScreenEdge::Right => (sx - width - gap, sy + (sh - height) / 2),
                ScreenEdge::Top => (sx + (sw - width) / 2, sy + sh + gap),
                ScreenEdge::Bottom => (sx + (sw - width) / 2, sy - height - gap),
            };
            let x = x.clamp(0, (screen_width - width).max(0));
            let y = y.clamp(0, (screen_height - height).max(0));
            position(self.edge.delete_toast.upcast_ref(), x, y);
            self.edge.toast_bounds.set((x, y, width, height));
        }
        self.edge.apply(effects);
        if effects.pointer_visible {
            self.edge.pointer.queue_draw();
        }
        if effects.panel.is_none() {
            self.edge.hit_area.queue_draw();
        }
        self.set_input();
        if let Some(state) = self.edge.pending_motion.take() {
            self.animate_transition(state);
        }
    }
    pub(super) fn show_delete_toast(self: &Rc<Self>, id: NoteId) {
        if let Some(timer) = self.edge.toast_timeout.borrow_mut().take() {
            timer.remove();
        }
        let generation = self.edge.toast_generation.get().wrapping_add(1);
        self.edge.toast_generation.set(generation);
        self.edge.toast_note.set(Some(id));
        self.edge.delete_toast.set_visible(true);
        self.edge
            .apply(self.edge.effects(&self.config.borrow(), self.dnd.get()));
        self.transition_edge(EdgeEvent::Visibility);
        self.place_edge();
        // Motion jumps to its end state while the strip surface is unmapped,
        // which skipped the fade during DND or a returning output. Start the
        // fade on map instead, unless this toast was replaced or dismissed.
        let fade = {
            let weak = Rc::downgrade(self);
            move || {
                if let Some(ui) = weak.upgrade()
                    && ui.edge.toast_generation.get() == generation
                    && ui.edge.toast_note.get().is_some()
                {
                    let update = Rc::downgrade(&ui);
                    ui.edge.toast_motion.animate(
                        &ui.edge.strip_window,
                        1.,
                        motion::PANEL_MS,
                        ui.motion_enabled(),
                        move |value| {
                            if let Some(ui) = update.upgrade() {
                                ui.edge.delete_toast.set_opacity(value);
                            }
                        },
                        || {},
                    );
                }
            }
        };
        if self.edge.strip_window.is_mapped() {
            fade();
        } else {
            let once = Rc::new(Cell::new(None::<glib::SignalHandlerId>));
            let handler = once.clone();
            let id = self.edge.strip_window.connect_map(move |window| {
                if let Some(id) = handler.take() {
                    window.disconnect(id);
                }
                fade();
            });
            once.set(Some(id));
        }
        self.arm_delete_toast_timeout(generation);
    }
    fn arm_delete_toast_timeout(self: &Rc<Self>, generation: u64) {
        if let Some(timer) = self.edge.toast_timeout.borrow_mut().take() {
            timer.remove();
        }
        let weak = Rc::downgrade(self);
        self.edge
            .toast_timeout
            .replace(Some(glib::timeout_add_local_once(
                Duration::from_secs(6),
                move || {
                    if let Some(ui) = weak.upgrade()
                        && ui.edge.toast_generation.get() == generation
                    {
                        ui.edge.toast_timeout.borrow_mut().take();
                        ui.hide_delete_toast();
                    }
                },
            )));
    }
    fn hide_delete_toast(self: &Rc<Self>) {
        if let Some(timer) = self.edge.toast_timeout.borrow_mut().take() {
            timer.remove();
        }
        let generation = self.edge.toast_generation.get();
        let weak = Rc::downgrade(self);
        let done = weak.clone();
        self.edge.toast_motion.animate(
            &self.edge.strip_window,
            0.,
            motion::PANEL_MS,
            self.motion_enabled(),
            move |value| {
                if let Some(ui) = weak.upgrade() {
                    ui.edge.delete_toast.set_opacity(value);
                }
            },
            move || {
                if let Some(ui) = done.upgrade()
                    && ui.edge.toast_generation.get() == generation
                {
                    ui.edge.toast_note.set(None);
                    ui.edge.delete_toast.set_visible(false);
                    ui.edge
                        .apply(ui.edge.effects(&ui.config.borrow(), ui.dnd.get()));
                    ui.transition_edge(EdgeEvent::Visibility);
                    ui.place_edge();
                }
            },
        );
    }
    pub(super) fn note_limits(&self) -> (i32, i32) {
        // Layer coordinates start at (0, 0) on the selected output. GDK's
        // desktop-global x/y must not be added, nor logical sizes scaled again.
        self.edge
            .monitor
            .borrow()
            .as_ref()
            .map(|monitor| {
                let geometry = monitor.geometry();
                (geometry.width().max(1), geometry.height().max(1))
            })
            .unwrap_or((720, 500))
    }

    #[cfg(target_os = "linux")]
    pub(super) fn docked_pointer(&self, gesture: &gtk::GestureDrag) -> Option<(f64, f64)> {
        // The panel surface has a fixed screen origin, including during resize.
        gesture.current_event()?.position()
    }
    fn strip_input_bounds(&self) -> (i32, i32, i32, i32) {
        if self.edge.toast_note.get().is_some() {
            return self.edge.toast_bounds.get();
        }

        let (x, y, width, height) = self.edge.strip_bounds.get();
        let expanded = (self.edge.state().is_revealed()
            || self.edge.strip_phase.get() == StripPhase::Collapsing)
            && !self.edge.state().is_repositioning();
        let pad = crate::edge_surface::scale_px(if expanded { 20 } else { 7 });
        let (screen_width, screen_height) = self.note_limits();
        let left = (x - pad).max(0);
        let top = (y - pad).max(0);
        (
            left,
            top,
            (x + width + pad).min(screen_width) - left,
            (y + height + pad).min(screen_height) - top,
        )
    }
    pub(super) fn set_input(&self) {
        let s = crate::edge_surface::scale_px;
        let effects = self.edge.effects(&self.config.borrow(), self.dnd.get());
        let strip_extra = self
            .edge
            .toast_note
            .get()
            .is_some()
            .then(|| self.edge.strip_bounds.get());
        let panel_passthrough = (!effects.panel_input
            && self.edge.outgoing_panel.borrow().is_some())
        .then(|| self.edge.panel_bounds.get());

        crate::edge_surface::apply_input_region(
            &self.edge.strip_window,
            Some(self.strip_input_bounds()),
            strip_extra,
            s(12),
            None,
        );
        crate::edge_surface::apply_input_region(
            &self.edge.window,
            effects.panel_input.then(|| self.edge.panel_bounds.get()),
            None,
            s(18),
            panel_passthrough,
        );
    }

    fn draw_marker_bg(&self, cr: &gtk::cairo::Context) {
        let config = self.config.borrow().clone();
        if config.marker_style != config::MarkerStyle::Dots {
            return;
        }
        let (mx, my, mw, mh) = self.edge.marker_bounds.get();
        if mw <= 0 || mh <= 0 {
            return;
        }
        let (bx, by) = self.edge.marker_bg_origin.get();
        let (mx, my, mw, mh) = (
            f64::from(mx - bx),
            f64::from(my - by),
            f64::from(mw),
            f64::from(mh),
        );
        let _ = cr.save();
        let (depth, len) = match config.edge {
            ScreenEdge::Right => {
                cr.translate(mx, my);
                (mw, mh)
            }
            ScreenEdge::Left => {
                cr.translate(mx + mw, my);
                cr.scale(-1., 1.);
                (mw, mh)
            }
            ScreenEdge::Top => {
                cr.translate(mx, my + mh);
                cr.rotate(-std::f64::consts::FRAC_PI_2);
                (mh, mw)
            }
            ScreenEdge::Bottom => {
                cr.translate(mx + mw, my);
                cr.rotate(std::f64::consts::FRAC_PI_2);
                (mh, mw)
            }
        };
        // The marker origin and allocation already include the UI scale.
        let scale = crate::edge_surface::ui_scale();
        cr.scale(scale, scale);
        let (depth, len) = (depth / scale, len / scale);
        let wavy = config.theme == config::Theme::Playful && !config.clean_playful();
        let radius = match config.theme {
            config::Theme::Playful if wavy => 8.0,
            config::Theme::Notebook => 5.0,
            _ => 7.0,
        };
        let trace_tab = |cr: &gtk::cairo::Context, inset: f64, close: bool| {
            let r = (radius - inset)
                .max(0.)
                .min((depth - inset).max(0.))
                .min((len / 2. - inset).max(0.));
            cr.new_path();
            cr.move_to(depth, inset);
            cr.line_to(inset + r, inset);
            cr.arc_negative(
                inset + r,
                inset + r,
                r,
                -std::f64::consts::FRAC_PI_2,
                std::f64::consts::PI,
            );
            cr.line_to(inset, len - inset - r);
            cr.arc_negative(
                inset + r,
                len - inset - r,
                r,
                std::f64::consts::PI,
                std::f64::consts::FRAC_PI_2,
            );
            cr.line_to(depth, len - inset);
            if close {
                cr.close_path();
            }
        };
        let (fill, border, border_width, shadow_rgb) = match config.theme {
            config::Theme::Playful if wavy => (
                (1., 1., 1.),
                (0.125, 0.161, 0.137, 1.),
                1.5,
                (0.08, 0.09, 0.08),
            ),
            config::Theme::Playful => {
                ((1., 1., 1.), (0.125, 0.161, 0.137, 0.14), 1.0, (0., 0., 0.))
            }
            config::Theme::Paper => (
                (0.980, 0.957, 0.894),
                (0.188, 0.161, 0.133, 0.20),
                1.0,
                (0.094, 0.071, 0.039),
            ),
            config::Theme::Minimal if appearance::dark(&config) => (
                (0.149, 0.165, 0.200),
                (0.239, 0.263, 0.314, 1.),
                1.0,
                (0., 0., 0.),
            ),
            config::Theme::Minimal => (
                (1., 1., 1.),
                (0.851, 0.878, 0.910, 1.),
                1.0,
                (0.063, 0.094, 0.157),
            ),
            config::Theme::Notebook => (
                (0.984, 0.973, 0.945),
                (0.773, 0.749, 0.706, 1.),
                1.0,
                (0.165, 0.125, 0.078),
            ),
        };
        if wavy {
            let _ = cr.save();
            cr.translate(-2., 1.5);
            trace_tab(cr, 0., true);
            cr.set_source_rgba(shadow_rgb.0, shadow_rgb.1, shadow_rgb.2, 0.62);
            let _ = cr.fill();
            let _ = cr.restore();
        } else {
            let alphas = if config.theme == config::Theme::Minimal && appearance::dark(&config) {
                [0.18, 0.11, 0.05]
            } else {
                [0.08, 0.05, 0.025]
            };
            for (layer, alpha) in [(-1., alphas[0]), (-2., alphas[1]), (-3.5, alphas[2])] {
                let _ = cr.save();
                cr.translate(layer, -layer * 0.45);
                trace_tab(cr, 0., true);
                cr.set_source_rgba(shadow_rgb.0, shadow_rgb.1, shadow_rgb.2, alpha);
                let _ = cr.fill();
                let _ = cr.restore();
            }
        }
        trace_tab(cr, 0., true);
        cr.set_source_rgb(fill.0, fill.1, fill.2);
        let _ = cr.fill();
        let line_width = border_width / scale;
        trace_tab(cr, line_width / 2., false);
        cr.set_source_rgba(border.0, border.1, border.2, border.3);
        cr.set_line_width(line_width);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        cr.set_line_cap(gtk::cairo::LineCap::Butt);
        let _ = cr.stroke();
        let _ = cr.restore();
    }

    pub(super) fn draw_pointer(&self, cr: &gtk::cairo::Context) {
        let (x, y, width, height) = self.edge.panel_bounds.get();
        let config = self.config.borrow();
        let edge = config.edge;
        let horizontal = matches!(edge, ScreenEdge::Top | ScreenEdge::Bottom);
        let (start, length, offset) = if horizontal {
            (x, width, self.edge.window.margin(Edge::Left))
        } else {
            (y, height, self.edge.window.margin(Edge::Top))
        };
        let s = crate::edge_surface::scale_px;
        let margin = s(SEARCH_MARGIN);
        let clearance = margin + s(30);
        if length < 2 * clearance {
            return;
        }
        // The popup can be clamped to the screen ends. Keep the tip aligned
        // with the Search button, in popup-local coordinates, through fade-out.
        let origin = self
            .edge
            .outgoing_origin
            .get()
            .or(self.edge.pointer_origin.get());
        let center = f64::from(
            origin
                .map_or(length / 2, |origin| origin - offset - start)
                .clamp(clearance, length - clearance),
        );
        let (x, y, angle) = match edge {
            ScreenEdge::Top => (center, f64::from(margin), 0.),
            ScreenEdge::Bottom => (center, f64::from(height - margin), std::f64::consts::PI),
            ScreenEdge::Left => (f64::from(margin), center, -std::f64::consts::FRAC_PI_2),
            ScreenEdge::Right => (
                f64::from(width - margin),
                center,
                std::f64::consts::FRAC_PI_2,
            ),
        };
        let stroke = if config.theme == config::Theme::Playful && !config.clean_playful() {
            1.5
        } else {
            1.
        };
        // scale_css preserves hairline borders. Keep the arrow stroke matched
        // to that border while scaling the triangle itself.
        let scale = crate::edge_surface::ui_scale();
        let stroke = stroke / scale;
        let _ = cr.save();
        cr.translate(x, y);
        cr.rotate(angle);
        cr.scale(scale, scale);
        cr.new_path();
        cr.move_to(-6., stroke);
        cr.line_to(0., -4.);
        cr.line_to(6., stroke);
        cr.set_source_color(&self.edge.pointer.color());
        let _ = cr.fill_preserve();
        cr.set_source_color(&self.edge.search_popover.color());
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        cr.set_line_width(stroke);
        let _ = cr.stroke();
        let _ = cr.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> Policy {
        Policy {
            transient_visible: true,
            hide_in_fullscreen: true,
            window_active: false,
            strip_active: false,
        }
    }

    #[test]
    fn dormant_tabs_docked_and_back_to_dormant() {
        let id = NoteId::new(1);
        let (state, effects) = transition(EdgeState::Dormant, EdgeEvent::Reveal, policy());
        assert_eq!(state, EdgeState::Tabs);
        assert!(!effects.marker_visible && effects.tabs_visible);
        assert_eq!(effects.strip_input, StripInput::Tabs);
        assert!(!effects.panel_input);
        assert_eq!(effects.strip_keyboard, KeyboardMode::OnDemand);
        let (state, effects) = transition(state, EdgeEvent::Dock(id), policy());
        assert_eq!(state, EdgeState::Docked(id));
        assert_eq!(effects.panel, Some("editor"));
        assert!(effects.tabs_visible && !effects.pointer_visible && effects.panel_input);
        assert_eq!(effects.window_keyboard, KeyboardMode::OnDemand);
        assert_eq!(effects.strip_keyboard, KeyboardMode::None);
        assert_eq!(effects.window_layer, Layer::Overlay);
        // A saved note can switch directly without a hidden Tabs-only frame.
        let next = NoteId::new(2);
        let (state, effects) = transition(state, EdgeEvent::Dock(next), policy());
        assert_eq!(state, EdgeState::Docked(next));
        assert_eq!(effects.panel, Some("editor"));
        assert!(effects.panel_input && !effects.pointer_visible);
        // Closing keeps the tabs open until the leave grace expires.
        let (state, effects) = transition(state, EdgeEvent::CloseDocked, policy());
        assert_eq!(state, EdgeState::Tabs);
        assert_eq!(effects.panel, None);
        let (state, effects) = transition(state, EdgeEvent::Collapse, policy());
        assert_eq!(state, EdgeState::Dormant);
        assert!(effects.marker_visible && !effects.tabs_visible);
        assert_eq!(effects.strip_input, StripInput::Marker);
        assert!(!effects.panel_input && !effects.pointer_visible);
        assert_eq!(effects.strip_keyboard, KeyboardMode::None);
        assert_eq!(effects.window_keyboard, KeyboardMode::None);
    }

    #[test]
    fn search_entry_exit_and_leave_grace() {
        for initial in [EdgeState::Dormant, EdgeState::Tabs] {
            let (state, effects) = transition(initial, EdgeEvent::Search, policy());
            assert_eq!(state, EdgeState::Search);
            assert_eq!(effects.panel, Some("search"));
            assert!(effects.tabs_visible && effects.pointer_visible && effects.panel_input);
            assert_eq!(effects.window_keyboard, KeyboardMode::OnDemand);
            assert_eq!(effects.strip_keyboard, KeyboardMode::None);
            assert_eq!(effects.window_layer, Layer::Top);
            assert_eq!(
                transition(state, EdgeEvent::Collapse, policy()),
                (state, effects)
            );
            let (state, effects) = transition(state, EdgeEvent::CloseSearch, policy());
            assert_eq!(state, EdgeState::Tabs);
            assert_eq!(effects.panel, None);
            assert!(!effects.pointer_visible && !effects.panel_input);
        }
    }

    #[test]
    fn reposition_entry_exit_and_leave_grace() {
        for initial in [EdgeState::Dormant, EdgeState::Tabs] {
            let (state, effects) = transition(initial, EdgeEvent::Reposition, policy());
            assert_eq!(state, EdgeState::Reposition);
            assert_eq!(effects.panel, Some("reposition"));
            assert!(effects.tabs_visible && effects.panel_input);
            assert!(!effects.pointer_visible);
            assert_eq!(effects.window_keyboard, KeyboardMode::OnDemand);
            assert_eq!(
                transition(state, EdgeEvent::Collapse, policy()),
                (state, effects)
            );
            let (state, effects) = transition(state, EdgeEvent::FinishReposition, policy());
            assert_eq!(state, EdgeState::Dormant);
            assert!(effects.marker_visible);
            assert!(!effects.tabs_visible && !effects.panel_input);
        }
    }

    #[test]
    fn hover_leave_and_reveal_preserve_a_docked_note() {
        let state = EdgeState::Docked(NoteId::new(1));
        let expected = transition(state, EdgeEvent::Refresh, policy());
        assert_eq!(transition(state, EdgeEvent::Collapse, policy()), expected);
        assert_eq!(transition(state, EdgeEvent::Reveal, policy()), expected);
        // Search/Reposition require a successful close. Direct note switches
        // pass the coordinator's save/release guards before this transition.
        assert_eq!(transition(state, EdgeEvent::Search, policy()), expected);
        assert_eq!(transition(state, EdgeEvent::Reposition, policy()), expected);
        assert_eq!(
            transition(state, EdgeEvent::Dock(NoteId::new(2)), policy()),
            (EdgeState::Docked(NoteId::new(2)), expected.1)
        );
    }

    #[test]
    fn dnd_and_fullscreen_keep_committed_notes_protected() {
        let hidden = Policy {
            transient_visible: false,
            ..policy()
        };
        for state in [
            EdgeState::Dormant,
            EdgeState::Tabs,
            EdgeState::Search,
            EdgeState::Reposition,
            EdgeState::Docked(NoteId::new(1)),
        ] {
            let (_, effects) = transition(state, EdgeEvent::Visibility, hidden);
            assert!(!effects.strip_visible);
            assert_eq!(effects.window_visible, state.docked_id().is_some());
            assert_eq!(effects.strip_layer, Layer::Top);
            assert_eq!(
                effects.window_layer,
                if state.docked_id().is_some() {
                    Layer::Overlay
                } else {
                    Layer::Top
                }
            );
            let (_, effects) = transition(
                state,
                EdgeEvent::Refresh,
                Policy {
                    hide_in_fullscreen: false,
                    ..policy()
                },
            );
            assert_eq!(effects.strip_layer, Layer::Overlay);
            assert_eq!(effects.window_layer, Layer::Overlay);
        }
    }

    #[test]
    fn explicit_focus_requests_return_to_on_demand() {
        let (_, effects) = transition(EdgeState::Search, EdgeEvent::FocusWindow, policy());
        assert_eq!(effects.window_keyboard, KeyboardMode::Exclusive);
        let (_, effects) = transition(EdgeState::Search, EdgeEvent::WindowFocused, policy());
        assert_eq!(effects.window_keyboard, KeyboardMode::OnDemand);
        let (_, effects) = transition(EdgeState::Tabs, EdgeEvent::FocusStrip, policy());
        assert_eq!(effects.strip_keyboard, KeyboardMode::Exclusive);
        let (_, effects) = transition(EdgeState::Tabs, EdgeEvent::StripFocused, policy());
        assert_eq!(effects.strip_keyboard, KeyboardMode::OnDemand);
        let (_, effects) = transition(
            EdgeState::Search,
            EdgeEvent::FocusWindow,
            Policy {
                window_active: true,
                ..policy()
            },
        );
        assert_eq!(effects.window_keyboard, KeyboardMode::OnDemand);
        let (_, effects) = transition(
            EdgeState::Reposition,
            EdgeEvent::FocusWindow,
            Policy {
                window_active: true,
                ..policy()
            },
        );
        assert_eq!(effects.window_keyboard, KeyboardMode::OnDemand);
        let (_, effects) = transition(
            EdgeState::Tabs,
            EdgeEvent::FocusStrip,
            Policy {
                transient_visible: false,
                ..policy()
            },
        );
        assert_eq!(effects.strip_keyboard, KeyboardMode::OnDemand);
    }
    #[test]
    #[ignore = "requires Wayland and disposable XDG_DATA_HOME/XDG_CONFIG_HOME directories"]
    fn motion_keeps_input_bounds_and_reverses_from_painted_progress() {
        for variable in ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"] {
            assert!(
                std::path::PathBuf::from(std::env::var(variable).unwrap())
                    .starts_with(std::env::temp_dir())
            );
        }
        ui_assets::register().unwrap();
        adw::init().unwrap();
        let settings = gtk::Settings::default().unwrap();
        settings.set_gtk_enable_animations(true);
        Config {
            launch_at_login: false,
            ..Config::default()
        }
        .save(&config::config_path())
        .unwrap();
        let app = gtk::Application::builder()
            .application_id("dev.stickies.MotionRegression")
            .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(None::<&gtk::gio::Cancellable>).unwrap();
        let storage = crate::storage::Storage::open(&crate::storage::database_path()).unwrap();
        for title in ["One", "Two", "Three", "Four"] {
            storage
                .create_note(title, "Body", NoteColor::Green)
                .unwrap();
        }
        let ui = crate::build(&app, &Rc::new(Cell::new(false))).unwrap();
        let settle = |ms| {
            let end = std::time::Instant::now() + Duration::from_millis(ms);
            while std::time::Instant::now() < end {
                while glib::MainContext::default().pending() {
                    glib::MainContext::default().iteration(false);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let intermediate = |phase, value: &dyn Fn() -> f64| {
            let deadline = std::time::Instant::now() + Duration::from_millis(500);
            loop {
                let progress = value();
                if progress > 0. && progress < 1. {
                    return progress;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "{phase}: animation never painted an intermediate frame: {progress}"
                );
                settle(1);
            }
        };
        settle(250);
        assert!(ui.motion_enabled());
        // The dormant marker must keep the same placement on its first reveal.
        let marker = ui.edge.marker_bounds.get();
        ui.reveal();
        assert_eq!(ui.edge.marker_bounds.get(), marker);
        assert_eq!(ui.edge.tabs.last_child().unwrap().opacity(), 0.);
        // Sample the first reveal, including GTK's first tab allocations.
        let extent = (ui.edge.root.width(), ui.edge.root.height());
        let expanded = ui.edge.strip_bounds.get();
        let progress = intermediate("reveal", &|| ui.edge.strip_motion.value());
        let fixed = ui.edge.tabs.first_child().unwrap();
        assert_eq!(
            (fixed.width(), fixed.height()),
            (fixed.width_request(), fixed.height_request())
        );

        assert!(
            progress > 0. && progress < 1.,
            "reveal must have intermediate frames: {progress}"
        );
        let session = ui.note_session(ui.deck.borrow().notes()[0].id).unwrap();
        session.body.set_text("Saved during reveal");
        assert!(session.flush());
        assert_eq!(ui.edge.strip_motion.value(), progress);
        assert_eq!(ui.edge.strip_phase.get(), StripPhase::Revealing);
        assert!(ui.edge.refresh_pending.get());
        assert_eq!(ui.edge.strip_bounds.get(), expanded);
        ui.schedule_hide();
        assert!(ui.edge.deferred_hide.get().is_some());
        settle(240);
        assert_eq!(ui.edge.state(), EdgeState::Tabs);

        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while ui.edge.strip_phase.get() != StripPhase::Settled {
            assert!(
                std::time::Instant::now() < deadline,
                "first reveal did not finish"
            );
            settle(5);
        }
        assert_eq!(ui.edge.strip_phase.get(), StripPhase::Settled);
        assert!(!ui.edge.refresh_pending.get());
        // The 350ms grace starts after reveal finishes, not at the earlier leave.
        settle(150);
        assert_eq!(ui.edge.state(), EdgeState::Tabs);
        ui.schedule_reveal();
        ui.dormant();
        assert_eq!(ui.edge.strip_bounds.get(), expanded);
        let before = intermediate("collapse", &|| ui.edge.strip_motion.value());
        assert!(
            before > 0. && before < 1.,
            "collapse must have intermediate frames: {before}"
        );
        session.body.set_text("Saved during collapse");
        assert!(session.flush());
        assert_eq!(ui.edge.strip_motion.value(), before);
        assert_eq!(ui.edge.strip_phase.get(), StripPhase::Collapsing);
        assert_eq!(ui.edge.strip_bounds.get(), expanded);
        assert!(ui.edge.refresh_pending.get());
        ui.schedule_reveal();
        assert_eq!(ui.edge.state(), EdgeState::Tabs);
        assert_eq!(
            ui.edge.strip_motion.value(),
            before,
            "re-entry must not restart progress"
        );
        assert_eq!(ui.edge.strip_bounds.get(), expanded);
        settle(250);
        assert_eq!(ui.edge.strip_phase.get(), StripPhase::Settled);
        ui.dormant();
        settle(200);
        assert_eq!(ui.edge.strip_bounds.get(), ui.edge.marker_bounds.get());
        assert!(!ui.edge.tabs.is_visible());
        ui.schedule_reveal();
        settle(185);
        assert_eq!(ui.edge.strip_phase.get(), StripPhase::Revealing);
        let before = ui.edge.strip_motion.value();
        ui.schedule_hide();
        settle(15);
        ui.schedule_reveal();
        assert!(ui.edge.strip_motion.value() >= before);
        assert!(ui.edge.deferred_hide.get().is_none());
        settle(500);
        assert_eq!(ui.edge.state(), EdgeState::Tabs);
        ui.show_edge_search();
        let before = intermediate("search open", &|| ui.edge.panel_motion.value());
        assert!(before > 0. && before < 1., "panel must fade: {before}");
        ui.edge.edge_search.set_text("Four");
        ui.refresh_edge_search();
        assert_eq!(
            ui.edge.panel_motion.value(),
            1.,
            "typing must finish the opening fade immediately"
        );
        assert!(!ui.edge.panel_motion.is_running());
        settle(150);
        ui.close_edge_search();
        settle(150);
        assert!(!ui.edge.stack.is_visible());
        for index in 0..20 {
            storage
                .create_note(&format!("Result {index:02}"), "Body", NoteColor::Blue)
                .unwrap();
        }
        ui.show_edge_search();
        settle(160);
        let search_focus = gtk::prelude::RootExt::focus(&ui.edge.window).unwrap();
        assert!(
            search_focus == ui.edge.edge_search.clone().upcast::<gtk::Widget>()
                || search_focus.is_ancestor(&ui.edge.edge_search)
        );
        ui.edge
            .search_results
            .select_row(ui.edge.search_results.row_at_index(15).as_ref());
        assert!(ui.keep_search_selection_visible());
        let check_selection = |phase| {
            let row = ui.edge.search_results.selected_row().unwrap();
            let bounds = row.compute_bounds(&ui.edge.search_results).unwrap();
            let adjustment = ui.edge.search_scroll.vadjustment();
            assert!(f64::from(bounds.y()) >= adjustment.value() - 1.);
            assert!(
                f64::from(bounds.y() + bounds.height())
                    <= adjustment.value() + adjustment.page_size() + 1.,
                "{phase}: row={bounds:?}, value={}, page={}, upper={}",
                adjustment.value(),
                adjustment.page_size(),
                adjustment.upper()
            );
            assert_eq!(
                gtk::prelude::RootExt::focus(&ui.edge.window),
                Some(search_focus.clone())
            );
        };
        check_selection("selection");
        ui.refresh_edge_search();
        settle(100);
        check_selection("refresh");
        for _ in 0..3 {
            ui.close_edge_search();
            let before = intermediate("search close", &|| ui.edge.panel_motion.value());
            assert!(before > 0. && before < 1.);
            ui.show_edge_search();
            assert_eq!(ui.edge.panel_motion.value(), before);
            // GTK stores widget opacity at 8-bit precision.
            assert!((ui.edge.stack.opacity() - before).abs() <= 1. / 255.);
            assert!((ui.edge.search_popover.opacity() - before).abs() <= 1. / 255.);
            settle(160);
            assert_eq!(ui.edge.panel_motion.value(), 1.);
        }
        ui.close_edge_search();
        settle(160);
        // The outgoing pointer must retain its geometry even when the panel is
        // clamped against a screen end and its origin differs from its center.
        let pointer_pixels = || {
            let (width, height) = ui.note_limits();
            let mut surface =
                gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, width, height)
                    .unwrap();
            {
                let cr = gtk::cairo::Context::new(&surface).unwrap();
                ui.draw_pointer(&cr);
            }
            surface.data().unwrap().to_vec()
        };
        for edge in [
            ScreenEdge::Left,
            ScreenEdge::Right,
            ScreenEdge::Top,
            ScreenEdge::Bottom,
        ] {
            for offset in [0., 1.] {
                let mut config = ui.config.borrow().clone();
                config.edge = edge;
                config.marker_offset = offset;
                ui.change_settings(config).unwrap();
                let id = ui.deck.borrow().notes()[0].id;
                ui.open_docked(id);
                settle(160);
                assert!(ui.close_docked());
                settle(160);
                assert!(ui.edge.outgoing_origin.get().is_none());
                ui.show_edge_search();
                settle(160);
                let before = pointer_pixels();
                ui.close_edge_search();
                assert_eq!(
                    pointer_pixels(),
                    before,
                    "search pointer moved on close: {edge:?}/{offset}"
                );
                settle(160);
            }
        }
        ui.begin_reposition().unwrap();
        assert_eq!(ui.edge.strip_phase.get(), StripPhase::Settled);
        assert_eq!(ui.edge.stack.opacity(), 1.);
        ui.finish_reposition(false).unwrap();
        ui.config.borrow_mut().reduced_motion = true;
        ui.reveal();
        assert_eq!(ui.edge.strip_phase.get(), StripPhase::Settled);
        ui.dormant();
        assert_eq!(ui.edge.strip_bounds.get(), ui.edge.marker_bounds.get());
        ui.config.borrow_mut().reduced_motion = false;
        settings.set_gtk_enable_animations(false);
        ui.reveal();
        assert_eq!(ui.edge.strip_phase.get(), StripPhase::Settled);
        assert_eq!(ui.edge.strip_motion.value(), 1.);
        assert_eq!((ui.edge.root.width(), ui.edge.root.height()), extent);
        // Cancel a queued start before its first tick, then unmap during another.
        settings.set_gtk_enable_animations(true);
        ui.dormant();
        settings.set_gtk_enable_animations(false);
        assert_eq!(ui.edge.strip_phase.get(), StripPhase::Settled);
        settings.set_gtk_enable_animations(true);
        ui.reveal();
        ui.edge.strip_window.set_visible(false);
        assert_eq!(ui.edge.strip_phase.get(), StripPhase::Settled);
        assert!(!ui.edge.strip_motion.is_running());
        ui.edge.window.close();
        ui.edge.strip_window.close();
    }
    #[test]
    #[ignore = "requires Wayland and disposable XDG directories"]
    fn hover_keeps_titles_attached_and_preserves_clicks() {
        for variable in ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"] {
            assert!(
                std::path::PathBuf::from(std::env::var(variable).unwrap())
                    .starts_with(std::env::temp_dir())
            );
        }
        ui_assets::register().unwrap();
        adw::init().unwrap();
        gtk::Settings::default()
            .unwrap()
            .set_gtk_enable_animations(true);
        Config {
            tab_layout: config::TabLayout::Stacked,
            launch_at_login: false,
            ..Config::default()
        }
        .save(&config::config_path())
        .unwrap();
        let app = gtk::Application::builder()
            .application_id("dev.stickies.HoverRegression")
            .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(None::<&gtk::gio::Cancellable>).unwrap();
        let storage = crate::storage::Storage::open(&crate::storage::database_path()).unwrap();
        storage
            .create_note("Groceries", "Body", NoteColor::Green)
            .unwrap();
        storage
            .create_note("Reading", "Body", NoteColor::Pink)
            .unwrap();
        let ui = crate::build(&app, &Rc::new(Cell::new(false))).unwrap();
        let settle = |ms| {
            let end = std::time::Instant::now() + Duration::from_millis(ms);
            while std::time::Instant::now() < end {
                while glib::MainContext::default().pending() {
                    glib::MainContext::default().iteration(false);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let capture = |name: &str| {
            if let Ok(directory) = std::env::var("STICKIES_HOVER_CAPTURES") {
                let snapshot = gtk::Snapshot::new();
                gtk::WidgetPaintable::new(Some(&ui.edge.strip_root)).snapshot(
                    &snapshot,
                    ui.edge.strip_root.width() as f64,
                    ui.edge.strip_root.height() as f64,
                );
                let (x, y, w, h) = ui.edge.strip_bounds.get();
                let (sw, sh) = ui.note_limits();
                let left = (x - 8).max(0);
                let top = (y - 8).max(0);
                let bounds = gtk::graphene::Rect::new(
                    left as f32,
                    top as f32,
                    ((x + w + 8).min(sw) - left) as f32,
                    ((y + h + 8).min(sh) - top) as f32,
                );
                ui.edge
                    .strip_window
                    .renderer()
                    .unwrap()
                    .render_texture(snapshot.to_node().unwrap(), Some(&bounds))
                    .save_to_png(std::path::Path::new(&directory).join(format!("{name}.png")))
                    .unwrap();
            }
        };
        settle(250);
        ui.reveal();
        settle(400);
        let hover_at = |index: Option<usize>, offset: f64| {
            let fixed = ui.edge.tabs.first_child().unwrap();
            let tab = fixed.first_child().unwrap();
            let horizontal = matches!(
                ui.config.borrow().edge,
                ScreenEdge::Top | ScreenEdge::Bottom
            );
            let size = if horizontal {
                tab.width_request()
            } else {
                tab.height_request()
            };
            let (gap, inset) = tab_spacing(&ui.config.borrow());
            let along = f64::from(inset)
                + index.unwrap_or(0) as f64 * f64::from(size + gap)
                + f64::from(size) / 2.
                + offset;
            let (x, y) = if horizontal {
                (along, 12.)
            } else {
                (12., along)
            };
            for controller in fixed.observe_controllers().iter::<glib::Object>().flatten() {
                if let Ok(motion) = controller.downcast::<gtk::EventControllerMotion>() {
                    if index.is_some() {
                        motion.emit_by_name::<()>("motion", &[&x, &y]);
                    } else {
                        motion.emit_by_name::<()>("leave", &[]);
                    }
                }
            }
        };
        let hover = |index| hover_at(index, 0.);
        hover(Some(0));
        settle(45);
        let progress = ui.edge.tab_hover.borrow()[0].value();
        assert!(progress > 0. && progress < 1.);
        hover_at(Some(0), 8.);
        assert_eq!(ui.edge.tab_hover.borrow()[0].value(), progress);
        assert!(
            ui.edge
                .tabs
                .first_child()
                .unwrap()
                .downcast_ref::<TabLayout>()
                .unwrap()
                .imp()
                .pointer
                .get()
                > 0.,
            "the hover destination must follow movement within a tab"
        );
        settle(240);
        assert!(ui.edge.tab_hover.borrow()[0].value() > 0.9);
        assert!(ui.edge.tab_hover.borrow()[0].value() < 1.);
        assert!(ui.edge.tab_hover.borrow()[1].value() > 0.25);
        hover(Some(0));
        settle(240);
        assert_eq!(ui.edge.tab_hover.borrow()[0].value(), 1.);
        assert!((ui.edge.tab_hover.borrow()[1].value() - 0.25).abs() < 0.001);
        let progress = ui.edge.tab_hover.borrow()[0].value();
        let fixed = ui
            .edge
            .tabs
            .first_child()
            .unwrap()
            .downcast::<gtk::Fixed>()
            .unwrap();
        let tab = fixed.first_child().unwrap();
        let origin = gtk::graphene::Point::new(0., 0.);
        let before = fixed
            .child_transform(&tab)
            .unwrap()
            .transform_point(&origin);
        hover(Some(1));
        assert_eq!(ui.edge.tab_hover.borrow()[0].value(), progress);
        let after = fixed
            .child_transform(&tab)
            .unwrap()
            .transform_point(&origin);
        assert!(
            (after.x() - before.x()).abs() < 0.01 && (after.y() - before.y()).abs() < 0.01,
            "switching tabs must preserve the painted hover transform"
        );
        settle(45);
        let progress = ui.edge.tab_hover.borrow()[1].value();
        hover(None);
        assert_eq!(ui.edge.tab_hover.borrow()[1].value(), progress);
        settle(240);
        assert!(
            ui.edge
                .tab_hover
                .borrow()
                .iter()
                .all(|hover| hover.value() == 0.)
        );
        let extent = (ui.edge.strip_root.width(), ui.edge.strip_root.height());
        use config::{
            Appearance,
            TabLayout::{Classic, Stacked},
            Theme,
        };
        for (theme, appearance, layout, name) in [
            (Theme::Paper, Appearance::Light, Stacked, "paper"),
            (Theme::Playful, Appearance::Light, Stacked, "playful"),
            (
                Theme::Playful,
                Appearance::Light,
                Classic,
                "playful-classic",
            ),
            (Theme::Notebook, Appearance::Light, Stacked, "notebook"),
            (Theme::Minimal, Appearance::Light, Stacked, "minimal-light"),
            (Theme::Minimal, Appearance::Dark, Stacked, "minimal-dark"),
        ] {
            for edge in [
                ScreenEdge::Left,
                ScreenEdge::Right,
                ScreenEdge::Top,
                ScreenEdge::Bottom,
            ] {
                let mut config = ui.config.borrow().clone();
                config.tab_layout = layout;
                config.theme = theme;
                config.appearance = appearance;
                config.edge = edge;
                config.reduced_motion = true;
                ui.change_settings(config).unwrap();
                ui.reveal();
                settle(80);
                let prefix = format!("{name}-{edge:?}").to_lowercase();
                let fixed = ui.edge.tabs.first_child().unwrap();
                let tab = fixed.first_child().unwrap();
                let base = tab.compute_bounds(&ui.edge.strip_root).unwrap();
                let neighbor = tab.next_sibling().unwrap();
                let adjacent = neighbor.compute_bounds(&ui.edge.strip_root).unwrap();
                let size = (fixed.width(), fixed.height());
                let input = ui.strip_input_bounds();
                capture(&format!("{prefix}-normal"));
                hover(Some(0));
                settle(40);
                let hovered = tab.compute_bounds(&ui.edge.strip_root).unwrap();
                if layout == Classic {
                    let movement = (hovered.x() - base.x(), hovered.y() - base.y());
                    let expected = match edge {
                        ScreenEdge::Left => (4., 0.),
                        ScreenEdge::Right => (-4., 0.),
                        ScreenEdge::Top => (0., 4.),
                        ScreenEdge::Bottom => (0., -4.),
                    };
                    assert_eq!(movement, expected);
                    assert_eq!(
                        (hovered.width(), hovered.height()),
                        (base.width(), base.height())
                    );
                    assert_eq!(
                        neighbor.compute_bounds(&ui.edge.strip_root).unwrap(),
                        adjacent
                    );
                } else {
                    assert!((hovered.width() / base.width() - 1.24).abs() < 0.001);
                    assert!((hovered.height() / base.height() - 1.24).abs() < 0.001);
                }
                assert_eq!(ui.edge.tab_hover.borrow()[0].value(), 1.);
                assert!(!ui.edge.tab_hover.borrow()[0].is_running());
                let (screen_width, screen_height) = ui.note_limits();
                let gap = match edge {
                    ScreenEdge::Left => hovered.x(),
                    ScreenEdge::Right => screen_width as f32 - hovered.x() - hovered.width(),
                    ScreenEdge::Top => hovered.y(),
                    ScreenEdge::Bottom => screen_height as f32 - hovered.y() - hovered.height(),
                };
                assert!(gap.abs() < 0.01, "hover left an edge gap: {edge:?}/{gap}");
                assert_eq!((fixed.width(), fixed.height()), size);
                assert_eq!(
                    ui.strip_input_bounds(),
                    input,
                    "hover must not resize the input region per frame"
                );
                assert!(hovered.x() >= input.0 as f32 && hovered.y() >= input.1 as f32);
                assert!(hovered.x() + hovered.width() <= (input.0 + input.2) as f32 + 0.01);
                assert!(hovered.y() + hovered.height() <= (input.1 + input.3) as f32 + 0.01);
                let (px, py) = match edge {
                    ScreenEdge::Left => {
                        (base.x() + base.width() + 0.5, base.y() + base.height() / 2.)
                    }
                    ScreenEdge::Right => (base.x() - 0.5, base.y() + base.height() / 2.),
                    ScreenEdge::Top => {
                        (base.x() + base.width() / 2., base.y() + base.height() + 0.5)
                    }
                    ScreenEdge::Bottom => (base.x() + base.width() / 2., base.y() - 0.5),
                };
                let picked = ui
                    .edge
                    .strip_root
                    .pick(px as f64, py as f64, gtk::PickFlags::DEFAULT)
                    .unwrap();
                assert!(
                    picked == tab || picked.is_ancestor(&tab),
                    "edge title must receive clicks"
                );
                capture(&format!("{prefix}-hover"));
                tab.clone()
                    .downcast::<gtk::Button>()
                    .unwrap()
                    .emit_clicked();
                settle(60);
                assert!(
                    ui.edge.state().docked_id().is_some(),
                    "hovered tab must open its note"
                );
                capture(&format!("{prefix}-selected-hover"));
                crate::text_editing::capture_native(&format!("{prefix}-bridge"));
                assert!(ui.close_docked());
                settle(40);
                assert_eq!(
                    (ui.edge.strip_root.width(), ui.edge.strip_root.height()),
                    extent
                );
            }
        }
        let mut config = ui.config.borrow().clone();
        config.reduced_motion = false;
        ui.change_settings(config).unwrap();
        gtk::Settings::default()
            .unwrap()
            .set_gtk_enable_animations(true);
        hover(Some(0));
        settle(35);
        gtk::Settings::default()
            .unwrap()
            .set_gtk_enable_animations(false);
        assert_eq!(ui.edge.tab_hover.borrow()[0].value(), 1.);
        assert!(!ui.edge.tab_hover.borrow()[0].is_running());
        ui.begin_reposition().unwrap();
        assert!(
            ui.edge
                .tab_hover
                .borrow()
                .iter()
                .all(|hover| hover.value() == 0. && !hover.is_running())
        );
        ui.finish_reposition(false).unwrap();
        ui.edge.window.close();
        ui.edge.strip_window.close();
    }
}

#[cfg(test)]
mod feedback_tests {
    use super::*;
    #[test]
    #[ignore = "requires isolated Wayland, private bus and disposable XDG directories"]
    fn quick_search_native_popup_uses_the_requested_panel_position() {
        for key in ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"] {
            assert!(std::path::Path::new(&std::env::var(key).unwrap()).starts_with("/tmp"));
        }
        ui_assets::register().unwrap();
        adw::init().unwrap();
        let app = gtk::Application::builder()
            .application_id("dev.stickies.SearchPlacementRegression")
            .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(None::<&gtk::gio::Cancellable>).unwrap();
        let storage = crate::storage::Storage::open(&crate::storage::database_path()).unwrap();
        for index in 0..12 {
            storage
                .create_note(&format!("Note {index}"), "café 東京", NoteColor::Blue)
                .unwrap();
        }
        let settle = || {
            let end = std::time::Instant::now() + Duration::from_millis(250);
            while std::time::Instant::now() < end {
                while glib::MainContext::default().iteration(false) {}
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        for edge in [
            ScreenEdge::Right,
            ScreenEdge::Left,
            ScreenEdge::Top,
            ScreenEdge::Bottom,
        ] {
            Config {
                edge,
                ..Config::default()
            }
            .save(&crate::config::config_path())
            .unwrap();
            // Each edge starts with a new, not-yet-allocated parent surface.
            let ui = crate::build(&app, &Rc::new(Cell::new(false))).unwrap();
            let layouts = Rc::new(RefCell::new(Vec::new()));
            let positions = layouts.clone();
            let weak = Rc::downgrade(&ui);
            ui.edge.search_popover.connect_realize(move |popover| {
                let positions = positions.clone();
                let weak = weak.clone();
                // Map precedes the async configure. Check the first configured
                // layout and every later one, before relying on a settled frame.
                popover
                    .surface()
                    .unwrap()
                    .connect_layout(move |surface, _, _| {
                        let ui = weak.upgrade().unwrap();
                        if ui.edge.state().is_searching() {
                            let popup = surface.downcast_ref::<gtk::gdk::Popup>().unwrap();
                            let (x, y, _, _) = ui.edge.panel_bounds.get();
                            positions.borrow_mut().push((
                                popup.position_x(),
                                popup.position_y(),
                                x,
                                y,
                            ));
                        }
                    });
            });
            ui.show_edge_search();
            settle();
            assert!(
                ui.edge.search_popover.is_mapped(),
                "{edge:?}: initial opening"
            );
            assert!(
                ui.edge.tabs.is_mapped(),
                "{edge:?}: title strip must remain visible"
            );
            assert_eq!(ui.edge.strip_motion.value(), 1.);
            let first_layouts = layouts.borrow().len();
            assert!(first_layouts > 0);
            ui.close_edge_search();
            settle();
            assert!(!ui.edge.search_popover.is_mapped());
            // Use the same button callback as a strip click for the second opening.
            ui.edge
                .tabs
                .last_child()
                .unwrap()
                .first_child()
                .unwrap()
                .next_sibling()
                .unwrap()
                .downcast::<gtk::Button>()
                .unwrap()
                .emit_clicked();
            settle();
            assert!(
                ui.edge.search_popover.is_mapped(),
                "{edge:?}: strip opening"
            );
            assert!(layouts.borrow().len() > first_layouts);
            for &(actual_x, actual_y, x, y) in layouts.borrow().iter() {
                assert!(
                    (actual_x - x).abs() <= 10 && (actual_y - y).abs() <= 10,
                    "{edge:?}: native popup at {actual_x}, {actual_y}; requested panel at {x}, {y}"
                );
            }
            ui.close_edge_search();
            ui.edge.window.close();
            ui.edge.strip_window.close();
            settle();
        }
        // Closing before the first allocation must cancel the queued popup.
        let ui = crate::build(&app, &Rc::new(Cell::new(false))).unwrap();
        ui.show_edge_search();
        ui.close_edge_search();
        settle();
        assert!(!ui.edge.search_popover.is_mapped());
        assert!(!ui.edge.state().is_searching());
        ui.edge.window.close();
        ui.edge.strip_window.close();
    }

    #[test]
    #[ignore = "requires Wayland and disposable XDG directories"]
    fn stacked_tabs_and_markers_keep_clicks_and_bounds_on_every_edge() {
        for key in ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"] {
            assert!(std::path::Path::new(&std::env::var(key).unwrap()).starts_with("/tmp"));
        }
        ui_assets::register().unwrap();
        adw::init().unwrap();
        let app = gtk::Application::builder()
            .application_id("dev.stickies.StackedCheck")
            .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(None::<&gtk::gio::Cancellable>).unwrap();
        let storage = crate::storage::Storage::open(&crate::storage::database_path()).unwrap();
        for title in ["Shopping", "Ideas", "Weekend", "Reading"] {
            storage
                .create_note(title, "Body", NoteColor::Yellow)
                .unwrap();
        }
        let ui = crate::build(&app, &Rc::new(Cell::new(false))).unwrap();
        let settle = || {
            let end = std::time::Instant::now() + Duration::from_millis(500);
            while std::time::Instant::now() < end {
                while glib::MainContext::default().iteration(false) {}
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        for edge in [
            ScreenEdge::Left,
            ScreenEdge::Right,
            ScreenEdge::Top,
            ScreenEdge::Bottom,
        ] {
            for reduced in [false, true] {
                let mut config = ui.config.borrow().clone();
                config.edge = edge;
                config.reduced_motion = reduced;
                config.tab_layout = config::TabLayout::Stacked;
                config.marker_style = if reduced {
                    config::MarkerStyle::Bar
                } else {
                    config::MarkerStyle::Dots
                };
                ui.change_settings(config).unwrap();
                ui.dormant();
                settle();
                let marker = ui.edge.marker.first_child().unwrap();
                if reduced {
                    assert!(marker.has_css_class("marker-line"));
                    assert!(marker.next_sibling().is_none());
                } else {
                    assert!(marker.has_css_class("marker-dot"));
                    assert_eq!(marker.width(), marker.height());
                    assert!(marker.next_sibling().is_some());
                    crate::text_editing::capture_native(&format!("{edge:?}-marker"));
                }
                ui.reveal();
                settle();
                let fixed = ui
                    .edge
                    .tabs
                    .first_child()
                    .unwrap()
                    .downcast::<gtk::Fixed>()
                    .unwrap();
                let tabs: Vec<_> = {
                    let mut tabs = Vec::new();
                    let mut child = fixed.first_child();
                    while let Some(tab) = child {
                        child = tab.next_sibling();
                        tabs.push(tab);
                    }
                    tabs
                };
                assert!(tabs.iter().all(|tab| tab.tooltip_text().is_none()));
                let horizontal = matches!(edge, ScreenEdge::Top | ScreenEdge::Bottom);
                let size = if horizontal {
                    tabs[0].width_request()
                } else {
                    tabs[0].height_request()
                };
                let (gap, inset) = tab_spacing(&ui.config.borrow());
                let along = f64::from(inset + size + gap) + f64::from(size) / 2.;
                let (x, y) = if horizontal {
                    (along, 12.)
                } else {
                    (12., along)
                };
                let input = ui.strip_input_bounds();
                for controller in fixed.observe_controllers().iter::<glib::Object>().flatten() {
                    if let Ok(motion) = controller.downcast::<gtk::EventControllerMotion>() {
                        motion.emit_by_name::<()>("motion", &[&x, &y]);
                    }
                }
                settle();
                assert!(
                    (ui.edge.tab_hover.borrow()[1].value() - 1.).abs() < 0.001,
                    "edge={edge:?} reduced={reduced} v1={} v0={}",
                    ui.edge.tab_hover.borrow()[1].value(),
                    ui.edge.tab_hover.borrow()[0].value(),
                );
                assert!((ui.edge.tab_hover.borrow()[0].value() - 0.25).abs() < 0.001);
                assert_eq!(
                    fixed
                        .downcast_ref::<TabLayout>()
                        .unwrap()
                        .imp()
                        .pointer
                        .get(),
                    1.
                );
                assert_eq!(ui.strip_input_bounds(), input);
                for tab in &tabs {
                    let bounds = tab.compute_bounds(&ui.edge.strip_root).unwrap();
                    assert!(
                        bounds.x() >= input.0 as f32 - 0.01 && bounds.y() >= input.1 as f32 - 0.01
                    );
                    assert!(
                        bounds.x() + bounds.width() <= (input.0 + input.2) as f32 + 0.01
                            && bounds.y() + bounds.height() <= (input.1 + input.3) as f32 + 0.01
                    );
                }
                if let Ok(path) = std::env::var("STICKIES_EDGE_CAPTURES") {
                    std::fs::create_dir_all(&path).unwrap();
                    let snapshot = gtk::Snapshot::new();
                    gtk::WidgetPaintable::new(Some(&ui.edge.strip_root)).snapshot(
                        &snapshot,
                        ui.edge.strip_root.width() as f64,
                        ui.edge.strip_root.height() as f64,
                    );
                    let bounds = gtk::graphene::Rect::new(
                        input.0 as f32,
                        input.1 as f32,
                        input.2 as f32,
                        input.3 as f32,
                    );
                    ui.edge
                        .strip_window
                        .renderer()
                        .unwrap()
                        .render_texture(snapshot.to_node().unwrap(), Some(&bounds))
                        .save_to_png(
                            std::path::Path::new(&path)
                                .join(format!("stacked-{edge:?}-{reduced}.png")),
                        )
                        .unwrap();
                }
                let id = ui.deck.borrow().notes()[1].id;
                for controller in fixed.observe_controllers().iter::<glib::Object>().flatten() {
                    if let Ok(click) = controller.downcast::<gtk::GestureClick>() {
                        click.emit_by_name::<()>("released", &[&1i32, &x, &y]);
                    }
                }
                assert_eq!(ui.edge.state(), EdgeState::Docked(id));
                assert!(ui.close_docked());
            }
        }
        ui.edge.window.close();
        ui.edge.strip_window.close();
    }
    #[test]
    #[ignore = "requires Wayland and disposable XDG directories"]
    fn individual_collection_guards_and_edge_undo_lifetime() {
        for key in ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"] {
            assert!(std::path::Path::new(&std::env::var(key).unwrap()).starts_with("/tmp"));
        }
        ui_assets::register().unwrap();
        adw::init().unwrap();
        Config {
            reduced_motion: true,
            ..Config::default()
        }
        .save(&config::config_path())
        .unwrap();
        let app = gtk::Application::builder()
            .application_id("dev.stickies.EdgeUndoCheck")
            .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(None::<&gtk::gio::Cancellable>).unwrap();
        let storage = crate::storage::Storage::open(&crate::storage::database_path()).unwrap();
        let id = storage
            .create_note("Keep me", "Original", NoteColor::Green)
            .unwrap()
            .id;
        storage.set_note_pinned(id, true).unwrap();
        let ui = crate::build(&app, &Rc::new(Cell::new(false))).unwrap();
        let settle = |ms| {
            let end = std::time::Instant::now() + Duration::from_millis(ms);
            while std::time::Instant::now() < end {
                while glib::MainContext::default().iteration(false) {}
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        ui.open_docked(id);
        settle(200);
        let editor = ui.edge.docked.borrow().clone().unwrap();
        let db = rusqlite::Connection::open(crate::storage::database_path()).unwrap();
        db.execute_batch("CREATE TRIGGER reject_note_save BEFORE UPDATE ON notes BEGIN SELECT RAISE(FAIL, 'save rejected'); END;").unwrap();
        editor.body.buffer().set_text("Saved before delete");
        assert!(editor.controls.archive.is_none());
        editor.controls.delete.emit_clicked();
        assert_eq!(ui.edge.state(), EdgeState::Docked(id));
        assert!(storage.load_note(id).is_ok());
        assert!(ui.edge.toast_note.get().is_none());
        db.execute_batch("DROP TRIGGER reject_note_save;").unwrap();
        assert!(ui.close_docked());
        assert_eq!(storage.load_note(id).unwrap().body, "Saved before delete");
        ui.open_separate(id);
        settle(200);
        let separate = ui.separate.borrow().get(&id).unwrap().editor.clone();
        separate.controls.delete.emit_clicked();
        settle(200);
        assert!(!ui.separate.borrow().contains_key(&id));
        assert!(ui.manager.borrow().is_none());
        assert_eq!(ui.edge.toast_note.get(), Some(id));
        assert_eq!(ui.edge.delete_toast.opacity(), 1.);
        assert!(!ui.edge.toast_motion.is_running());
        assert_eq!(ui.edge.strip_window.layer(), Layer::Overlay);
        ui.dnd.set(true);
        ui.update_visibility();
        assert!(ui.edge.strip_window.is_visible());
        ui.edge.undo_delete.emit_clicked();
        settle(100);
        assert!(storage.load_note(id).unwrap().pinned);
        assert!(!storage.is_archived(id).unwrap());
        assert!(ui.edge.toast_note.get().is_none());
        // The same storage path also preserves an archived note's previous collection.
        storage.archive_note(id).unwrap();
        crate::manager::change_collection(&storage, id, crate::manager::ManagerChange::Delete)
            .unwrap();
        ui.show_delete_toast(id);
        ui.edge.undo_delete.emit_clicked();
        assert!(storage.is_archived(id).unwrap());
        assert!(
            storage
                .search_notes(
                    crate::storage::NoteCollection::Archived,
                    "",
                    crate::storage::NoteSort::Recent
                )
                .unwrap()
                .iter()
                .find(|n| n.id == id)
                .unwrap()
                .pinned
        );
        let first = storage
            .create_note("First", "Body", NoteColor::Blue)
            .unwrap()
            .id;
        let second = storage
            .create_note("Second", "Body", NoteColor::Pink)
            .unwrap()
            .id;
        crate::manager::change_collection(&storage, first, crate::manager::ManagerChange::Delete)
            .unwrap();
        ui.show_delete_toast(first);
        let old = glib::MainContext::default()
            .find_source_by_id(ui.edge.toast_timeout.borrow().as_ref().unwrap())
            .unwrap();
        crate::manager::change_collection(&storage, second, crate::manager::ManagerChange::Delete)
            .unwrap();
        ui.show_delete_toast(second);
        assert!(old.is_destroyed());
        assert_eq!(ui.edge.toast_note.get(), Some(second));
        assert_eq!(
            app.windows().len(),
            2,
            "the toast must reuse the existing strip surface"
        );
        for edge in [
            ScreenEdge::Left,
            ScreenEdge::Right,
            ScreenEdge::Top,
            ScreenEdge::Bottom,
        ] {
            for offset in [0., 1.] {
                ui.config.borrow_mut().edge = edge;
                ui.config.borrow_mut().marker_offset = offset;
                ui.edge.strip_offset.set(None);
                ui.place_edge();
                settle(50);
                let (x, y, w, h) = ui.edge.toast_bounds.get();
                let (sw, sh) = ui.note_limits();
                assert!(w > 0 && h > 0 && x >= 0 && y >= 0 && x + w <= sw && y + h <= sh);
                // The toast bounds are the strip surface's primary input. Input
                // also covers the strip itself, so it stays clickable beside
                // the toast.
                assert_eq!(
                    ui.strip_input_bounds(),
                    ui.edge.toast_bounds.get(),
                    "the toast bounds must be the strip surface's primary input"
                );
                let (_, _, strip_width, strip_height) = ui.edge.strip_bounds.get();
                assert!(
                    strip_width > 0 && strip_height > 0,
                    "the strip must keep its own bounds beside the toast"
                );
            }
        }
        for (theme, appearance, name) in [
            (config::Theme::Paper, config::Appearance::Light, "paper"),
            (config::Theme::Playful, config::Appearance::Light, "playful"),
            (
                config::Theme::Notebook,
                config::Appearance::Light,
                "notebook",
            ),
            (
                config::Theme::Minimal,
                config::Appearance::Light,
                "minimal-light",
            ),
            (
                config::Theme::Minimal,
                config::Appearance::Dark,
                "minimal-dark",
            ),
        ] {
            ui.config.borrow_mut().theme = theme;
            ui.config.borrow_mut().appearance = appearance;
            ui.place_edge();
            settle(100);
            crate::text_editing::capture_native(&format!("{name}-edge-undo"));
        }
        ui.show_delete_toast(second);
        settle(5800);
        assert_eq!(
            ui.edge.toast_note.get(),
            Some(second),
            "toast must last six seconds"
        );
        settle(450);
        assert!(ui.edge.toast_note.get().is_none());
        assert!(!ui.edge.delete_toast.is_visible());
        assert!(ui.edge.toast_timeout.borrow().is_none());
        ui.dnd.set(false);
        ui.update_visibility();
        // An animated toast uses the existing 120ms helper; reduced motion above skipped it.
        ui.config.borrow_mut().reduced_motion = false;
        gtk::Settings::default()
            .unwrap()
            .set_gtk_enable_animations(true);
        settle(100);
        ui.show_delete_toast(second);
        settle(45);
        assert!(ui.edge.toast_motion.value() > 0. && ui.edge.toast_motion.value() < 1.);
        settle(200);
        assert_eq!(ui.edge.toast_motion.value(), 1.);
        ui.hide_delete_toast();
        settle(250);
        assert!(ui.edge.toast_note.get().is_none());
        ui.edge.window.close();
        ui.edge.strip_window.close();
    }
}
