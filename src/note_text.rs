//! Native text editing with readable underline/strike strokes for every bundled font.
//! Tags and stored spans stay unchanged; only decoration painting differs.
use gtk::{glib, prelude::*, subclass::prelude::*};

mod imp {
    use super::*;
    #[derive(Default)]
    pub struct NoteText {
        pub(super) stroke: std::cell::RefCell<Option<(gtk::TextChildAnchor, std::time::Instant)>>,
        buffer_handlers: std::cell::RefCell<Option<(gtk::TextBuffer, Vec<glib::SignalHandlerId>)>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for NoteText {
        const NAME: &'static str = "StickiesNoteText";
        type Type = super::NoteText;
        type ParentType = gtk::TextView;
    }
    impl ObjectImpl for NoteText {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj()
                .connect_buffer_notify(|view| view.imp().bind_buffer());
            self.bind_buffer();
        }
        fn dispose(&self) {
            self.disconnect_buffer();
        }
    }
    impl NoteText {
        fn disconnect_buffer(&self) {
            if let Some((buffer, handlers)) = self.buffer_handlers.borrow_mut().take() {
                for handler in handlers {
                    buffer.disconnect(handler);
                }
            }
        }
        fn bind_buffer(&self) {
            self.disconnect_buffer();
            self.stroke.take();
            let buffer = self.obj().buffer();
            // These tags carry stored spans, without a native decoration property.
            // Repaint after applying/removing one, including history restoration.
            let handlers = ["apply-tag", "remove-tag"].map(|signal| {
                let weak = self.obj().downgrade();
                buffer.connect_local(signal, true, move |_| {
                    if let Some(view) = weak.upgrade() {
                        view.queue_draw();
                    }
                    None
                })
            });
            self.buffer_handlers
                .replace(Some((buffer, handlers.into())));
            self.obj().queue_draw();
        }
    }
    impl WidgetImpl for NoteText {}
    impl TextViewImpl for NoteText {
        fn copy_clipboard(&self) {
            let view = self.obj();
            if crate::text_editing::copy_selection(view.upcast_ref()).is_none() {
                self.parent_copy_clipboard();
            }
        }
        fn cut_clipboard(&self) {
            let view = self.obj();
            if !view.is_editable() {
                // Native cut still copies from a read-only view; only deletion stops.
                if crate::text_editing::copy_selection(view.upcast_ref()).is_none() {
                    self.parent_cut_clipboard();
                }
                return;
            }
            let buffer = view.buffer();
            if let Some((mut start, mut end)) =
                crate::text_editing::copy_selection(view.upcast_ref())
            {
                buffer.begin_user_action();
                buffer.delete_interactive(&mut start, &mut end, true);
                buffer.end_user_action();
            } else {
                self.parent_cut_clipboard();
            }
        }
        fn snapshot_layer(&self, layer: gtk::TextViewLayer, snapshot: gtk::Snapshot) {
            self.parent_snapshot_layer(layer, snapshot.clone());
            if layer == gtk::TextViewLayer::BelowText {
                super::annotations(self.obj().upcast_ref(), &snapshot, true);
            } else if layer == gtk::TextViewLayer::AboveText {
                super::decorate(self.obj().upcast_ref(), &snapshot);
                super::annotations(self.obj().upcast_ref(), &snapshot, false);
            }
        }
    }
}
glib::wrapper! {
    pub struct NoteText(ObjectSubclass<imp::NoteText>)
        @extends gtk::TextView, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}

pub fn view(buffer: Option<&gtk::TextBuffer>) -> gtk::TextView {
    let view: NoteText = glib::Object::new();
    let s = crate::edge_surface::scale_px;
    view.set_pixels_above_lines(s(1));
    view.set_pixels_below_lines(s(3));
    if let Some(buffer) = buffer {
        view.set_buffer(Some(buffer));
    }
    view.upcast()
}

fn decoration_bounds(view: &gtk::TextView, at: &gtk::TextIter) -> gtk::gdk::Rectangle {
    if at.line_index() == at.visible_line_index() {
        return view.iter_location(at);
    }
    // iter_location indexes the laid-out line with the raw byte offset, including
    // hidden checklist prefixes. Cursor locations account for invisible text.
    let (start, weak_start) = view.cursor_locations(Some(at));
    let mut end = *at;
    end.forward_cursor_position();
    let (finish, weak_finish) = view.cursor_locations(Some(&end));
    let pair = [start, weak_start]
        .into_iter()
        .flat_map(|start| [finish, weak_finish].map(|finish| (start, finish)))
        .filter(|(start, finish)| start.y() == finish.y() && start.x() != finish.x())
        .min_by_key(|(start, finish)| start.x().abs_diff(finish.x()));
    if let Some((start, finish)) = pair {
        return gtk::gdk::Rectangle::new(
            start.x().min(finish.x()),
            start.y(),
            start.x().abs_diff(finish.x()) as i32,
            start.height(),
        );
    }
    // At a soft wrap the next cursor belongs to the next line. Measure only the
    // final grapheme, preserving its font emphasis; whitespace has no stroke.
    let text = at.buffer().text(at, &end, false);
    let layout = view.create_pango_layout(Some(&text));
    let attrs = gtk::pango::AttrList::new();
    for tag in at.tags() {
        match tag.name().as_deref() {
            Some("inline-bold") => {
                attrs.insert(gtk::pango::AttrInt::new_weight(gtk::pango::Weight::Bold))
            }
            Some("inline-italic") => {
                attrs.insert(gtk::pango::AttrInt::new_style(gtk::pango::Style::Italic))
            }
            _ => (),
        }
    }
    layout.set_attributes(Some(&attrs));
    let width = if text.trim().is_empty() {
        0
    } else {
        layout.pixel_size().0
    };
    let rtl = layout.direction(0) == gtk::pango::Direction::Rtl;
    gtk::gdk::Rectangle::new(
        start.x() - if rtl { width } else { 0 },
        start.y(),
        width,
        start.height(),
    )
}

fn decorate(view: &gtk::TextView, snapshot: &gtk::Snapshot) {
    let buffer = view.buffer();
    let table = buffer.tag_table();
    let underline = table.lookup("inline-underline");
    let strike = table.lookup("inline-strike");
    let completed = table.lookup("completed");
    if underline.is_none() && strike.is_none() && completed.is_none() {
        return;
    }
    let visible = view.visible_rect();
    // Use the logical line directly. Hit-testing an empty/hidden-marker line
    // can feed GTK an out-of-range visible byte index during list edits.
    let (mut at, _) = view.line_at_y(visible.y());
    let ink = view.color();
    let metrics = view.pango_context().metrics(None, None);
    let ascent = metrics.ascent() as f32 / gtk::pango::SCALE as f32;
    let descent = metrics.descent() as f32 / gtk::pango::SCALE as f32;
    let em = (ascent + descent).max(1.);
    // Pango's strike/underline thickness can round below a pixel in handwriting fonts.
    let thickness = (em * 0.065).clamp(1.25, 3.);
    if let Some(tag) = &completed {
        draw_completions(view, snapshot, tag.foreground_rgba().unwrap_or(ink));
    }
    while !at.is_end() {
        if at.starts_line() && view.line_yrange(&at).0 > visible.y() + visible.height() {
            break;
        }
        let has = |tag: &Option<gtk::TextTag>| tag.as_ref().is_some_and(|tag| at.has_tag(tag));
        let completed_here = has(&completed);
        let underlined = has(&underline);
        let struck = has(&strike) && !completed_here;
        if (!underlined && !struck)
            || at.child_anchor().is_some()
            || at.char() == '\n'
            || at.tags().iter().any(|tag| tag.is_invisible())
        {
            at.forward_char();
            continue;
        }
        let rect = decoration_bounds(view, &at);
        if rect.y() > visible.y() + visible.height() {
            break;
        }
        if rect.width() != 0 {
            let color = if completed_here {
                completed
                    .as_ref()
                    .and_then(|tag| tag.foreground_rgba())
                    .unwrap_or(ink)
            } else {
                ink
            };
            let baseline = rect.y() as f32 + (rect.height() as f32 - em).max(0.) / 2. + ascent;
            let x = rect.x().min(rect.x() + rect.width()) as f32;
            let width = rect.width().unsigned_abs() as f32;
            if underlined {
                let y =
                    (baseline + descent * 0.25).min((rect.y() + rect.height()) as f32 - thickness);
                snapshot.append_color(&color, &gtk::graphene::Rect::new(x, y, width, thickness));
            }
            if struck {
                let y = baseline - ascent * 0.36;
                snapshot.append_color(&color, &gtk::graphene::Rect::new(x, y, width, thickness));
            }
        }
        at.forward_cursor_position();
    }
}

const SWIPE_SECONDS: f64 = 0.16;

/// Only an explicit check animates. Loading, undo and other views paint the final ink.
pub fn check_off(button: &gtk::CheckButton, anchor: &gtk::TextChildAnchor) {
    let Some(view) = button
        .ancestor(NoteText::static_type())
        .and_downcast::<NoteText>()
    else {
        return;
    };
    if !view.is_mapped() || !view.settings().is_gtk_enable_animations() {
        return;
    }
    let start = std::time::Instant::now();
    view.imp().stroke.replace(Some((anchor.clone(), start)));
    view.add_tick_callback(move |view, _| {
        let mut stroke = view.imp().stroke.borrow_mut();
        if !matches!(stroke.as_ref(), Some((_, time)) if *time == start) {
            return glib::ControlFlow::Break;
        }
        view.queue_draw();
        if start.elapsed().as_secs_f64() >= SWIPE_SECONDS {
            stroke.take();
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

fn draw_completions(view: &gtk::TextView, snapshot: &gtk::Snapshot, ink: gtk::gdk::RGBA) {
    let swipe = view.downcast_ref::<NoteText>().and_then(|view| {
        let stroke = view.imp().stroke.borrow();
        let (anchor, start) = stroke.as_ref()?;
        if anchor.is_deleted() {
            return None;
        }
        let (y, height) = view.line_yrange(&view.buffer().iter_at_child_anchor(anchor));
        Some((
            y..y + height,
            (start.elapsed().as_secs_f64() / SWIPE_SECONDS).min(1.),
        ))
    });
    for rect in mark_runs(view, "completed") {
        let x = f64::from(rect.x()) - 1.;
        let w = f64::from(rect.width()) + 3.;
        let h = f64::from(rect.height());
        let y = f64::from(rect.y()) + h * 0.53;
        let pressure = (h * 0.105).clamp(1.9, 3.2).min(w / 4.);
        let bounds =
            gtk::graphene::Rect::new(x as f32 - 1., rect.y() as f32, w as f32 + 2., h as f32);
        let cr = snapshot.append_cairo(&bounds);
        if let Some((lines, progress)) = &swipe
            && lines.contains(&rect.y())
        {
            cr.rectangle(x, rect.y().into(), w * (1. - (1. - progress).powi(2)), h);
            cr.clip();
        }
        cr.translate(x, y);
        cr.set_source_rgba(
            ink.red().into(),
            ink.green().into(),
            ink.blue().into(),
            0.94,
        );
        // A shallow upsweep with a heavier start and a fine returning tip.
        cr.move_to(0., pressure * 0.45);
        cr.curve_to(
            w * 0.18,
            -pressure,
            w * 0.53,
            pressure * 0.65,
            w,
            -pressure * 1.05,
        );
        cr.curve_to(
            w * 0.9,
            pressure * 0.32,
            w * 0.28,
            pressure * 0.92,
            pressure,
            pressure * 1.15,
        );
        cr.curve_to(0., pressure * 1.2, 0., pressure * 0.9, 0., pressure * 0.45);
        cr.close_path();
        let _ = cr.fill();
    }
}

/// Group visible graphemes into visual runs using GTK's layout, normalizing RTL glyph widths.
fn mark_runs(view: &gtk::TextView, name: &str) -> Vec<gtk::gdk::Rectangle> {
    let buffer = view.buffer();
    let Some(tag) = buffer.tag_table().lookup(name) else {
        return Vec::new();
    };
    let visible = view.visible_rect();
    let (mut at, _) = view.line_at_y(visible.y());
    let mut boxes = Vec::new();
    while !at.is_end() {
        if at.starts_line() && view.line_yrange(&at).0 > visible.y() + visible.height() {
            break;
        }
        if at.has_tag(&tag)
            && at.char() != '\n'
            && at.child_anchor().is_none()
            && !at.tags().iter().any(|tag| tag.is_invisible())
        {
            let rect = decoration_bounds(view, &at);
            if rect.y() > visible.y() + visible.height() {
                break;
            }
            let width = rect.width().unsigned_abs() as i32;
            if width > 0 {
                let x = rect.x().min(rect.x() + rect.width());
                boxes.push(gtk::gdk::Rectangle::new(x, rect.y(), width, rect.height()));
            }
        }
        if !at.forward_cursor_position() {
            break;
        }
    }
    boxes.sort_unstable_by_key(|rect| (rect.y(), rect.x()));
    let mut runs: Vec<gtk::gdk::Rectangle> = Vec::new();
    for rect in boxes {
        if let Some(previous) = runs.last_mut()
            && previous.y() == rect.y()
            && rect.x() <= previous.x() + previous.width() + 1
        {
            *previous = previous.union(&rect);
        } else {
            runs.push(rect);
        }
    }
    runs
}

fn annotations(view: &gtk::TextView, snapshot: &gtk::Snapshot, below: bool) {
    let name = if below {
        "inline-highlight"
    } else {
        "inline-circle"
    };
    let runs = mark_runs(view, name);
    if runs.is_empty() {
        return;
    }
    let ink = view.color();
    let light_text = ink.red() + ink.green() + ink.blue() > 2.;
    let mut playful = false;
    let mut notebook = false;
    let mut minimal = false;
    for ancestor in std::iter::successors(view.parent(), |widget| widget.parent()) {
        if ancestor.has_css_class("playful") {
            playful = true;
        }
        if ancestor.has_css_class("notebook") {
            notebook = true;
        }
        if ancestor.has_css_class("minimal") {
            minimal = true;
        }
    }
    for rect in runs {
        let x = f64::from(rect.x());
        let y = f64::from(rect.y());
        let w = f64::from(rect.width());
        let h = f64::from(rect.height());
        // Pad wide enough to hold the hand-drawn oval's outer Bezier arcs without clipping.
        let bounds = gtk::graphene::Rect::new(
            x as f32 - 10.,
            y as f32 - 5.,
            w as f32 + 20.,
            h as f32 + 10.,
        );
        let cr = snapshot.append_cairo(&bounds);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        if below {
            if light_text {
                cr.set_source_rgba(248. / 255., 212. / 255., 76. / 255., 0.28);
            } else if notebook || minimal {
                cr.set_source_rgba(248. / 255., 220. / 255., 76. / 255., 0.50);
            } else {
                // Slightly warmer amber reads clearly against Paper cream and Playful Yellow.
                cr.set_source_rgba(245. / 255., 188. / 255., 42. / 255., 0.46);
            }
            cr.move_to(x - 1.5, y + h * 0.22);
            cr.line_to(x + w + 1.5, y + h * 0.18);
            cr.line_to(x + w + 0.5, y + h * 0.90);
            cr.line_to(x - 1., y + h * 0.88);
            cr.close_path();
            let _ = cr.fill();
        } else {
            if light_text {
                cr.set_source_rgba(242. / 255., 114. / 255., 96. / 255., 0.90);
            } else if playful {
                // Dark ink stays legible across all 16 Playful fill colors including red and pink.
                cr.set_source_rgba(32. / 255., 41. / 255., 35. / 255., 0.72);
            } else {
                cr.set_source_rgba(194. / 255., 65. / 255., 45. / 255., 0.88);
            }
            cr.set_line_width(1.6);
            cr.move_to(x + w * 0.45, y + 1.);
            cr.curve_to(x - 7., y - 1., x - 5., y + h, x + w * 0.48, y + h - 1.);
            cr.curve_to(x + w + 6., y + h + 1., x + w + 5., y, x + w * 0.43, y + 1.);
            let _ = cr.stroke();
        }
    }
}
