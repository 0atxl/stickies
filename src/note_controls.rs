use crate::{
    app::NoteColor,
    appearance,
    config::{Font, NoteStyle, NoteTextSize, Paper, Theme},
    motion, ui_assets,
};
use gtk::prelude::*;
use std::{
    cell::Cell,
    f64::consts::{FRAC_PI_4, PI},
    rc::Rc,
};

const MORPH_MS: u32 = 180;

fn animations_enabled() -> bool {
    gtk::Settings::default().is_none_or(|settings| settings.is_gtk_enable_animations())
}

#[derive(Clone, Copy)]
struct Stroke {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    width: f64,
    alpha: f64,
}

impl Stroke {
    fn line(x1: f64, y1: f64, x2: f64, y2: f64, width: f64, alpha: f64) -> Self {
        Self {
            x1,
            y1,
            x2,
            y2,
            width,
            alpha,
        }
    }

    fn point(x: f64, y: f64, width: f64, alpha: f64) -> Self {
        Self::line(x, y, x, y, width, alpha)
    }

    fn lerp(self, other: Self, t: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * t;
        Self {
            x1: mix(self.x1, other.x1),
            y1: mix(self.y1, other.y1),
            x2: mix(self.x2, other.x2),
            y2: mix(self.y2, other.y2),
            width: mix(self.width, other.width),
            alpha: mix(self.alpha, other.alpha),
        }
    }
}

fn paper_strokes(paper: Paper) -> [Stroke; 6] {
    match paper {
        Paper::Plain => [
            Stroke::line(2.5, 2.5, 15.5, 2.5, 1.3, 0.85),
            Stroke::point(9., 7., 1.3, 0.),
            Stroke::line(2.5, 11.5, 15.5, 11.5, 1.3, 0.85),
            Stroke::line(2.5, 2.5, 2.5, 11.5, 1.3, 0.85),
            Stroke::point(9., 7., 1.3, 0.),
            Stroke::line(15.5, 2.5, 15.5, 11.5, 1.3, 0.85),
        ],
        Paper::Dots => [
            Stroke::point(4., 4.5, 2.2, 0.88),
            Stroke::point(9., 4.5, 2.2, 0.88),
            Stroke::point(14., 4.5, 2.2, 0.88),
            Stroke::point(4., 9.5, 2.2, 0.88),
            Stroke::point(9., 9.5, 2.2, 0.88),
            Stroke::point(14., 9.5, 2.2, 0.88),
        ],
        Paper::Grid => [
            Stroke::line(2., 3.5, 16., 3.5, 1.25, 0.85),
            Stroke::line(2., 7., 16., 7., 1.25, 0.85),
            Stroke::line(2., 10.5, 16., 10.5, 1.25, 0.85),
            Stroke::line(5., 2., 5., 12., 1.25, 0.85),
            Stroke::line(9., 2., 9., 12., 1.25, 0.85),
            Stroke::line(13., 2., 13., 12., 1.25, 0.85),
        ],
        Paper::Ruled => [
            Stroke::line(2., 3.5, 16., 3.5, 1.3, 0.85),
            Stroke::line(2., 7., 16., 7., 1.3, 0.85),
            Stroke::line(2., 10.5, 16., 10.5, 1.3, 0.85),
            Stroke::point(5., 7., 1.3, 0.),
            Stroke::point(9., 7., 1.3, 0.),
            Stroke::point(13., 7., 1.3, 0.),
        ],
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Surface {
    Docked,
    Detached,
    Preview,
}

pub fn next_font(current: Font) -> Font {
    match current {
        Font::Handwritten => Font::Grotesk,
        Font::Grotesk => Font::Mono,
        Font::Mono => Font::Kalam,
        Font::Kalam => Font::Theme,
        Font::Theme => Font::Handwritten,
    }
}

pub fn next_paper(current: Paper) -> Paper {
    match current {
        Paper::Plain => Paper::Dots,
        Paper::Dots => Paper::Grid,
        Paper::Grid => Paper::Ruled,
        Paper::Ruled => Paper::Plain,
    }
}

fn paper_name(paper: Paper) -> &'static str {
    match paper {
        Paper::Plain => "Plain",
        Paper::Dots => "Dots",
        Paper::Grid => "Grid",
        Paper::Ruled => "Ruled",
    }
}

fn font_display(font: Font, theme: Theme) -> (&'static str, &'static str, bool) {
    match font {
        Font::Handwritten => ("Virgil", "Virgil 3 YOFF", false),
        Font::Grotesk => ("Inter", "Inter", false),
        Font::Mono => ("Mono", "JetBrains Mono", false),
        Font::Kalam => ("Kalam", "Kalam", false),
        Font::Theme => match theme {
            Theme::Minimal => ("Inter", "Inter", true),
            Theme::Playful => ("Kalam", "Kalam", true),
            Theme::Notebook => ("Kevin Sans", "Kevin Sans", true),
            Theme::Paper => ("Virgil", "Virgil 3 YOFF", true),
        },
    }
}

fn footer_button(label: &str) -> gtk::Button {
    let button = gtk::Button::new();
    button.add_css_class("footer-button");
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

fn back_button(pages: &gtk::Stack) -> gtk::Button {
    let button = gtk::Button::new();
    button.add_css_class("pill-back");
    button.set_child(Some(&ui_assets::image("close")));
    button.set_tooltip_text(Some("Back"));
    button.update_property(&[gtk::accessible::Property::Label("Back")]);
    button.set_valign(gtk::Align::Center);
    let weak = pages.downgrade();
    button.connect_clicked(move |_| {
        if let Some(pages) = weak.upgrade() {
            pages.set_visible_child_name("settings");
        }
    });
    button
}

fn pill_divider() -> gtk::Box {
    let divider = gtk::Box::new(gtk::Orientation::Vertical, 0);
    divider.add_css_class("pill-divider");
    divider
}

fn is_inline_menu(name: Option<&str>) -> bool {
    matches!(name, Some("color" | "font" | "more"))
}

// Shared inline-morphing footer pill; the owning editor wires the handlers.
pub struct NoteControls {
    pub root: gtk::Box,
    pub pages: gtk::Stack,
    pub color: gtk::Button,
    pub text: gtk::Button,
    pub checklist: gtk::ToggleButton,
    pub pin: gtk::ToggleButton,
    pub popout: Option<gtk::Button>,
    pub more: gtk::Button,
    pub font_cycle: gtk::Button,
    pub sizes: Vec<(gtk::ToggleButton, NoteTextSize)>,
    pub colors: Vec<(gtk::ToggleButton, NoteColor)>,
    pub pattern_cycle: gtk::Button,
    pub bullet: Option<gtk::Button>,
    pub numbered: Option<gtk::Button>,
    pub separate: Option<gtk::Button>,
    pub copy: gtk::Button,
    pub archive: Option<gtk::Button>,
    pub restore: Option<gtk::Button>,
    pub delete: gtk::Button,
    #[cfg(target_os = "windows")]
    pub capture_exclusion: Option<gtk::ToggleButton>,
    color_dot: gtk::Box,
    font_label: gtk::Label,
    current_paper: Cell<Paper>,
    pattern_strokes: Rc<Cell<[Stroke; 6]>>,
    pattern_motion: Rc<motion::Motion>,
    pattern_area: gtk::DrawingArea,
    color_expand: gtk::ToggleButton,
    secondary_colors: Vec<gtk::ToggleButton>,
    surface: Surface,
}

impl NoteControls {
    pub fn new(surface: Surface) -> Self {
        let s = crate::edge_surface::scale_px;
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        root.add_css_class("note-footer");
        root.set_widget_name("note-footer");
        root.set_size_request(s(228), s(34));
        root.set_halign(gtk::Align::Center);

        let pages = gtk::Stack::new();
        pages.set_transition_type(gtk::StackTransitionType::None);
        pages.set_hhomogeneous(true);
        pages.set_vhomogeneous(true);
        pages.set_hexpand(true);

        let normal = gtk::Box::new(
            gtk::Orientation::Horizontal,
            if surface == Surface::Preview {
                s(4)
            } else {
                s(6)
            },
        );
        normal.set_halign(gtk::Align::Center);
        normal.set_valign(gtk::Align::Center);
        pages.add_named(&normal, Some("settings"));
        root.append(&pages);

        let color = footer_button("Color");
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
            let button = footer_button("Font");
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
        let popout = (surface == Surface::Preview).then(|| ui_assets::icon("popout", "Pop out"));
        let more = footer_button("More");
        more.set_child(Some(&ui_assets::image("more")));

        normal.append(&color);
        normal.append(&text);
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

        // Inline color page: 8 swatches + '+' toggle for the other 8 + back.
        let mut colors = Vec::new();
        let mut primary_colors = Vec::new();
        let mut secondary_colors = Vec::new();
        let color_expand = gtk::ToggleButton::new();
        let color_page = {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, s(2));
            row.add_css_class("pill-page");
            row.add_css_class("note-controls");
            row.set_hexpand(true);
            row.set_halign(gtk::Align::Fill);
            row.set_valign(gtk::Align::Center);
            let swatches = gtk::Box::new(gtk::Orientation::Horizontal, s(3));
            swatches.set_hexpand(true);
            swatches.set_halign(gtk::Align::Center);
            swatches.set_valign(gtk::Align::Center);
            use NoteColor::*;
            let primary = [Green, Yellow, Pink, Blue, Purple, Orange, Teal, Indigo];
            let extra = NoteColor::ALL.into_iter().filter(|c| !primary.contains(c));
            for (index, value) in primary.into_iter().chain(extra).enumerate() {
                let button = gtk::ToggleButton::new();
                button.add_css_class("color-swatch");
                button.add_css_class(&appearance::color_class(value));
                button.set_tooltip_text(Some(value.label()));
                button.update_property(&[gtk::accessible::Property::Label(value.label())]);
                button.set_valign(gtk::Align::Center);
                if index < primary.len() {
                    primary_colors.push(button.clone());
                } else {
                    button.set_visible(false);
                    secondary_colors.push(button.clone());
                }
                swatches.append(&button);
                colors.push((button, value));
            }
            let expand_angle = Rc::new(Cell::new(0.));
            let expand_motion = Rc::new(motion::Motion::new(0.));
            let expand_icon = plus_morph_icon(expand_angle.clone());
            color_expand.add_css_class("palette-expand");
            color_expand.set_child(Some(&expand_icon));
            color_expand.set_tooltip_text(Some("More colors"));
            color_expand.update_property(&[gtk::accessible::Property::Label("More colors")]);
            color_expand.set_valign(gtk::Align::Center);
            let p_list = primary_colors.clone();
            let s_list = secondary_colors.clone();
            color_expand.connect_toggled(move |expand| {
                let show_extra = expand.is_active();
                for button in &p_list {
                    button.set_visible(!show_extra);
                }
                for button in &s_list {
                    button.set_visible(show_extra);
                }
                expand.set_tooltip_text(Some(if show_extra {
                    "Primary colors"
                } else {
                    "More colors"
                }));
                let target = if show_extra { FRAC_PI_4 } else { 0. };
                let angle_cell = expand_angle.clone();
                let icon_draw = expand_icon.downgrade();
                let enabled = expand_icon.is_mapped() && animations_enabled();
                expand_motion.animate(
                    &expand_icon,
                    target,
                    MORPH_MS,
                    enabled,
                    move |value| {
                        angle_cell.set(value);
                        if let Some(icon) = icon_draw.upgrade() {
                            icon.queue_draw();
                        }
                    },
                    || {},
                );
            });
            swatches.append(&color_expand);
            row.append(&swatches);
            row.append(&back_button(&pages));
            row
        };
        pages.add_named(&color_page, Some("color"));

        // Inline font page: live click-cycle font button + S/M/L segment + back.
        let mut sizes = Vec::new();
        let font_label = gtk::Label::new(Some("Virgil"));
        let font_cycle = {
            let button = gtk::Button::new();
            button.add_css_class("pill-cycle");
            button.set_width_request(s(94));
            button.set_valign(gtk::Align::Center);
            let inner = gtk::Box::new(gtk::Orientation::Horizontal, s(5));
            font_label.set_xalign(0.);
            font_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            font_label.set_hexpand(true);
            inner.append(&font_label);
            let cue_angle = Rc::new(Cell::new(0.));
            let cue_target = Rc::new(Cell::new(0.));
            let cue_motion = Rc::new(motion::Motion::new(0.));
            let cycle_icon = cycle_cue_icon(cue_angle.clone());
            inner.append(&cycle_icon);
            button.set_child(Some(&inner));
            button.set_tooltip_text(Some("Click to cycle font"));
            button.update_property(&[gtk::accessible::Property::Label("Cycle font")]);
            let weak_icon = cycle_icon.downgrade();
            button.connect_clicked(move |_| {
                let target = cue_target.get() + PI;
                cue_target.set(target);
                let Some(icon) = weak_icon.upgrade() else {
                    return;
                };
                let angle_cell = cue_angle.clone();
                let icon_draw = weak_icon.clone();
                let enabled = icon.is_mapped() && animations_enabled();
                cue_motion.animate(
                    &icon,
                    target,
                    MORPH_MS,
                    enabled,
                    move |value| {
                        angle_cell.set(value);
                        if let Some(icon) = icon_draw.upgrade() {
                            icon.queue_draw();
                        }
                    },
                    || {},
                );
            });
            button
        };
        let font_page = {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, s(2));
            row.add_css_class("pill-page");
            row.add_css_class("note-controls");
            row.set_hexpand(true);
            row.set_halign(gtk::Align::Fill);
            row.set_valign(gtk::Align::Center);
            let content = gtk::Box::new(gtk::Orientation::Horizontal, s(4));
            content.set_hexpand(true);
            content.set_halign(gtk::Align::Center);
            content.set_valign(gtk::Align::Center);
            content.append(&font_cycle);
            content.append(&pill_divider());
            let size_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            size_row.add_css_class("text-controls");
            size_row.set_valign(gtk::Align::Center);
            size_row.set_homogeneous(true);
            for (size, label, tooltip) in [
                (NoteTextSize::Small, "S", "Small text"),
                (NoteTextSize::Medium, "M", "Medium text"),
                (NoteTextSize::Large, "L", "Large text"),
            ] {
                let button = gtk::ToggleButton::with_label(label);
                button.update_property(&[gtk::accessible::Property::Label(tooltip)]);
                button.set_tooltip_text(Some(tooltip));
                if let Some((first, _)) = sizes.first() {
                    button.set_group(Some(first));
                }
                size_row.append(&button);
                sizes.push((button, size));
            }
            content.append(&size_row);
            row.append(&content);
            row.append(&back_button(&pages));
            row
        };
        pages.add_named(&font_page, Some("font"));

        // Inline more page: pattern cycle + list tools + actions + delete + back.
        let current_paper = Cell::new(Paper::Plain);
        let pattern_strokes = Rc::new(Cell::new(paper_strokes(Paper::Plain)));
        let pattern_motion = Rc::new(motion::Motion::new(1.));
        let pattern_area = pattern_sample(pattern_strokes.clone());
        let pattern_cycle = {
            let button = gtk::Button::new();
            button.add_css_class("pill-cycle-icon");
            button.set_valign(gtk::Align::Center);
            let inner = gtk::Box::new(gtk::Orientation::Horizontal, s(4));
            inner.append(&pattern_area);
            let cue_angle = Rc::new(Cell::new(0.));
            let cue_target = Rc::new(Cell::new(0.));
            let cue_motion = Rc::new(motion::Motion::new(0.));
            let cycle_icon = cycle_cue_icon(cue_angle.clone());
            inner.append(&cycle_icon);
            button.set_child(Some(&inner));
            button.set_tooltip_text(Some("Pattern: Plain (click to cycle)"));
            button.update_property(&[gtk::accessible::Property::Label("Cycle paper pattern")]);
            let weak_icon = cycle_icon.downgrade();
            button.connect_clicked(move |_| {
                let target = cue_target.get() + PI;
                cue_target.set(target);
                let Some(icon) = weak_icon.upgrade() else {
                    return;
                };
                let angle_cell = cue_angle.clone();
                let icon_draw = weak_icon.clone();
                let enabled = icon.is_mapped() && animations_enabled();
                cue_motion.animate(
                    &icon,
                    target,
                    MORPH_MS,
                    enabled,
                    move |value| {
                        angle_cell.set(value);
                        if let Some(icon) = icon_draw.upgrade() {
                            icon.queue_draw();
                        }
                    },
                    || {},
                );
            });
            button
        };
        let mut bullet = None;
        let mut numbered = None;
        let mut separate = None;
        let copy = ui_assets::icon("copy", "Copy text");
        let archive =
            (surface == Surface::Preview).then(|| ui_assets::icon("archive", "Archive note"));
        let restore =
            (surface == Surface::Preview).then(|| ui_assets::icon("restore", "Restore note"));
        let delete = ui_assets::icon("delete", "Delete note");
        delete.add_css_class("delete-action");
        #[cfg(target_os = "windows")]
        let capture_exclusion = (surface == Surface::Detached).then(|| {
            let button = gtk::ToggleButton::new();
            button.set_icon_name("view-conceal-symbolic");
            button.add_css_class("icon-control");
            button.set_tooltip_text(Some(
                "Exclude this window from capture (this window only, this session)",
            ));
            button.update_property(&[gtk::accessible::Property::Label(
                "Exclude this window from capture",
            )]);
            button
        });
        let more_page = {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, s(2));
            row.add_css_class("pill-page");
            row.add_css_class("note-more");
            row.set_hexpand(true);
            row.set_halign(gtk::Align::Fill);
            row.set_valign(gtk::Align::Center);
            let content = gtk::Box::new(gtk::Orientation::Horizontal, s(1));
            content.set_hexpand(true);
            content.set_halign(gtk::Align::Center);
            content.set_valign(gtk::Align::Center);
            content.append(&pattern_cycle);
            if surface != Surface::Preview {
                let bullets = ui_assets::icon("bullets", "Bullet list");
                let numbers = ui_assets::icon("numbering", "Numbered list");
                content.append(&bullets);
                content.append(&numbers);
                bullet = Some(bullets);
                numbered = Some(numbers);
            }
            content.append(&pill_divider());
            content.append(&copy);
            if let Some(button) = &archive {
                content.append(button);
            }
            if let Some(button) = &restore {
                content.append(button);
                button.set_visible(false);
            }
            if surface == Surface::Docked {
                let button = ui_assets::icon("popout", "Pop out");
                content.append(&button);
                separate = Some(button);
            }
            #[cfg(target_os = "windows")]
            if let Some(button) = &capture_exclusion {
                content.append(button);
            }
            content.append(&delete);
            row.append(&content);
            row.append(&back_button(&pages));
            row
        };
        pages.add_named(&more_page, Some("more"));

        // Wire default pill buttons to switch inline pages.
        {
            let weak_pages = pages.downgrade();
            let weak_expand = color_expand.downgrade();
            let secondary = secondary_colors.clone();
            color.connect_clicked(move |_| {
                if let Some(expand) = weak_expand.upgrade() {
                    expand.set_active(secondary.iter().any(|button| button.is_active()));
                }
                if let Some(pages) = weak_pages.upgrade() {
                    pages.set_visible_child_name("color");
                }
            });
        }
        for (button, name) in [(&text, "font"), (&more, "more")] {
            let weak_pages = pages.downgrade();
            button.connect_clicked(move |_| {
                if let Some(pages) = weak_pages.upgrade() {
                    pages.set_visible_child_name(name);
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
            let weak_pages = pages.downgrade();
            button.connect_clicked(move |_| {
                if let Some(pages) = weak_pages.upgrade() {
                    pages.set_visible_child_name("settings");
                }
            });
        }

        Self {
            root,
            pages,
            color,
            text,
            checklist,
            pin,
            popout,
            more,
            font_cycle,
            sizes,
            colors,
            pattern_cycle,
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
            font_label,
            current_paper,
            pattern_strokes,
            pattern_motion,
            pattern_area,
            color_expand,
            secondary_colors,
            surface,
        }
    }

    // Return an open inline menu page to the default row on outside click.
    pub fn bind_dismissal(&self, host: &impl IsA<gtk::Widget>) {
        let click = gtk::GestureClick::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = host.as_ref().downgrade();
        let pages = self.pages.downgrade();
        click.connect_pressed(move |_, _, x, y| {
            let (Some(host), Some(pages)) = (weak.upgrade(), pages.upgrade()) else {
                return;
            };
            if !is_inline_menu(pages.visible_child_name().as_deref()) {
                return;
            }
            if let Some(target) = host.pick(x, y, gtk::PickFlags::DEFAULT) {
                let mut at = Some(target);
                while let Some(widget) = at {
                    if widget.has_css_class("note-footer") {
                        return;
                    }
                    at = widget.parent();
                }
            }
            pages.set_visible_child_name("settings");
        });
        host.as_ref().add_controller(click);
    }

    pub fn dismiss(&self) -> bool {
        let opened = is_inline_menu(self.pages.visible_child_name().as_deref());
        if opened {
            self.pages.set_visible_child_name("settings");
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
        if self.pages.visible_child_name().as_deref() != Some("color") {
            self.color_expand.set_active(
                self.secondary_colors
                    .iter()
                    .any(|button| button.is_active()),
            );
        }
        let paper = style.paper.unwrap_or(Paper::Plain);
        if paper != self.current_paper.get() {
            let from = self.pattern_strokes.get();
            let to = paper_strokes(paper);
            self.current_paper.set(paper);
            if self.pages.visible_child_name().as_deref() == Some("more")
                && self.pattern_area.is_mapped()
                && animations_enabled()
            {
                let strokes = self.pattern_strokes.clone();
                let area_draw = self.pattern_area.downgrade();
                self.pattern_motion.jump(0.);
                self.pattern_motion.animate(
                    &self.pattern_area,
                    1.,
                    MORPH_MS,
                    true,
                    move |t| {
                        let next = std::array::from_fn(|i| from[i].lerp(to[i], t));
                        strokes.set(next);
                        if let Some(area) = area_draw.upgrade() {
                            area.queue_draw();
                        }
                    },
                    || {},
                );
            } else {
                self.pattern_motion.jump(1.);
                self.pattern_strokes.set(to);
                self.pattern_area.queue_draw();
            }
        }
        self.pattern_cycle.set_tooltip_text(Some(&format!(
            "Pattern: {} (click to cycle)",
            paper_name(paper)
        )));
        let font = style.font.unwrap_or(Font::Theme);
        let (label, family, is_theme) = font_display(font, theme);
        self.font_label
            .set_text(if is_theme { "Theme" } else { label });
        let mut description = gtk::pango::FontDescription::from_string(family);
        description
            .set_absolute_size(13. * crate::edge_surface::ui_scale() * gtk::pango::SCALE as f64);
        let attributes = gtk::pango::AttrList::new();
        attributes.insert(gtk::pango::AttrFontDesc::new(&description));
        self.font_label.set_attributes(Some(&attributes));
        let tooltip = if is_theme {
            format!("Theme font ({label}). Click to cycle font.")
        } else {
            format!("{label}. Click to cycle font.")
        };
        self.font_cycle.set_tooltip_text(Some(&tooltip));
        self.font_cycle
            .update_property(&[gtk::accessible::Property::Label(&tooltip)]);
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
        if !editable
            && matches!(
                self.pages.visible_child_name().as_deref(),
                Some("color" | "font")
            )
        {
            self.pages.set_visible_child_name("settings");
        }
        for widget in [
            self.color.upcast_ref::<gtk::Widget>(),
            self.text.upcast_ref(),
            self.checklist.upcast_ref(),
            self.pin.upcast_ref(),
            self.pattern_cycle.upcast_ref(),
            self.delete.upcast_ref(),
        ] {
            widget.set_sensitive(editable);
        }
        if let Some(popout) = &self.popout {
            popout.set_sensitive(editable);
        }
        self.more
            .set_sensitive(editable || self.surface == Surface::Preview);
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

fn pattern_sample(strokes: Rc<Cell<[Stroke; 6]>>) -> gtk::DrawingArea {
    let sample = gtk::DrawingArea::new();
    sample.set_content_width(crate::edge_surface::scale_px(18));
    sample.set_content_height(crate::edge_surface::scale_px(14));
    sample.set_halign(gtk::Align::Center);
    sample.set_valign(gtk::Align::Center);
    sample.set_draw_func(move |area, cr, width, height| {
        let ink = area.color();
        let alpha_base = f64::from(ink.alpha());
        cr.scale(f64::from(width) / 18., f64::from(height) / 14.);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        for stroke in strokes.get() {
            if stroke.alpha <= 0.01 {
                continue;
            }
            cr.set_source_rgba(
                ink.red().into(),
                ink.green().into(),
                ink.blue().into(),
                alpha_base * stroke.alpha,
            );
            cr.set_line_width(stroke.width);
            cr.move_to(stroke.x1, stroke.y1);
            cr.line_to(stroke.x2, stroke.y2);
            let _ = cr.stroke();
        }
    });
    sample
}

fn plus_morph_icon(angle: Rc<Cell<f64>>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    let size = crate::edge_surface::scale_px(12);
    area.set_content_width(size);
    area.set_content_height(size);
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);
    area.set_draw_func(move |widget, cr, width, height| {
        let ink = widget.color();
        cr.scale(f64::from(width) / 12., f64::from(height) / 12.);
        cr.translate(6., 6.);
        cr.rotate(angle.get());
        cr.set_source_rgba(
            ink.red().into(),
            ink.green().into(),
            ink.blue().into(),
            f64::from(ink.alpha()) * 0.85,
        );
        cr.set_line_width(1.6);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        cr.move_to(-3.5, 0.);
        cr.line_to(3.5, 0.);
        cr.move_to(0., -3.5);
        cr.line_to(0., 3.5);
        let _ = cr.stroke();
    });
    area
}

fn cycle_cue_icon(angle: Rc<Cell<f64>>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    let size = crate::edge_surface::scale_px(12);
    area.set_content_width(size);
    area.set_content_height(size);
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);
    area.add_css_class("cycle-icon");
    area.set_draw_func(move |widget, cr, width, height| {
        let ink = widget.color();
        cr.scale(f64::from(width) / 12., f64::from(height) / 12.);
        cr.translate(6., 6.);
        cr.rotate(angle.get());
        cr.set_source_rgba(
            ink.red().into(),
            ink.green().into(),
            ink.blue().into(),
            ink.alpha().into(),
        );
        cr.set_line_width(1.3);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        let r = 4.0;
        let start = -0.35_f64;
        let end = 2.30_f64;
        for _ in 0..2 {
            cr.new_path();
            cr.arc(0., 0., r, start, end);
            let _ = cr.stroke();
            let (nx, ny) = (end.cos(), end.sin());
            let (tx, ty) = (-ny, nx);
            let (px, py) = (r * nx, r * ny);
            cr.new_path();
            cr.move_to(px - tx * 2.0 + nx * 1.35, py - ty * 2.0 + ny * 1.35);
            cr.line_to(px, py);
            cr.line_to(px - tx * 2.0 - nx * 1.35, py - ty * 2.0 - ny * 1.35);
            let _ = cr.stroke();
            cr.rotate(PI);
        }
    });
    area
}
