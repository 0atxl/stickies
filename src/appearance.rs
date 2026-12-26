use crate::{
    app::NoteColor,
    config::{Appearance, Config, Font, Paper, Shape, Theme},
};
use gtk::prelude::*;
use std::{cell::RefCell, rc::Rc};

pub fn toggle(name: &str, label: &str) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::new();
    button.set_icon_name(name);
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button.add_css_class("icon-control");
    button
}

pub fn color_class(color: NoteColor) -> String {
    format!("note-{}", color.name())
}

pub fn set_color(widget: &impl IsA<gtk::Widget>, color: NoteColor) {
    for color in NoteColor::ALL {
        widget.remove_css_class(&color_class(color));
    }
    widget.add_css_class(&color_class(color));
}

pub fn dark(config: &Config) -> bool {
    match config.appearance {
        Appearance::Dark => true,
        Appearance::Light => false,
        Appearance::System => gtk::Settings::default().is_some_and(|s| {
            s.is_gtk_application_prefer_dark_theme()
                || s.gtk_theme_name()
                    .is_some_and(|n| n.to_lowercase().contains("dark"))
        }),
    }
}

pub struct FontCss {
    provider: gtk::CssProvider,
    class: String,
    last: RefCell<String>,
}

impl FontCss {
    pub fn apply(&self, config: &Config, style: &crate::config::NoteStyle) {
        let css = note_font_css(&self.class, config, style);
        if *self.last.borrow() == css {
            return;
        }
        self.provider.load_from_data(&css);
        self.last.replace(css);
    }
}

pub fn note_font_provider(
    owner: &impl IsA<gtk::Widget>,
    title: &gtk::Entry,
    body: &gtk::TextView,
    priority: u32,
) -> FontCss {
    // Display providers need a per-view class to keep different notes isolated.
    let class = format!("note-font-{}", gtk::glib::uuid_string_random());
    title.add_css_class(&class);
    body.add_css_class(&class);
    let provider = gtk::CssProvider::new();
    let display = owner.display();
    gtk::style_context_add_provider_for_display(&display, &provider, priority);
    let cleanup = provider.clone();
    owner.connect_destroy(move |_| {
        gtk::style_context_remove_provider_for_display(&display, &cleanup);
    });
    FontCss {
        provider,
        class,
        last: RefCell::new(String::new()),
    }
}

fn note_font_css(class: &str, config: &Config, style: &crate::config::NoteStyle) -> String {
    let font = match config.font {
        Font::Theme if config.theme == Theme::Notebook => "'Kevin Sans', 'Virgil 3 YOFF', cursive",
        Font::Theme if config.theme == Theme::Playful => "Kalam, cursive",
        Font::Theme if config.theme != Theme::Minimal => "'Virgil 3 YOFF', cursive",
        Font::Theme | Font::Grotesk => "Inter, sans-serif",
        Font::Mono => "'JetBrains Mono', monospace",
        Font::Kalam => "Kalam, cursive",
        Font::Handwritten => "'Virgil 3 YOFF', cursive",
    };
    let (body_size, check_box, check_icon, check_border, check_radius) = match style.text_size {
        // GTK adds 2 * border-width outside min-width/min-height, so size the inner box accordingly.
        crate::config::NoteTextSize::Small => (12, 9, 9, "1.2", "2.5"),
        crate::config::NoteTextSize::Medium => (14, 11, 11, "1.3", "3"),
        crate::config::NoteTextSize::Large => (17, 13, 13, "1.4", "3.5"),
    };
    let title_size = match (config.theme, style.text_size) {
        (Theme::Minimal, crate::config::NoteTextSize::Small) => 18,
        (Theme::Minimal, crate::config::NoteTextSize::Medium) => 20,
        (Theme::Minimal, crate::config::NoteTextSize::Large) => 23,
        (_, crate::config::NoteTextSize::Small) => 19,
        (_, crate::config::NoteTextSize::Medium) => 22,
        (_, crate::config::NoteTextSize::Large) => 25,
    };
    let weight = match style.legacy_text_weight {
        crate::config::LegacyTextWeight::Regular => 400,
        crate::config::LegacyTextWeight::Bold => 700,
    };
    crate::edge_surface::scale_css(&format!(
        ".{class}.editor-title, .{class}.editor-body, .{class}.editor-body text, .{class}.inline-title, .{class}.inline-body, .{class}.inline-body text {{ font-family: {font}; font-weight: {weight}; }}
         .{class}.editor-title, .{class}.inline-title {{ font-size: {title_size}px; }}
         .{class}.editor-body, .{class}.editor-body text, .{class}.inline-body, .{class}.inline-body text {{ font-size: {body_size}px; }}
         .{class} .inline-check check, .{class} .inline-check check:checked {{ min-width: {check_box}px; min-height: {check_box}px; -gtk-icon-size: {check_icon}px; border-width: {check_border}px; border-radius: {check_radius}px; }}"
    ))
}

/// Swatch check-mark ink: light on fills darker than 0.22, where both inks contrast equally.
fn swatch_ink(fill: (u8, u8, u8)) -> &'static str {
    let channel = |c: u8| (f64::from(c) / 255.).powf(2.2);
    let (r, g, b) = fill;
    let luminance = 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
    if luminance < 0.22 {
        "#fffdf7"
    } else {
        "#23262b"
    }
}

pub fn palette_css() -> String {
    NoteColor::ALL
        .into_iter()
        .map(|color| {
            let class = color_class(color);
            let (r, g, b) = color.accent();
            let accent_ink = swatch_ink((r, g, b));
            let (fr, fg, fb) = color.fill();
            let (fr, fg, fb) = (fr * 255., fg * 255., fb * 255.);
            let (nr, ng, nb) = crate::notebook::palette(color);
            let notebook_ink = swatch_ink((nr, ng, nb));
            format!(
                ".note-tab.{class} {{ --edge-accent: rgb({r},{g},{b}); }}
            .edge-result-color.{class}, .management .{class} .tag-bar, .current-color-dot.{class} {{ background: rgb({r},{g},{b}); }}
            /* Swatches preview the note color: accent, Playful fill, or Notebook corner. */
            .note-controls .color-swatch.{class} {{ background: rgb({r},{g},{b}); color: {accent_ink}; }}
            .individual.playful .note-controls .color-swatch.{class}, .management.playful .note-controls .color-swatch.{class} {{ background: rgb({fr:.0},{fg:.0},{fb:.0}); color: #23262b; }}
            .notebook .current-color-dot.{class}, .notebook .note-controls .color-swatch.{class},
            .management.notebook .{class} .tag-bar, .edge-notebook .edge-result-color.{class}
            {{ background: rgb({nr},{ng},{nb}); }}
            .notebook .note-controls .color-swatch.{class} {{ color: {notebook_ink}; }}
            .edge-notebook .note-tab.{class} {{ --edge-accent: rgb({nr},{ng},{nb}); }}
            "
            )
        })
        .collect::<String>()
}

pub fn apply(provider: &gtk::CssProvider, config: &Config) {
    let is_dark = config.theme == Theme::Minimal && dark(config);
    let (bg, fg, muted) = if is_dark {
        ("#22252c", "#f0f0ee", "#afb3ba")
    } else {
        ("#f8f7f3", "#2d2c29", "#7d7971")
    };
    let error = if is_dark { "#ff958e" } else { "#b54343" };
    let font = match config.font {
        Font::Theme if config.theme == Theme::Notebook => "'Kevin Sans', 'Virgil 3 YOFF', cursive",
        Font::Theme if config.theme == Theme::Playful => "Kalam, cursive",
        Font::Theme if config.theme != Theme::Minimal => "'Virgil 3 YOFF', cursive",
        Font::Theme | Font::Grotesk => "Inter, sans-serif",
        Font::Mono => "'JetBrains Mono', monospace",
        Font::Kalam => "Kalam, cursive",
        Font::Handwritten => "'Virgil 3 YOFF', cursive",
    };
    let palette_css = palette_css();
    let tab_colors = NoteColor::ALL
        .into_iter()
        .map(|color| {
            let (r, g, b) = color.fill();
            format!(
                ".edge-playful .note-tab.{} {{ --tab-fill: rgb({:.0},{:.0},{:.0}); background-color: var(--tab-fill); color: #202923; }}",
                color_class(color),
                r * 255.,
                g * 255.,
                b * 255.
            )
        })
        .collect::<String>();
    provider.load_from_data(&crate::edge_surface::scale_css(&format!(r#"
        /* No press or pointer focus rings. Keyboard focus rings and value indicators follow. */
        * {{ outline: none; }}
        button, modelbutton {{ background: transparent; color: inherit; border-color: transparent; box-shadow: none; }}
        .edge-window, .hit-area, .note-window {{ background: transparent; }}
        .metadata, .dim-label {{ color: {muted}; font-size: 11px; }}
        .editor-title {{ background: transparent; color: inherit; border: none; outline: none; box-shadow: none; font-family: {font}; font-weight: 400; padding: 0; min-width: 0; }}
        .editor-body, .editor-body text {{ background: transparent; color: inherit; font-family: {font}; }}
        .editor-body {{ caret-color: currentColor; }}
        .editor-card button {{ color: inherit; }}
        .icon-control {{ background: transparent; border: none; box-shadow: none; min-width: 24px; min-height: 24px; padding: 5px; border-radius: 8px; }}
        .note-tab {{ background: {bg}; color: {fg}; padding: 0; min-width: 0; min-height: 0; }}
        {palette_css}
        {tab_colors}
        .edge-window .note-tab, .edge-window .strip-control, .edge-search, .edge-search * {{ transition: none; animation: none; }}
        .edge-result-color {{ min-width: 8px; min-height: 8px; border-radius: 50%; margin: 0; }}
        popover.edge-search-popover, popover.edge-search-popover > contents {{ background: transparent; padding: 0; margin: 0; border: none; box-shadow: none; }}
        .individual popover > contents {{ background: var(--rail-bg); color: var(--note-ink); border: 1px solid var(--rail-line); border-radius: 15px; padding: 10px; box-shadow: 0 4px 12px alpha(black, .10); }}
        popover button, popover modelbutton {{ min-height: 24px; padding: 4px 8px; font-size: 12px; }}
        scrollbar.vertical, scrollbar.vertical:hover {{ min-width: 6px; background: transparent; }}
        scrollbar.vertical slider, scrollbar.vertical:hover slider {{ min-width: 3px; min-height: 24px; margin: 0 1px; border: none; border-radius: 3px; }}
        scrollbar.horizontal, scrollbar.horizontal:hover {{ min-height: 6px; background: transparent; }}
        scrollbar.horizontal slider, scrollbar.horizontal:hover slider {{ min-height: 3px; min-width: 24px; margin: 1px 0; border: none; border-radius: 3px; }}
        .individual, .management {{ --note-ink: #2d2c29; --rail-bg: #fbf8f0; --rail-line: #e3e0d8; --rail-selected: #ffe4c4; }}
        .individual.playful, .management.playful {{ --note-ink: #202923; --rail-bg: #fffefe; --rail-line: #e6e1e5; --rail-selected: #ffe5ee; }}
        .individual.minimal, .management.minimal {{ --note-ink: #252c34; --rail-bg: #ffffff; --rail-line: #dfe5ec; --rail-selected: #eaf3ff; }}
        .individual.minimal-dark, .management.minimal-dark {{ --note-ink: #edf0f4; --rail-bg: #272c32; --rail-line: #414953; --rail-selected: #34465e; }}
        .individual:not(.minimal):not(.playful):not(.notebook) selection,
        .management:not(.minimal):not(.playful):not(.notebook) selection,
        .edge-window.edge-paper selection {{ background: alpha(#f77f25, .24); color: #2d2c29; }}
        .individual.playful selection, .management.playful selection, .edge-window.edge-playful selection {{ background: alpha(#202923, .16); color: #202923; }}
        .individual.minimal:not(.minimal-dark) selection, .management.minimal:not(.minimal-dark) selection, .edge-window.edge-minimal:not(.edge-minimal-dark) selection {{ background: alpha(#1687ff, .22); color: #252c34; }}
        .individual.minimal-dark selection, .management.minimal-dark selection, .edge-window.edge-minimal-dark selection {{ background: alpha(#66adff, .32); color: #edf0f4; }}
        .individual .editor-card {{ color: var(--note-ink); padding: 20px 18px 18px; }}
        .individual.playful-wavy .editor-card {{ padding-bottom: 26px; }}
        .individual toast {{ padding: 6px 8px; border-spacing: 4px; border-radius: 12px; font-size: 12px; }}
        .individual .editor-title {{ font-size: 22px; }}
        .individual.minimal .editor-title {{ font-size: 20px; font-weight: 600; }}
        .individual .note-resize-grip {{ color: var(--note-ink); opacity: 0; }}
        .individual:hover .note-resize-grip {{ opacity: .3; }}
        .individual .editor-body, .individual .editor-body text {{ font-size: 14px; }}
        .note-controls .text-controls {{ background: alpha(currentColor, .06); border: none; border-radius: 999px; padding: 2px; }}
        .note-controls .text-controls button {{ min-width: 24px; min-height: 22px; padding: 0; border: 0; border-radius: 999px; background: transparent; box-shadow: none; font-family: Inter, sans-serif; font-size: 11px; font-weight: 600; color: inherit; opacity: .78; }}
        .note-controls .text-controls button:hover {{ background-color: alpha(currentColor, .08); opacity: 1; }}
        .note-controls .text-controls button:checked {{ background: var(--rail-selected); box-shadow: 0 1px 2px alpha(black, .12); opacity: 1; }}
        .inline-check {{ min-width: 0; min-height: 0; color: inherit; padding: 0; margin: 0 6px 0 0; }}
        .inline-check check, .inline-check check:checked {{
          min-width: 11px; min-height: 11px; padding: 0; margin: 0; -gtk-icon-size: 11px;
          border: 1.3px solid currentColor; border-radius: 3px; background: transparent;
          box-shadow: none; color: inherit;
        }}
        .inline-check check:hover {{ background: alpha(currentColor, .06); }}
        .inline-check:focus-visible check {{ box-shadow: 0 0 0 2px alpha(currentColor, .22); }}
        .note-footer {{ font-family: Inter, sans-serif; font-size: 12.5px; background: var(--rail-bg); color: var(--note-ink); border: 1px solid alpha(var(--note-ink), .10); border-radius: 999px; padding: 2px 5px; box-shadow: 0 2px 8px alpha(black, .10), 0 1px 2px alpha(black, .06); }}
        .note-drag-handle {{ padding: 0; }}
        .note-drag-grip {{ background: alpha(var(--note-ink), .30); border-radius: 2px; }}
        .note-drag-handle:hover .note-drag-grip {{ background: alpha(var(--note-ink), .50); }}
        .note-footer button {{ min-width: 28px; min-height: 28px; padding: 0; border: none; border-radius: 999px; background: transparent; box-shadow: none; color: inherit; opacity: .85; font-weight: 600; }}
        .note-footer .pill-back {{ min-width: 22px; min-height: 22px; opacity: .58; }}
        .note-footer .pill-cycle {{ min-width: 0; min-height: 26px; padding: 0 7px; border-radius: 999px; background: alpha(currentColor, .06); font-weight: 400; opacity: 1; }}
        .note-footer .pill-cycle-icon {{ min-width: 0; min-height: 26px; padding: 0 5px; border-radius: 999px; background: alpha(currentColor, .06); opacity: 1; }}
        .note-footer .pill-restore {{ min-width: 0; min-height: 26px; padding: 0 11px; border-radius: 999px; background: var(--rail-selected); font-size: 12px; font-weight: 600; opacity: 1; }}
        .note-footer .pill-restore:hover {{ background-color: alpha(currentColor, .12); }}
        .note-footer .copy-confirm {{ font-size: 13px; font-weight: 700; }}
        .note-footer .note-more .icon-control {{ min-width: 26px; min-height: 26px; }}
        .note-footer .cycle-icon {{ opacity: .5; -gtk-icon-size: 12px; }}
        .note-footer .pill-divider {{ min-width: 1px; min-height: 16px; margin: 5px 2px; background: var(--rail-line); }}
        .current-color-dot {{ border-radius: 50%; border: 1px solid alpha(currentColor, .22); }}
        .note-popover contents {{ background: var(--rail-bg); color: var(--note-ink); border: 1px solid var(--rail-line); border-radius: 15px; padding: 10px; box-shadow: 0 4px 12px alpha(black, .10); font-family: Inter, sans-serif; font-size: 12px; }}
        .note-popover > arrow {{ min-width: 10px; min-height: 6px; background: var(--rail-bg); border: 1px solid var(--rail-line); }}
        popover.note-emoji, popover.note-emoji text {{ font-family: Inter, sans-serif; font-size: 13px; font-weight: 400; }}
        popover.note-emoji > contents {{ padding: 4px; }}
        popover.note-emoji emoji {{ font-size: 20px; padding: 3px; }}
        popover.note-emoji .emoji-searchbar, popover.note-emoji .emoji-toolbar {{ padding: 4px; border-spacing: 2px; }}
        popover.note-emoji .emoji-section {{ min-width: 18px; min-height: 20px; padding: 2px; -gtk-icon-size: 14px; }}
        popover.note-emoji searchentry {{ font-size: 13px; min-height: 28px; padding: 2px 6px; }}
        .selection-tools button {{ min-width: 28px; min-height: 28px; padding: 0; background: transparent; border: none; border-radius: 999px; box-shadow: none; color: inherit; opacity: .85; }}
        .selection-tools .selection-divider {{ min-width: 1px; margin: 5px 2px; background: var(--rail-line); }}
        .note-footer button:hover, .note-controls button:hover, .selection-tools button:hover {{ background-color: alpha(currentColor, .08); opacity: 1; }}
        .note-footer button:checked, .selection-tools button:checked {{ background-color: var(--rail-selected); opacity: 1; }}
        .note-footer .color-swatch:hover {{ box-shadow: inset 0 0 0 17px alpha(black, .08); }}
        .note-footer .palette-expand {{ min-width: 22px; min-height: 22px; padding: 0; font-size: 13px; font-weight: 600; border-radius: 999px; background: alpha(currentColor, .06); }}
        .note-footer .palette-expand:checked {{ background: var(--rail-selected); }}
        .note-footer .delete-action {{ color: #b43c36; }}
        .minimal-dark .note-footer .delete-action {{ color: #ff958e; }}
        .save-error {{ color: {error}; }}
        .note-popover button:focus-visible {{ outline: 2px solid currentColor; outline-offset: -2px; }}
        /* Keyboard focus only: pointer focus keeps the bare controls. */
        .individual button:focus-visible, .management button:focus-visible,
        .individual checkbutton:focus-visible, .management checkbutton:focus-visible,
        .management switch:focus-visible, .management link:focus-visible {{ outline: 2px solid currentColor; outline-offset: -2px; }}
        .note-footer .color-swatch {{ min-width: 17px; min-height: 17px; padding: 0; border-radius: 50%; color: #23262b; border: none; box-shadow: inset 0 0 0 1px alpha(black, .12); font-size: 10px; font-weight: 700; opacity: 1; }}
        .note-footer .color-swatch:checked {{ box-shadow: 0 0 0 1.5px var(--rail-bg), 0 0 0 3px var(--note-ink); }}
        .individual:not(.minimal):not(.playful):not(.notebook) .editor-card > :not(.note-footer) {{ margin-left: 6px; }}
        .note-popover button {{ opacity: 1; }}

    "#)));
}

pub fn ruled_pitch(size: crate::config::NoteTextSize) -> i32 {
    match size {
        crate::config::NoteTextSize::Small => 20,
        crate::config::NoteTextSize::Medium => 24,
        crate::config::NoteTextSize::Large => 28,
    }
}

pub struct RuleSync {
    pub body: gtk::TextView,
    pub vadj: gtk::Adjustment,
    pub text_size: Rc<std::cell::Cell<crate::config::NoteTextSize>>,
}

pub fn attach_rule_sync(
    area: &gtk::DrawingArea,
    slot: &Rc<RefCell<Option<RuleSync>>>,
    config: Rc<RefCell<Config>>,
    sync: RuleSync,
) {
    let weak = area.downgrade();
    sync.vadj.connect_value_changed(move |_| {
        if matches!(config.borrow().paper, Paper::Grid | Paper::Ruled)
            && let Some(area) = weak.upgrade()
        {
            area.queue_draw();
        }
    });
    slot.replace(Some(sync));
}

fn compute_rule_layout(
    area: &gtk::DrawingArea,
    sync: &RuleSync,
    scale: f64,
) -> Option<(f64, f64, f64)> {
    let pt = sync
        .body
        .compute_point(area, &gtk::graphene::Point::new(0., 0.))?;
    let body_y_sheet = f64::from(pt.y()) / scale - 8.0 + f64::from(sync.body.top_margin()) / scale;
    let metrics = sync.body.pango_context().metrics(None, None);
    let ascent = metrics.ascent() as f64 / f64::from(gtk::pango::SCALE) / scale;
    let pitch = f64::from(ruled_pitch(sync.text_size.get()));
    let scroll_y = sync.vadj.value() / scale;
    let anchor = body_y_sheet + ascent + 3.0 - scroll_y;
    let first = body_y_sheet + (anchor - body_y_sheet).rem_euclid(pitch);
    Some((body_y_sheet, first, pitch))
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct PaperBaseKey {
    width: i32,
    height: i32,
    sx_bits: u64,
    sy_bits: u64,
    ui_scale_bits: u64,
    virtual_size: Option<(i32, i32)>,
    theme: Theme,
    dark: bool,
    playful_edges: crate::config::PlayfulEdges,
    shape: Shape,
    paper_is_dots: bool,
    color: NoteColor,
    seed: u64,
    binding: crate::notebook::Binding,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct PaperFullKey {
    paper: Paper,
    rule_layout: Option<(i64, i64, i64)>,
}

struct PaperCache {
    base_key: PaperBaseKey,
    base: gtk::cairo::ImageSurface,
    sheet: Option<gtk::cairo::Path>,
    full_key: PaperFullKey,
    full: gtk::cairo::ImageSurface,
}

fn quantize_rule(layout: Option<(f64, f64, f64)>) -> Option<(i64, i64, i64)> {
    layout.map(|(body_y, first_y, pitch)| {
        (
            (body_y * 2.).round() as i64,
            (first_y * 2.).round() as i64,
            (pitch * 2.).round() as i64,
        )
    })
}

/// Draw only the paper decoration; text and controls remain native GTK widgets.
pub fn paper_preview(
    config: Rc<RefCell<Config>>,
    color: Rc<std::cell::Cell<NoteColor>>,
    seed: Rc<std::cell::Cell<u64>>,
) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    let rule_sync: Rc<RefCell<Option<RuleSync>>> = Rc::new(RefCell::new(None));
    let cache: Rc<RefCell<Option<PaperCache>>> = Rc::new(RefCell::new(None));
    area.set_draw_func(move |area, cr, width, height| {
        let config = config.borrow();
        let scale = crate::edge_surface::ui_scale();
        let virtual_w = (140. * scale).round() as i32;
        let virtual_h = (160. * scale).round() as i32;
        draw_paper_cached(
            area,
            cr,
            (width, height),
            Some((virtual_w, virtual_h)),
            &config,
            color.get(),
            seed.get(),
            crate::notebook::Binding::Spiral,
            &rule_sync,
            &cache,
        );
    });
    area
}

pub fn paper_background_synced(
    config: Rc<RefCell<Config>>,
    color: Rc<std::cell::Cell<NoteColor>>,
    seed: Rc<std::cell::Cell<u64>>,
    binding: impl Fn(&Config) -> crate::notebook::Binding + 'static,
    rule_sync: Rc<RefCell<Option<RuleSync>>>,
) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    let cache: Rc<RefCell<Option<PaperCache>>> = Rc::new(RefCell::new(None));
    area.set_draw_func(move |area, cr, width, height| {
        let config = config.borrow();
        draw_paper_cached(
            area,
            cr,
            (width, height),
            None,
            &config,
            color.get(),
            seed.get(),
            binding(&config),
            &rule_sync,
            &cache,
        );
    });
    area
}

#[allow(clippy::too_many_arguments)]
fn draw_paper_cached(
    area: &gtk::DrawingArea,
    cr: &gtk::cairo::Context,
    (width, height): (i32, i32),
    virtual_size: Option<(i32, i32)>,
    config: &Config,
    color: NoteColor,
    seed: u64,
    binding: crate::notebook::Binding,
    rule_sync: &Rc<RefCell<Option<RuleSync>>>,
    cache_slot: &Rc<RefCell<Option<PaperCache>>>,
) {
    if width <= 0 || height <= 0 {
        return;
    }
    let scale = crate::edge_surface::ui_scale();
    let (raw_sx, raw_sy) = cr.target().device_scale();
    let sx = if raw_sx.is_finite() && raw_sx > 0. {
        raw_sx
    } else {
        1.
    };
    let sy = if raw_sy.is_finite() && raw_sy > 0. {
        raw_sy
    } else {
        1.
    };
    let rule_layout = if matches!(config.paper, Paper::Grid | Paper::Ruled) {
        rule_sync
            .borrow()
            .as_ref()
            .and_then(|sync| compute_rule_layout(area, sync, scale))
    } else {
        None
    };
    let base_key = PaperBaseKey {
        width,
        height,
        sx_bits: sx.to_bits(),
        sy_bits: sy.to_bits(),
        ui_scale_bits: scale.to_bits(),
        virtual_size,
        theme: config.theme,
        dark: dark(config),
        playful_edges: config.playful_edges,
        shape: config.shape,
        paper_is_dots: config.paper == Paper::Dots && config.theme != Theme::Notebook,
        color,
        seed,
        binding,
    };
    let full_key = PaperFullKey {
        paper: config.paper,
        rule_layout: quantize_rule(rule_layout),
    };
    let (draw_w, draw_h) = virtual_size.unwrap_or((width, height));
    let (preview_sx, preview_sy) = virtual_size.map_or((1., 1.), |(vw, vh)| {
        (
            f64::from(width) / f64::from(vw),
            f64::from(height) / f64::from(vh),
        )
    });
    let mut cache_ref = cache_slot.borrow_mut();
    let base_valid = cache_ref
        .as_ref()
        .is_some_and(|cache| cache.base_key == base_key);
    let full_valid = base_valid
        && cache_ref
            .as_ref()
            .is_some_and(|cache| cache.full_key == full_key);
    if full_valid && let Some(cache) = cache_ref.as_ref() {
        let _ = cr.set_source_surface(&cache.full, 0., 0.);
        let _ = cr.paint();
        return;
    }
    let pw = (f64::from(width) * sx).ceil().max(1.) as i32;
    let ph = (f64::from(height) * sy).ceil().max(1.) as i32;
    if !base_valid {
        let (Ok(base), Ok(full)) = (
            gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, pw, ph),
            gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, pw, ph),
        ) else {
            return;
        };
        base.set_device_scale(sx, sy);
        full.set_device_scale(sx, sy);
        let sheet = if let Ok(bc) = gtk::cairo::Context::new(&base) {
            bc.scale(preview_sx, preview_sy);
            draw_paper_base(&bc, (draw_w, draw_h), config, color, seed, binding, scale)
        } else {
            None
        };
        *cache_ref = Some(PaperCache {
            base_key,
            base,
            sheet,
            full_key,
            full,
        });
    }
    let Some(cache) = cache_ref.as_mut() else {
        return;
    };
    if let Ok(fc) = gtk::cairo::Context::new(&cache.full) {
        fc.set_operator(gtk::cairo::Operator::Source);
        let _ = fc.set_source_surface(&cache.base, 0., 0.);
        let _ = fc.paint();
        fc.set_operator(gtk::cairo::Operator::Over);
        fc.scale(preview_sx, preview_sy);
        if let Some(sheet) = cache.sheet.as_ref() {
            draw_paper_overlay(
                &fc,
                (draw_w, draw_h),
                config,
                color,
                binding,
                scale,
                sheet,
                rule_layout,
            );
        }
    }
    cache.full_key = full_key;
    let _ = cr.set_source_surface(&cache.full, 0., 0.);
    let _ = cr.paint();
}

fn draw_paper_base(
    cr: &gtk::cairo::Context,
    (width, height): (i32, i32),
    config: &Config,
    color: NoteColor,
    seed: u64,
    binding: crate::notebook::Binding,
    scale: f64,
) -> Option<gtk::cairo::Path> {
    if config.theme == Theme::Notebook {
        let w = (f64::from(width) / scale - 16.).max(1.);
        let h = (f64::from(height) / scale - 16.).max(1.);
        let _ = cr.save();
        cr.scale(scale, scale);
        cr.translate(8., 8.);
        let sheet = crate::notebook::draw_base(cr, w, h, seed, binding);
        let _ = cr.restore();
        return sheet;
    }
    let wavy = config.theme == Theme::Playful && !config.clean_playful();
    let width = f64::from(width) / scale;
    let height = f64::from(height) / scale;
    let inset = if wavy { 20. } else { 16. };
    let w = (width - inset).max(1.);
    let h = (height - inset).max(1.);
    let _ = cr.save();
    cr.scale(scale, scale);
    cr.translate(8., 8.);
    if config.clean_playful() {
        for spread in (1..=6).rev() {
            let spread = f64::from(spread);
            let _ = cr.save();
            cr.translate(-spread / 2., 2. - spread / 2.);
            note_outline(cr, w + spread, h + spread, config, seed);
            cr.set_source_rgba(0.12, 0.17, 0.14, 0.018);
            let _ = cr.fill();
            let _ = cr.restore();
        }
    } else if wavy {
        let _ = cr.save();
        cr.translate(6., 7.);
        note_outline(cr, w, h, config, seed);
        cr.set_source_rgba(0.12, 0.16, 0.13, 0.45);
        let _ = cr.fill();
        let _ = cr.restore();
    } else {
        for offset in (1..=5).rev() {
            let _ = cr.save();
            cr.translate(0., f64::from(offset));
            note_outline(cr, w, h, config, seed);
            let alpha = if config.theme == Theme::Paper {
                0.032
            } else if dark(config) {
                0.045
            } else {
                0.025
            };
            cr.set_source_rgba(0.16, 0.18, 0.22, alpha);
            let _ = cr.fill();
            let _ = cr.restore();
        }
    }
    note_outline(cr, w, h, config, seed);
    let sheet = cr.copy_path().ok();
    let (r, g, b, a) = match config.theme {
        Theme::Minimal if dark(config) => (39. / 255., 44. / 255., 50. / 255., 1.),
        Theme::Minimal => (1., 1., 1., 1.),
        Theme::Paper | Theme::Notebook => (1., 0.966, 0.864, 1.),
        Theme::Playful => {
            let (r, g, b) = color.fill();
            (r, g, b, 1.)
        }
    };
    if config.clean_playful() {
        let fill = gtk::cairo::LinearGradient::new(0., 0., w * 0.35, h);
        fill.add_color_stop_rgb(
            0.,
            r + (1. - r) * 0.08,
            g + (1. - g) * 0.08,
            b + (1. - b) * 0.08,
        );
        fill.add_color_stop_rgb(0.65, r, g, b);
        fill.add_color_stop_rgb(1., r * 0.975, g * 0.975, b * 0.975);
        let _ = cr.set_source(&fill);
    } else {
        cr.set_source_rgba(r, g, b, a);
    }
    let _ = cr.fill_preserve();
    if config.clean_playful() {
        cr.set_source_rgba(0.12, 0.16, 0.13, 0.12);
        cr.set_line_width(0.8);
    } else if wavy {
        cr.set_source_rgb(0.10, 0.12, 0.11);
        cr.set_line_width(3.2);
    } else if config.theme == Theme::Minimal && dark(config) {
        cr.set_source_rgba(0.75, 0.80, 0.86, 0.12);
        cr.set_line_width(0.7);
    } else {
        cr.set_source_rgba(
            0.22,
            0.24,
            0.27,
            if config.theme == Theme::Minimal && !dark(config) {
                0.12
            } else {
                0.16
            },
        );
        cr.set_line_width(0.7);
    }
    let _ = cr.stroke_preserve();
    if config.paper == Paper::Dots {
        let _ = cr.save();
        cr.clip();
        if config.theme == Theme::Minimal && dark(config) {
            cr.set_source_rgba(0.82, 0.87, 0.92, 0.14);
        } else {
            cr.set_source_rgba(0.25, 0.27, 0.32, 0.14);
        }
        let (dw, dh) = (width.ceil() as i32, height.ceil() as i32);
        cr.new_path();
        for x in (16..dw).step_by(20) {
            for y in (60..dh).step_by(20) {
                cr.new_sub_path();
                cr.arc(f64::from(x), f64::from(y), 1., 0., std::f64::consts::TAU);
            }
        }
        let _ = cr.fill();
        let _ = cr.restore();
    }
    let _ = cr.restore();
    sheet
}

#[allow(clippy::too_many_arguments)]
fn draw_paper_overlay(
    cr: &gtk::cairo::Context,
    (width, height): (i32, i32),
    config: &Config,
    color: NoteColor,
    binding: crate::notebook::Binding,
    scale: f64,
    sheet: &gtk::cairo::Path,
    rule_layout: Option<(f64, f64, f64)>,
) {
    if config.theme == Theme::Notebook {
        let w = (f64::from(width) / scale - 16.).max(1.);
        let h = (f64::from(height) / scale - 16.).max(1.);
        let _ = cr.save();
        cr.scale(scale, scale);
        cr.translate(8., 8.);
        crate::notebook::draw_overlay(cr, w, h, config, color, binding, sheet, rule_layout);
        let _ = cr.restore();
        return;
    }
    let wavy = config.theme == Theme::Playful && !config.clean_playful();
    let width = f64::from(width) / scale;
    let height = f64::from(height) / scale;
    let inset = if wavy { 20. } else { 16. };
    let w = (width - inset).max(1.);
    let h = (height - inset).max(1.);
    let _ = cr.save();
    cr.scale(scale, scale);
    cr.translate(8., 8.);
    cr.new_path();
    cr.append_path(sheet);
    cr.clip();
    if matches!(config.paper, Paper::Grid | Paper::Ruled) {
        if config.theme == Theme::Minimal && dark(config) {
            cr.set_source_rgba(0.82, 0.87, 0.92, 0.14);
        } else {
            cr.set_source_rgba(0.25, 0.27, 0.32, 0.14);
        }
        cr.set_line_width(0.7);
        let (dw, dh) = (width.ceil() as i32, height.ceil() as i32);
        if let Some((body_y, first_y, pitch)) = rule_layout {
            let mut y = first_y;
            while y < h {
                let sy = y.floor() + 0.5;
                cr.move_to(0., sy);
                cr.line_to(w, sy);
                y += pitch;
            }
            if config.paper == Paper::Grid {
                let top = body_y.max(48.);
                let mut x = 16.0_f64;
                while x < w {
                    let sx = x.floor() + 0.5;
                    cr.move_to(sx, top);
                    cr.line_to(sx, h);
                    x += pitch;
                }
            }
        } else {
            for y in (60..dh).step_by(24) {
                let sy = f64::from(y) + 0.5;
                cr.move_to(0., sy);
                cr.line_to(w, sy);
            }
            if config.paper == Paper::Grid {
                for x in (16..dw).step_by(24) {
                    let sx = f64::from(x) + 0.5;
                    cr.move_to(sx, 48.);
                    cr.line_to(sx, h);
                }
            }
        }
        let _ = cr.stroke();
    }
    if config.theme != Theme::Playful {
        let (r, g, b) = color.accent();
        let (r, g, b) = (
            f64::from(r) / 255.,
            f64::from(g) / 255.,
            f64::from(b) / 255.,
        );
        cr.set_source_rgb(r, g, b);
        if config.theme == Theme::Minimal {
            cr.rectangle(0., 0., w, 5.);
        } else {
            cr.rectangle(0., 0., 9., h);
        }
        let _ = cr.fill();
    }
    let _ = cr.restore();
}

/// The paper, its shadow and its clipping path share this outline.
pub(super) fn note_outline(cr: &gtk::cairo::Context, w: f64, h: f64, config: &Config, seed: u64) {
    if config.theme == Theme::Notebook {
        crate::notebook::outline(cr, w, h, seed);
        return;
    }
    if config.clean_playful() {
        let radius = 22_f64.min(w / 4.).min(h / 4.);
        let quarter = std::f64::consts::FRAC_PI_2;
        cr.new_path();
        cr.arc(w - radius, radius, radius, -quarter, 0.);
        cr.arc(w - radius, h - radius, radius, 0., quarter);
        cr.arc(radius, h - radius, radius, quarter, 2. * quarter);
        cr.arc(radius, radius, radius, 2. * quarter, 3. * quarter);
        cr.close_path();
        return;
    }
    let shape = if config.theme == Theme::Minimal {
        Shape::Square
    } else {
        config.shape
    };
    let bottom = if config.theme == Theme::Paper && shape != Shape::Square {
        0.
    } else {
        18.
    };
    let radius = if config.theme == Theme::Minimal {
        (20., 20.)
    } else {
        (18., bottom)
    };
    sheet_path(
        cr,
        w,
        h,
        shape,
        radius,
        config.theme == Theme::Playful,
        seed,
    );
}

pub(super) fn sheet_path(
    cr: &gtk::cairo::Context,
    w: f64,
    h: f64,
    shape: Shape,
    radius: (f64, f64),
    playful: bool,
    seed: u64,
) {
    let r = radius.0.min(w / 4.).min(h / 4.);
    let bottom = radius.1.min(w / 4.).min(h / 4.);
    cr.new_path();
    cr.move_to(r, 0.);
    edge_path(cr, (r, 0.), (w - r, 0.), playful, false, seed ^ 11);
    cr.curve_to(w, 0., w, 0., w, r);
    edge_path(cr, (w, r), (w, h - bottom), playful, false, seed ^ 23);
    cr.curve_to(w, h, w, h, w - bottom, h);
    edge_path(
        cr,
        (w - bottom, h),
        (bottom, h),
        playful || shape != Shape::Square,
        !playful,
        seed ^ 37,
    );
    cr.curve_to(0., h, 0., h, 0., h - bottom);
    edge_path(cr, (0., h - bottom), (0., r), playful, false, seed ^ 53);
    cr.curve_to(0., 0., 0., 0., r, 0.);
    cr.close_path();
}

fn edge_path(
    cr: &gtk::cairo::Context,
    from: (f64, f64),
    to: (f64, f64),
    wobble: bool,
    torn: bool,
    seed: u64,
) {
    if !wobble {
        cr.line_to(to.0, to.1);
        return;
    }
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let len = dx.hypot(dy);
    if len < 1. {
        cr.line_to(to.0, to.1);
        return;
    }
    let step = if torn { 6. } else { 48. };
    let amplitude = if torn { 3.2 } else { 3.4 };
    let noise = |i: usize| {
        let mut n = seed.wrapping_add((i as u64).wrapping_mul(0x9e3779b97f4a7c15));
        n = (n ^ (n >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        n = (n ^ (n >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((n ^ (n >> 31)) as f64 / u64::MAX as f64 * 2. - 1.) * amplitude
    };
    let point = |t: f64, offset: f64| {
        (
            from.0 + dx / len * t - dy / len * offset,
            from.1 + dy / len * t + dx / len * offset,
        )
    };
    let mut points = vec![from];
    let mut t = 0.;
    let mut i = 0;
    loop {
        i += 1;
        // Uneven fiber breaks ride on broader, shallow dips in the paper edge.
        t += if torn {
            3. + (noise(i + 101) / amplitude + 1.) * 3.5
        } else {
            step
        };
        if t >= len {
            break;
        }
        let offset = if torn {
            noise(i) * 0.45
                + (t / 23. + (seed % 7) as f64).sin() * 2.1
                + (t / 47. + (seed % 11) as f64).sin() * 1.5
        } else {
            noise(i)
        };
        let taper = if torn {
            (t / 12.).min(1.) * ((len - t) / 12.).min(1.)
        } else {
            ((len - t) / step).min(1.)
        };
        points.push(point(t, offset * taper));
    }
    points.push(to);
    if torn {
        for &(x, y) in &points[1..] {
            cr.line_to(x, y);
        }
    } else {
        // Shared tangents at segment joins keep all four edges smooth.
        for i in 0..points.len() - 1 {
            let p0 = points[i.saturating_sub(1)];
            let p1 = points[i];
            let p2 = points[i + 1];
            let p3 = points[(i + 2).min(points.len() - 1)];
            cr.curve_to(
                p1.0 + (p2.0 - p0.0) / 6.,
                p1.1 + (p2.1 - p0.1) / 6.,
                p2.0 - (p3.0 - p1.0) / 6.,
                p2.1 - (p3.1 - p1.1) / 6.,
                p2.0,
                p2.1,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ruled_pitch;
    use crate::config::NoteTextSize;
    use crate::note_session::checklist_indent_px;

    #[test]
    fn checklist_indent_and_ruled_pitch_scale_with_text_size() {
        assert_eq!(checklist_indent_px(NoteTextSize::Small), 17);
        assert_eq!(checklist_indent_px(NoteTextSize::Medium), 20);
        assert_eq!(checklist_indent_px(NoteTextSize::Large), 22);
        assert_eq!(ruled_pitch(NoteTextSize::Small), 20);
        assert_eq!(ruled_pitch(NoteTextSize::Medium), 24);
        assert_eq!(ruled_pitch(NoteTextSize::Large), 28);
    }
}
