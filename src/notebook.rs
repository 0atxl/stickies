//! Native Notebook paper and stationery rendering adapted from Looseleaf
//! (attribution in assets/fonts/Notebook-LICENSE.txt).
//! Text, input, geometry and motion remain owned by native GTK widgets.
use crate::{
    app::NoteColor,
    config::{Config, Paper},
};
use gtk::{cairo, gdk::prelude::GdkCairoContextExt};

pub const PAPER: (f64, f64, f64) = (248. / 255., 245. / 255., 238. / 255.);

thread_local! {
    // Decode and upload the three cold-stock paper tiles once as repeating Cairo patterns.
    static TOOTH: Vec<(cairo::SurfacePattern, f64, f64)> =
        [("cloud", 720.), ("relief", 192.), ("fibre", 240.)]
            .into_iter()
            .filter_map(|(name, size)| {
                let tile = match gtk::gdk_pixbuf::Pixbuf::from_resource(
                    &format!("/dev/stickies/Stickies/notebook/{name}.png"),
                ) {
                    Ok(tile) => tile,
                    Err(error) => {
                        eprintln!("Warning: could not load Notebook paper {name}: {error}");
                        return None;
                    }
                };
                let surface = cairo::ImageSurface::create(
                    cairo::Format::ARgb32,
                    tile.width(),
                    tile.height(),
                )
                .ok()?;
                {
                    let cr = cairo::Context::new(&surface).ok()?;
                    cr.set_source_pixbuf(&tile, 0., 0.);
                    cr.set_operator(cairo::Operator::Source);
                    cr.paint().ok()?;
                }
                let pattern = cairo::SurfacePattern::create(&surface);
                pattern.set_extend(cairo::Extend::Repeat);
                Some((pattern, f64::from(tile.width()) / size, size))
            })
            .collect();
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Binding {
    Spiral,
    Tape { bottom: bool },
    Clip,
}

/// Looseleaf's four-sided crimped paper edge. The docked connector clips against this path.
pub fn outline(cr: &cairo::Context, w: f64, h: f64, seed: u64) {
    let sides = [
        (0., 0., 1., 0., w),
        (w, 0., 0., 1., h),
        (w, h, -1., 0., w),
        (0., h, 0., -1., h),
    ];
    let mut points = Vec::new();
    for (side, (x, y, dx, dy, length)) in sides.into_iter().enumerate() {
        let count = (length / 2.1).round().max(2.) as usize;
        let side_seed = seed ^ ((side as u64 + 1) << 32);
        for index in 0..=count {
            let along = length * index as f64 / count as f64;
            let fade = (along.min(length - along) / 7.).min(1.);
            let depth = 1.5
                + 0.60 * crimp_noise(side_seed, along / 22.)
                + 0.36 * crimp_noise(side_seed ^ 0x5027, along / 3.2)
                + 0.15 * crimp_noise(side_seed ^ 0x91d5, along / 0.9);
            let depth = (depth.max(0.15) * (0.35 + 0.65 * fade)).min(w.min(h) / 4.);
            points.push((x + dx * along - dy * depth, y + dy * along + dx * depth));
        }
    }
    let midpoint = |a: (f64, f64), b: (f64, f64)| ((a.0 + b.0) / 2., (a.1 + b.1) / 2.);
    let mut start = midpoint(points[points.len() - 1], points[0]);
    cr.new_path();
    cr.move_to(start.0, start.1);
    for (index, &control) in points.iter().enumerate() {
        let end = midpoint(control, points[(index + 1) % points.len()]);
        cr.curve_to(
            start.0 + (control.0 - start.0) * 2. / 3.,
            start.1 + (control.1 - start.1) * 2. / 3.,
            end.0 + (control.0 - end.0) * 2. / 3.,
            end.1 + (control.1 - end.1) * 2. / 3.,
            end.0,
            end.1,
        );
        start = end;
    }
    cr.close_path();
}

fn crimp_noise(seed: u64, position: f64) -> f64 {
    let knot = position.floor();
    let t = position - knot;
    let sample = |offset: i64| {
        let index = (knot as i64 + offset) as u64;
        let mut value = seed.wrapping_add(index.wrapping_mul(0x9e3779b97f4a7c15));
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
        (value ^ (value >> 31)) as f64 / u64::MAX as f64 * 2. - 1.
    };
    let [a, b, c, d] = [-1, 0, 1, 2].map(sample);
    0.5 * (2. * b
        + t * ((c - a) + t * ((2. * a - 5. * b + 4. * c - d) + t * (3. * (b - c) + d - a))))
}

fn cut_outline(cr: &cairo::Context, w: f64, h: f64, seed: u64) {
    let drift = |shift| ((seed.rotate_left(shift) % 101) as f64 / 100. - 0.5) * 1.1;
    let r = 3_f64.min(w / 4.).min(h / 4.);
    cr.new_path();
    cr.move_to(r, 0.);
    cr.curve_to(w * 0.32, drift(7), w * 0.68, drift(13), w - r, 0.);
    cr.curve_to(w, 0., w, 0., w, r);
    cr.curve_to(w + drift(17), h * 0.33, w + drift(23), h * 0.67, w, h - r);
    cr.curve_to(w, h, w, h, w - r, h);
    cr.curve_to(w * 0.68, h + drift(29), w * 0.32, h + drift(31), r, h);
    cr.curve_to(0., h, 0., h, 0., h - r);
    cr.curve_to(drift(37), h * 0.67, drift(41), h * 0.33, 0., r);
    cr.curve_to(0., 0., 0., 0., r, 0.);
    cr.close_path();
}

pub fn draw_base(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    seed: u64,
    binding: Binding,
) -> Option<cairo::Path> {
    let loose = binding != Binding::Spiral;
    if loose {
        outline(cr, w, h, seed);
    } else {
        cut_outline(cr, w, h, seed);
    }
    let sheet = cr.copy_path().ok()?;
    cr.new_path();
    // Warm umber lift shadow.
    for (offset, alpha) in [(4., 0.025), (3., 0.04), (2., 0.065), (1., 0.13)] {
        let _ = cr.save();
        cr.translate(0., offset);
        cr.append_path(&sheet);
        cr.set_source_rgba(58. / 255., 44. / 255., 30. / 255., alpha);
        let _ = cr.fill();
        let _ = cr.restore();
    }
    if !loose {
        for offset in [3., 1.5] {
            let _ = cr.save();
            cr.translate(offset, offset);
            cr.append_path(&sheet);
            cr.set_source_rgb(236. / 255., 230. / 255., 218. / 255.);
            let _ = cr.fill();
            let _ = cr.restore();
        }
    }
    cr.append_path(&sheet);
    cr.set_source_rgb(PAPER.0, PAPER.1, PAPER.2);
    let _ = cr.fill_preserve();
    cr.set_source_rgba(
        42. / 255.,
        36. / 255.,
        32. / 255.,
        if loose { 0.16 } else { 0.40 },
    );
    cr.set_line_width(if loose { 0.7 } else { 0.9 });
    let _ = cr.stroke_preserve();
    let _ = cr.save();
    cr.clip();
    let dx = -((seed % 113) as f64);
    let dy = -((seed % 79) as f64);
    TOOTH.with(|tiles| {
        for (pattern, tile_scale, _) in tiles {
            let _ = cr.save();
            cr.scale(1. / tile_scale, 1. / tile_scale);
            cr.translate(dx, dy);
            let _ = cr.set_source(pattern);
            let _ = cr.paint_with_alpha(0.65);
            let _ = cr.restore();
        }
    });
    let _ = cr.restore();
    Some(sheet)
}

#[allow(clippy::too_many_arguments)]
pub fn draw_overlay(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    config: &Config,
    color: NoteColor,
    binding: Binding,
    sheet: &cairo::Path,
    rule_layout: Option<(f64, f64, f64)>,
) {
    let loose = binding != Binding::Spiral;
    let _ = cr.save();
    cr.new_path();
    cr.append_path(sheet);
    cr.clip();
    // Keep the Ruled red margin left of text padding (and clear of spiral holes).
    let margin_x = if loose { 18. } else { 22. };
    canvas(cr, config.paper, w, h, margin_x, rule_layout);
    // Folded color corner with a fine crease so White stays visible.
    let (r, g, b) = palette(color);
    cr.set_source_rgb(
        f64::from(r) / 255.,
        f64::from(g) / 255.,
        f64::from(b) / 255.,
    );
    cr.move_to(w - 18., 0.);
    cr.line_to(w, 18.);
    cr.line_to(w, 0.);
    cr.close_path();
    let _ = cr.fill();
    cr.set_source_rgba(42. / 255., 36. / 255., 32. / 255., 0.22);
    cr.set_line_width(0.75);
    cr.move_to(w - 18., 0.);
    cr.line_to(w, 18.);
    let _ = cr.stroke();
    let _ = cr.restore();
    if loose {
        fastener(cr, w, h, binding);
        return;
    }
    // Compact steel spiral on All Notes preview and Settings sample.
    let _ = cr.save();
    cr.set_line_cap(cairo::LineCap::Round);
    let max_y = (h - 12.).floor() as i32;
    for y in (20..max_y).step_by(24) {
        let y = f64::from(y);
        cr.set_source_rgba(58. / 255., 44. / 255., 30. / 255., 0.20);
        cr.arc(10., y, 2.6, 0., std::f64::consts::TAU);
        let _ = cr.fill();
        cr.move_to(10., y);
        cr.curve_to(3., y - 4., -4., y - 5., -4., y);
        cr.curve_to(-4., y + 3., 0., y + 5., 3., y + 5.);
        cr.set_source_rgb(107. / 255., 102. / 255., 96. / 255.);
        cr.set_line_width(1.35);
        let _ = cr.stroke_preserve();
        cr.set_source_rgba(1., 253. / 255., 246. / 255., 0.6);
        cr.set_line_width(0.4);
        let _ = cr.stroke();
    }
    let _ = cr.restore();
}

/// Looseleaf-derived sticky and ink accents mapped onto existing saved NoteColor IDs.
pub fn palette(color: NoteColor) -> (u8, u8, u8) {
    match color {
        NoteColor::Yellow => (247, 227, 138),
        NoteColor::Blue => (188, 216, 240),
        NoteColor::Green => (207, 230, 168),
        NoteColor::Orange => (247, 192, 142),
        NoteColor::Pink => (246, 184, 176),
        NoteColor::Red => (194, 65, 45),
        NoteColor::Purple => (143, 111, 214),
        NoteColor::Lime => (93, 184, 92),
        NoteColor::Teal => (47, 177, 163),
        NoteColor::Cyan => (74, 168, 232),
        NoteColor::Indigo => (44, 79, 158),
        NoteColor::Magenta => (243, 139, 184),
        NoteColor::Brown => (143, 105, 69),
        NoteColor::Gray => (142, 136, 127),
        NoteColor::Black => (42, 36, 32),
        NoteColor::White => (251, 248, 241),
    }
}

fn canvas(
    cr: &cairo::Context,
    paper: Paper,
    w: f64,
    h: f64,
    margin_x: f64,
    rule_layout: Option<(f64, f64, f64)>,
) {
    let _ = cr.save();
    match paper {
        Paper::Plain => (),
        Paper::Dots => {
            for (want_major, alpha, radius) in [(false, 0.36, 0.75), (true, 0.54, 1.0)] {
                cr.new_path();
                for x in (20..w.ceil() as i32).step_by(20) {
                    for y in (64..h.ceil() as i32).step_by(20) {
                        let major = (x - 20) % 100 == 0 && (y - 64) % 100 == 0;
                        if major == want_major {
                            cr.new_sub_path();
                            cr.arc(
                                f64::from(x),
                                f64::from(y),
                                radius,
                                0.,
                                std::f64::consts::TAU,
                            );
                        }
                    }
                }
                cr.set_source_rgba(116. / 255., 148. / 255., 114. / 255., alpha);
                let _ = cr.fill();
            }
        }
        Paper::Grid | Paper::Ruled => {
            cr.set_line_width(0.65);
            let alpha = if paper == Paper::Grid { 0.42 } else { 0.40 };
            cr.set_source_rgba(143. / 255., 176. / 255., 212. / 255., alpha);
            if let Some((body_y, first_y, pitch)) = rule_layout {
                let mut y = first_y;
                while y < h {
                    let sy = y.floor() + 0.5;
                    cr.move_to(0., sy);
                    cr.line_to(w, sy);
                    y += pitch;
                }
                if paper == Paper::Grid {
                    let top = body_y.max(52.);
                    let mut x = 24.0_f64;
                    while x < w {
                        let sx = x.floor() + 0.5;
                        cr.move_to(sx, top);
                        cr.line_to(sx, h);
                        x += pitch;
                    }
                }
            } else {
                for y in (64..h.ceil() as i32).step_by(24) {
                    let sy = f64::from(y) + 0.5;
                    cr.move_to(0., sy);
                    cr.line_to(w, sy);
                }
                if paper == Paper::Grid {
                    for x in (24..w.ceil() as i32).step_by(24) {
                        let sx = f64::from(x) + 0.5;
                        cr.move_to(sx, 52.);
                        cr.line_to(sx, h);
                    }
                }
            }
            let _ = cr.stroke();
            if paper == Paper::Ruled {
                cr.set_source_rgba(0.85, 0.45, 0.40, 0.42);
                cr.move_to(margin_x, 0.);
                cr.line_to(margin_x, h);
                let _ = cr.stroke();
            }
        }
    }
    let _ = cr.restore();
}

/// Decorative Notebook-only fasteners positioned clear of titles, drag handles, and connectors.
fn fastener(cr: &cairo::Context, w: f64, h: f64, binding: Binding) {
    let _ = cr.save();
    cr.set_line_cap(cairo::LineCap::Round);
    match binding {
        Binding::Tape { bottom } => {
            let top = if bottom { h - 6.5 } else { -5. };
            cr.translate(w / 2. - 27., top);
            cr.rotate(-0.03);
            cr.move_to(0., 0.);
            cr.line_to(54., 0.);
            for y in 0..=6 {
                cr.line_to(54. - if y % 2 == 0 { 0. } else { 1.4 }, f64::from(y * 2));
            }
            cr.line_to(0., 12.);
            for y in (0..=6).rev() {
                cr.line_to(if y % 2 == 0 { 0. } else { 1.4 }, f64::from(y * 2));
            }
            cr.close_path();
            cr.set_source_rgba(0.87, 0.81, 0.64, 0.68);
            let _ = cr.fill_preserve();
            cr.clip();
            cr.set_source_rgba(1., 0.99, 0.95, 0.28);
            cr.set_line_width(0.5);
            for y in (2..12).step_by(3) {
                cr.move_to(0., f64::from(y));
                cr.line_to(54., f64::from(y));
            }
            let _ = cr.stroke();
        }
        Binding::Clip => {
            // Compact steel clip along the top-left paper edge, clear of the
            // title row below and the centered drag handle to the right.
            cr.translate(22., -5.5);
            cr.rotate(-0.05);
            cr.move_to(0., 5.5);
            cr.line_to(0., 15.5);
            cr.curve_to(0., 19.5, 7., 19.5, 7., 15.5);
            cr.line_to(7., 2.5);
            cr.curve_to(7., -0.8, 1.5, -0.8, 1.5, 2.5);
            cr.line_to(1.5, 13.5);
            cr.curve_to(1.5, 16.0, 5.5, 16.0, 5.5, 13.5);
            cr.line_to(5.5, 6.5);
            cr.set_source_rgb(0.54, 0.52, 0.50);
            cr.set_line_width(1.5);
            let _ = cr.stroke_preserve();
            cr.set_source_rgba(1., 0.99, 0.96, 0.85);
            cr.set_line_width(0.45);
            let _ = cr.stroke();
        }
        Binding::Spiral => (),
    }
    let _ = cr.restore();
}
