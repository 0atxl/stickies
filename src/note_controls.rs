use crate::{
    app::NoteColor,
    appearance,
    config::{Font, NoteStyle, NoteTextSize, Paper, ScreenEdge, Theme},
    ui_assets,
};
use gtk::prelude::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Surface {
    Docked,
    Detached,
    Preview,
}

// Shared footer presentation; the owning editor wires the existing handlers.
pub struct NoteControls {
    pub root: gtk::Box,
    pub pages: gtk::Stack,
    normal: gtk::Box,
    pub color: gtk::MenuButton,
    pub text: gtk::MenuButton,
    pub checklist: gtk::ToggleButton,
    pub pin: gtk::ToggleButton,
    pub popout: Option<gtk::Button>,
    pub more: gtk::MenuButton,
    pub color_popover: gtk::Popover,
    pub text_popover: gtk::Popover,
    pub more_popover: gtk::Popover,
    pub sizes: Vec<(gtk::ToggleButton, NoteTextSize)>,
    pub colors: Vec<(gtk::ToggleButton, NoteColor)>,
    pub patterns: Vec<(gtk::ToggleButton, Paper)>,
    pub bullet: Option<gtk::Button>,
    pub numbered: Option<gtk::Button>,
    pub separate: Option<gtk::Button>,
    pub copy: gtk::Button,
    pub archive: Option<gtk::Button>,
    pub restore: Option<gtk::Button>,
    pub delete: gtk::Button,
    #[cfg(target_os = "windows")]
    pub capture_exclusion: Option<gtk::CheckButton>,
    color_dot: gtk::Box,
    surface: Surface,
    pub fonts: Vec<(gtk::ToggleButton, Font)>,
}

fn popup(button: &gtk::MenuButton, child: &impl IsA<gtk::Widget>) -> gtk::Popover {
    let popup = gtk::Popover::new();
    popup.add_css_class("note-popover");
    popup.set_autohide(false);
    popup.set_has_arrow(false);
    popup.set_position(gtk::PositionType::Top);
    popup.set_child(Some(child));
    button.set_popover(Some(&popup));
    popup
}

fn menu(label: &str) -> gtk::MenuButton {
    let button = gtk::MenuButton::new();
    button.add_css_class("footer-button");
    button.set_direction(gtk::ArrowType::None);
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

impl NoteControls {
    pub fn new(surface: Surface) -> Self {
        let s = crate::edge_surface::scale_px;
        let root = gtk::Box::new(gtk::Orientation::Horizontal, s(8));
        root.add_css_class("note-footer");
        root.set_widget_name("note-footer");
        root.set_height_request(s(44));
        root.set_halign(gtk::Align::Center);
        let pages = gtk::Stack::new();
        pages.set_transition_type(gtk::StackTransitionType::None);
        pages.set_hhomogeneous(false);
        pages.set_vhomogeneous(true);
        let normal = gtk::Box::new(gtk::Orientation::Horizontal, s(8));
        pages.add_named(&normal, Some("settings"));
        root.append(&pages);
        let color = menu("Color");
        let color_dot = {
            let dot = gtk::Box::new(gtk::Orientation::Vertical, 0);
            dot.add_css_class("current-color-dot");
            dot.set_size_request(s(12), s(12));
            dot.set_halign(gtk::Align::Center);
            dot.set_valign(gtk::Align::Center);
            color.set_child(Some(&dot));
            dot
        };
        let text = {
            let button = menu("Font");
            button.set_label("Aa");
            button
        };
        let checklist = appearance::toggle("checkbox-checked-symbolic", "Checklist");
        checklist.set_child(Some(&ui_assets::image("checklist")));
        checklist.set_focus_on_click(false);
        let pin = appearance::toggle(
            "view-pin-symbolic",
            if surface == Surface::Preview {
                "Pin note"
            } else {
                "Always open"
            },
        );
        pin.set_child(Some(&ui_assets::image("pin")));
        let more = menu("More");
        more.set_child(Some(&ui_assets::image("more")));
        let popout = (surface == Surface::Preview).then(|| ui_assets::icon("popout", "Pop out"));
        for button in [&color, &text] {
            normal.append(button);
        }
        normal.append(&checklist);
        if surface != Surface::Detached {
            normal.append(&pin);
        } else {
            pin.set_visible(false);
        }
        if let Some(popout) = &popout {
            normal.append(popout);
        }
        normal.append(&more);

        let mut sizes = Vec::new();
        let mut fonts = Vec::new();
        let text_popover = {
            let typography = gtk::Box::new(gtk::Orientation::Vertical, s(8));
            typography.add_css_class("note-controls");
            let size_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            size_row.add_css_class("text-controls");
            size_row.set_homogeneous(true);
            for (size, class, tooltip) in [
                (NoteTextSize::Small, "small", "Small text"),
                (NoteTextSize::Medium, "medium", "Medium text"),
                (NoteTextSize::Large, "large", "Large text"),
            ] {
                let button = gtk::ToggleButton::with_label("A");
                button.add_css_class(class);
                button.update_property(&[gtk::accessible::Property::Label(tooltip)]);
                button.set_tooltip_text(Some(tooltip));
                if let Some((first, _)) = sizes.first() {
                    button.set_group(Some(first));
                }
                size_row.append(&button);
                sizes.push((button, size));
            }
            let families = gtk::Box::new(gtk::Orientation::Vertical, s(2));
            families.add_css_class("font-choices");
            for (font, name) in [
                (Font::Handwritten, "Virgil"),
                (Font::Grotesk, "Inter"),
                (Font::Mono, "JetBrains Mono"),
                (Font::Kalam, "Kalam"),
            ] {
                let button = gtk::ToggleButton::new();
                let sample = gtk::Label::new(Some(name));
                sample.set_xalign(0.);
                sample.set_hexpand(true);
                let row = gtk::Box::new(gtk::Orientation::Horizontal, s(12));
                row.append(&sample);
                let tick = gtk::Label::new(Some("✓"));
                button
                    .bind_property("active", &tick, "visible")
                    .sync_create()
                    .build();
                row.append(&tick);
                button.set_child(Some(&row));
                button.set_tooltip_text(Some(name));
                button.update_property(&[gtk::accessible::Property::Label(name)]);
                let mut description =
                    gtk::pango::FontDescription::from_string(if font == Font::Handwritten {
                        "Virgil 3 YOFF"
                    } else {
                        name
                    });
                description.set_absolute_size(
                    15. * crate::edge_surface::ui_scale() * gtk::pango::SCALE as f64,
                );
                let attributes = gtk::pango::AttrList::new();
                attributes.insert(gtk::pango::AttrFontDesc::new(&description));
                sample.set_attributes(Some(&attributes));
                if let Some((first, _)) = fonts.first() {
                    button.set_group(Some(first));
                }
                families.append(&button);
                fonts.push((button, font));
            }
            let default_font = gtk::ToggleButton::new();
            default_font.set_child(Some(&ui_assets::image("restore")));
            default_font.update_property(&[gtk::accessible::Property::Label("Use theme font")]);
            default_font.set_tooltip_text(Some("Use the active theme's default font"));
            if let Some((first, _)) = fonts.first() {
                default_font.set_group(Some(first));
            }
            fonts.push((default_font.clone(), Font::Theme));
            typography.append(&families);
            size_row.append(&default_font);
            typography.append(&size_row);
            popup(&text, &typography)
        };
        let mut colors = Vec::new();
        let color_popover = {
            let grid = gtk::Grid::new();
            grid.add_css_class("note-controls");
            grid.set_row_spacing(s(6) as u32);
            grid.set_column_spacing(s(6) as u32);
            let expand = gtk::ToggleButton::new();
            expand.add_css_class("palette-expand");
            expand.set_child(Some(&ui_assets::image("more")));
            expand.set_tooltip_text(Some("More colors"));
            expand.update_property(&[gtk::accessible::Property::Label("More colors")]);
            grid.attach(&expand, 4, 0, 1, 2);
            use NoteColor::*;
            let primary = [Green, Yellow, Pink, Blue, Purple, Orange, Teal, Indigo];
            let extra = NoteColor::ALL.into_iter().filter(|c| !primary.contains(c));
            for (index, value) in primary.into_iter().chain(extra).enumerate() {
                let button = gtk::ToggleButton::new();
                button.add_css_class("color-swatch");
                button.add_css_class(&appearance::color_class(value));
                button.set_tooltip_text(Some(value.label()));
                button.update_property(&[gtk::accessible::Property::Label(value.label())]);
                if index >= primary.len() {
                    expand
                        .bind_property("active", &button, "visible")
                        .sync_create()
                        .build();
                }
                grid.attach(&button, index as i32 % 4, index as i32 / 4, 1, 1);
                colors.push((button, value));
            }
            // Reveal the second half on open if it contains the saved selection.
            let secondary: Vec<_> = colors
                .iter()
                .skip(primary.len())
                .map(|(button, _)| button.clone())
                .collect();
            grid.connect_map(move |_| {
                expand.set_active(secondary.iter().any(|button| button.is_active()));
            });
            popup(&color, &grid)
        };
        let commands = gtk::Box::new(gtk::Orientation::Vertical, 0);
        commands.add_css_class("note-more");
        let mut patterns: Vec<(gtk::ToggleButton, Paper)> = Vec::new();
        let mut bullet = None;
        let mut numbered = None;
        let mut separate = None;
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        row.add_css_class("pattern-choices");
        for (paper, name) in [
            (Paper::Plain, "Plain"),
            (Paper::Dots, "Dots"),
            (Paper::Grid, "Grid"),
            (Paper::Ruled, "Ruled"),
        ] {
            let button = gtk::ToggleButton::new();
            button.set_tooltip_text(Some(name));
            button.update_property(&[gtk::accessible::Property::Label(name)]);
            button.set_child(Some(&pattern_sample(paper)));
            if let Some((first, _)) = patterns.first() {
                button.set_group(Some(first));
            }
            row.append(&button);
            patterns.push((button, paper));
        }
        commands.append(&row);
        if surface != Surface::Preview {
            let lists = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            lists.add_css_class("list-choices");
            lists.set_homogeneous(true);
            let bullets = ui_assets::icon("bullets", "Bullet list");
            let numbers = ui_assets::icon("numbering", "Numbered list");
            bullets.remove_css_class("icon-control");
            numbers.remove_css_class("icon-control");
            lists.append(&bullets);
            lists.append(&numbers);
            commands.append(&lists);
            bullet = Some(bullets);
            numbered = Some(numbers);
        }
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, s(4));
        actions.add_css_class("note-actions");
        actions.set_homogeneous(true);
        commands.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        commands.append(&actions);
        let copy = ui_assets::icon("copy", "Copy text");
        let archive =
            (surface == Surface::Preview).then(|| ui_assets::icon("archive", "Archive note"));
        let restore =
            (surface == Surface::Preview).then(|| ui_assets::icon("restore", "Restore note"));
        let delete = gtk::Button::new();
        let delete_row = gtk::Box::new(gtk::Orientation::Horizontal, s(8));
        delete_row.append(&ui_assets::image("delete"));
        delete_row.append(&gtk::Label::new(Some("Delete")));
        delete.set_child(Some(&delete_row));
        delete.update_property(&[gtk::accessible::Property::Label("Delete note")]);
        delete.add_css_class("delete-action");
        actions.append(&copy);
        if let Some(button) = &archive {
            actions.append(button);
        }
        if let Some(button) = &restore {
            actions.append(button);
            button.set_visible(false);
        }
        if surface == Surface::Docked {
            let button = ui_assets::icon("popout", "Pop out");
            actions.append(&button);
            separate = Some(button);
        }
        #[cfg(target_os = "windows")]
        let capture_exclusion = (surface == Surface::Detached).then(|| {
            let button = gtk::CheckButton::with_label("Exclude this window from capture");
            button.set_tooltip_text(Some("Only this window and its menus for this session. Other copies of the note remain visible."));
            commands.append(&button);
            button
        });
        commands.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        commands.append(&delete);
        let more_popover = popup(&more, &commands);
        let panels = [&color_popover, &text_popover, &more_popover];
        for panel in panels {
            #[cfg(target_os = "windows")]
            if surface != Surface::Preview {
                crate::edge_surface::bind_note_popover(panel);
            }
            let others: Vec<_> = panels.iter().map(|p| p.downgrade()).collect();
            panel.connect_visible_notify(move |panel| {
                if panel.is_visible() {
                    for other in &others {
                        if let Some(other) = other.upgrade()
                            && &other != panel
                        {
                            other.popdown();
                        }
                    }
                }
            });
        }
        for button in [&copy, &delete]
            .into_iter()
            .chain(archive.iter())
            .chain(restore.iter())
            .chain(bullet.iter())
            .chain(numbered.iter())
            .chain(separate.iter())
        {
            let weak = more_popover.downgrade();
            button.connect_clicked(move |_| {
                if let Some(menu) = weak.upgrade() {
                    menu.popdown();
                }
            });
        }
        Self {
            root,
            pages,
            normal,
            color,
            text,
            checklist,
            pin,
            popout,
            more,
            color_popover,
            text_popover,
            more_popover,
            sizes,
            colors,
            patterns,
            bullet,
            numbered,
            separate,
            copy,
            archive,
            restore,
            delete,
            #[cfg(target_os = "windows")]
            capture_exclusion,
            color_dot,
            surface,
            fonts,
        }
    }
    pub fn popovers(&self) -> Vec<gtk::Popover> {
        vec![
            self.color_popover.clone(),
            self.text_popover.clone(),
            self.more_popover.clone(),
        ]
    }
    pub fn position_more(&self, edge: ScreenEdge) {
        if self.surface == Surface::Preview {
            return;
        }
        let left = edge == ScreenEdge::Right || self.surface == Surface::Detached;
        if left {
            self.normal
                .reorder_child_after(&self.more, None::<&gtk::Widget>);
        } else if self.pin.parent().is_some() {
            self.normal.reorder_child_after(&self.more, Some(&self.pin));
        } else {
            self.normal
                .reorder_child_after(&self.more, Some(&self.checklist));
        }
        self.more_popover
            .set_position(if self.surface == Surface::Detached {
                gtk::PositionType::Left
            } else {
                match edge {
                    ScreenEdge::Right => gtk::PositionType::Left,
                    ScreenEdge::Left => gtk::PositionType::Right,
                    ScreenEdge::Top => gtk::PositionType::Bottom,
                    ScreenEdge::Bottom => gtk::PositionType::Top,
                }
            });
    }
    // Nonmodal popovers let another footer control handle its first click.
    pub fn bind_dismissal(&self, host: &impl IsA<gtk::Widget>) {
        let click = gtk::GestureClick::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = host.as_ref().downgrade();
        let panels: Vec<_> = self.popovers().iter().map(|p| p.downgrade()).collect();
        click.connect_pressed(move |_, _, x, y| {
            let Some(host) = weak.upgrade() else {
                return;
            };
            if let Some(target) = host.pick(x, y, gtk::PickFlags::DEFAULT) {
                let mut at = Some(target);
                while let Some(widget) = at {
                    if widget.has_css_class("note-footer") || widget.is::<gtk::Popover>() {
                        return;
                    }
                    at = widget.parent();
                }
            }
            for panel in &panels {
                if let Some(panel) = panel.upgrade() {
                    panel.popdown();
                }
            }
        });
        host.as_ref().add_controller(click);
    }
    pub fn dismiss(&self) -> bool {
        let opened = self.popovers().iter().any(|p| p.is_visible());
        for popup in self.popovers() {
            popup.popdown();
        }
        opened
    }
    pub fn sync(&self, style: &NoteStyle, color: NoteColor, theme: Theme) {
        for (button, size) in &self.sizes {
            button.set_active(style.text_size == *size);
        }
        for (button, value) in &self.colors {
            let selected = *value == color;
            button.set_active(selected);
            button.set_label(if selected { "✓" } else { "" });
        }
        for (button, paper) in &self.patterns {
            button.set_active(style.paper.unwrap_or(Paper::Plain) == *paper);
        }
        let font = style.font.unwrap_or(Font::Theme);
        if let Some((reset, _)) = self.fonts.last() {
            let name = match theme {
                Theme::Minimal => "Inter",
                Theme::Playful => "Kalam",
                Theme::Notebook => "Kevin Sans",
                Theme::Paper => "Virgil",
            };
            reset.set_tooltip_text(Some(&format!("Use theme font ({name})")));
        }
        for (button, value) in &self.fonts {
            button.set_active(font == *value);
        }
        appearance::set_color(&self.color_dot, color);
    }
    pub fn sync_checklist(&self, body: &gtk::TextView) {
        sync_checklist_button(&self.checklist, body);
    }
    pub fn bind_checklist(&self, body: &gtk::TextView) {
        use std::{cell::RefCell, rc::Rc};
        let previous = Rc::new(RefCell::new(
            None::<(gtk::TextBuffer, gtk::glib::SignalHandlerId)>,
        ));
        let button = self.checklist.downgrade();
        let cleanup = previous.clone();
        let bind = move |body: &gtk::TextView| {
            if let Some((buffer, id)) = previous.borrow_mut().take() {
                buffer.disconnect(id);
            }
            let weak = body.downgrade();
            let button = button.clone();
            let buffer = body.buffer();
            let id = buffer.connect_mark_set(move |_, _, _| {
                if let (Some(body), Some(button)) = (weak.upgrade(), button.upgrade()) {
                    sync_checklist_button(&button, &body);
                }
            });
            previous.replace(Some((buffer, id)));
        };
        bind(body);
        body.connect_buffer_notify(move |body| bind(body));
        body.connect_destroy(move |_| {
            if let Some((buffer, id)) = cleanup.borrow_mut().take() {
                buffer.disconnect(id);
            }
        });
        self.sync_checklist(body);
    }
    pub fn set_editable(&self, editable: bool) {
        for widget in [
            self.checklist.upcast_ref::<gtk::Widget>(),
            self.pin.upcast_ref(),
            self.delete.upcast_ref(),
        ] {
            widget.set_sensitive(editable);
        }
        if let Some(popout) = &self.popout {
            popout.set_sensitive(editable);
        }
        for button in [&self.color, &self.text] {
            button.set_sensitive(editable);
        }
        for (button, _) in &self.patterns {
            button.set_sensitive(editable);
        }
        if let Some(button) = &self.archive {
            button.set_visible(editable);
        }
        if let Some(button) = &self.restore {
            button.set_visible(!editable);
        }
    }
}

fn sync_checklist_button(button: &gtk::ToggleButton, body: &gtk::TextView) {
    let buffer = body.buffer();
    let mut start = buffer.iter_at_offset(buffer.cursor_position());
    start.set_line_offset(0);
    let mut end = start;
    end.forward_to_line_end();
    let line = crate::checklist::text(&buffer, &start, &end);
    button.set_active(line.starts_with("- [ ] ") || line.starts_with("- [x] "));
}

fn pattern_sample(paper: Paper) -> gtk::DrawingArea {
    let sample = gtk::DrawingArea::new();
    sample.set_content_width(crate::edge_surface::scale_px(28));
    sample.set_content_height(crate::edge_surface::scale_px(22));
    sample.set_halign(gtk::Align::Center);
    sample.set_valign(gtk::Align::Center);
    sample.set_draw_func(move |area, cr, width, height| {
        let ink = area.color();
        cr.scale(f64::from(width) / 28., f64::from(height) / 22.);
        cr.set_source_rgba(
            ink.red().into(),
            ink.green().into(),
            ink.blue().into(),
            0.78,
        );
        cr.set_line_width(1.);
        match paper {
            Paper::Plain => cr.rectangle(3.5, 3.5, 21., 15.),
            Paper::Dots => {
                for x in [5., 11., 17., 23.] {
                    for y in [5., 11., 17.] {
                        cr.new_sub_path();
                        cr.arc(x, y, 1.15, 0., std::f64::consts::TAU);
                    }
                }
                let _ = cr.fill();
                return;
            }
            Paper::Grid | Paper::Ruled => {
                for y in [5.5, 10.5, 15.5] {
                    cr.move_to(3., y);
                    cr.line_to(25., y);
                }
                if paper == Paper::Grid {
                    for x in [6.5, 11.5, 16.5, 21.5] {
                        cr.move_to(x, 3.);
                        cr.line_to(x, 19.);
                    }
                }
            }
        }
        let _ = cr.stroke();
    });
    sample
}
