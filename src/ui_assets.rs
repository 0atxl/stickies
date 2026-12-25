use gtk::{gio, glib, pango::prelude::FontMapExt, prelude::*};
use std::{cell::RefCell, collections::HashMap, path::Path};

thread_local! {
    static ICON_MASKS: RefCell<HashMap<(String, i32), gtk::cairo::ImageSurface>> =
        RefCell::new(HashMap::new());
}

#[cfg(target_os = "linux")]
#[link(name = "fontconfig")]
unsafe extern "C" {
    fn FcConfigGetCurrent() -> *mut std::ffi::c_void;
    fn FcConfigAppFontAddFile(config: *mut std::ffi::c_void, file: *const u8) -> i32;
}

fn register_font_path(path: &Path, name: &str) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "windows")]
    let gdi_ok = {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Graphics::Gdi::{AddFontResourceExW, FR_PRIVATE};
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe { AddFontResourceExW(wide.as_ptr(), FR_PRIVATE, std::ptr::null()) > 0 }
    };

    let pango_ok = pangocairo::FontMap::default().add_font_file(path).is_ok();

    #[cfg(target_os = "linux")]
    {
        let c_path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())?;
        let fc_ok =
            unsafe { FcConfigAppFontAddFile(FcConfigGetCurrent(), c_path.as_ptr().cast()) } != 0;
        if !pango_ok && !fc_ok {
            return Err(format!("could not register font {name}").into());
        }
    }

    #[cfg(target_os = "windows")]
    {
        if !pango_ok && !gdi_ok {
            return Err(format!("could not register font {name}").into());
        }
    }

    Ok(())
}

pub fn register() -> Result<(), Box<dyn std::error::Error>> {
    gio::resources_register_include!("stickies.gresource")?;
    #[cfg(target_os = "windows")]
    {
        let executable = std::env::current_exe()?;
        let icons = executable
            .parent()
            .and_then(Path::parent)
            .map(|root| root.join("share/stickies-icons.gresource"));
        // Cargo/MSYS2 development builds continue using their installed theme.
        if let Some(icons) = icons.filter(|path| path.exists()) {
            let resource = gio::Resource::load(icons)?;
            gio::resources_register(&resource);
            if let Some(display) = gtk::gdk::Display::default() {
                gtk::IconTheme::for_display(&display)
                    .add_resource_path("/dev/stickies/Stickies/native-icons");
            }
        }
    }
    let cache = glib::user_cache_dir().join("stickies").join("fonts");
    for name in [
        "Virgil.ttf",
        "Inter.ttf",
        "JetBrainsMono.ttf",
        "Kalam-Regular.ttf",
        "Kalam-Bold.ttf",
        "KevinSans-Regular.ttf",
        "KevinSans-Bold.ttf",
    ] {
        let register_font = || -> Result<(), Box<dyn std::error::Error>> {
            std::fs::create_dir_all(&cache)?;
            let bytes = gio::resources_lookup_data(
                &format!("/dev/stickies/Stickies/fonts/{name}"),
                gio::ResourceLookupFlags::NONE,
            )?;
            let path = cache.join(name);
            if std::fs::read(&path).ok().as_deref() != Some(bytes.as_ref()) {
                std::fs::write(&path, &bytes)?;
            }
            register_font_path(&path, name)
        };
        if let Err(error) = register_font() {
            eprintln!("Warning: could not load bundled font {name}: {error}");
        }
    }
    Ok(())
}

pub fn note_error_toast(error: &str) -> adw::Toast {
    // The overlay measures height before it clamps the toast to the note width.
    let label = gtk::Label::builder()
        .label(error)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .max_width_chars(19)
        .xalign(0.0)
        .build();
    label.add_css_class("heading");
    adw::Toast::builder()
        .title(error)
        .use_markup(false)
        .custom_title(&label)
        .build()
}

pub fn icon(name: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::new();
    button.set_child(Some(&image(name)));
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button.set_valign(gtk::Align::Center);
    button.add_css_class("icon-control");
    button
}

pub fn edge_icon(name: &str, label: &str) -> gtk::Button {
    let image = gtk::DrawingArea::new();
    let size = crate::edge_surface::scale_px(14);
    image.set_content_width(size);
    image.set_content_height(size);
    image.set_valign(gtk::Align::Center);
    image.set_halign(gtk::Align::Center);
    image.set_widget_name(&format!("stickies-edge-{name}"));
    let asset = match name {
        "plus" => "new",
        "grid" => "notes",
        _ => "search",
    };
    set_icon(
        &image,
        &format!("/dev/stickies/Stickies/icons/edge/{asset}.svg"),
    );
    let button = gtk::Button::new();
    button.set_child(Some(&image));
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button.set_valign(gtk::Align::Center);
    button
}

pub fn image(name: &str) -> gtk::DrawingArea {
    sized_image(name, 16)
}

pub fn sized_image(name: &str, logical_px: i32) -> gtk::DrawingArea {
    let image = gtk::DrawingArea::new();
    let size = crate::edge_surface::scale_px(logical_px);
    image.set_content_width(size);
    image.set_content_height(size);
    image.set_valign(gtk::Align::Center);
    image.set_halign(gtk::Align::Center);
    image.set_widget_name(&format!("stickies-icon-{name}"));
    set_icon(
        &image,
        &format!("/dev/stickies/Stickies/icons/stickies-{name}-symbolic.svg"),
    );
    image
}

// None when Cairo rejects the buffer; the caller then skips drawing that icon.
fn icon_mask(path: &str, px: i32) -> Option<gtk::cairo::ImageSurface> {
    let px = px.max(1);
    ICON_MASKS.with(|masks| {
        let key = (path.to_owned(), px);
        if let Some(mask) = masks.borrow().get(&key).cloned() {
            return Some(mask);
        }
        let stride = match gtk::cairo::Format::A8.stride_for_width(px as u32) {
            Ok(stride) => stride as usize,
            Err(error) => {
                eprintln!("Warning: could not size the mask for icon {path}: {error}");
                return None;
            }
        };
        let pixbuf = match gtk::gdk_pixbuf::Pixbuf::from_resource_at_scale(path, px, px, true) {
            Ok(pixbuf) => pixbuf,
            Err(error) => {
                eprintln!("Warning: could not load icon {path}: {error}");
                let mask = match gtk::cairo::ImageSurface::create_for_data(
                    vec![0u8; stride * px as usize],
                    gtk::cairo::Format::A8,
                    px,
                    px,
                    stride as i32,
                ) {
                    Ok(mask) => mask,
                    Err(error) => {
                        eprintln!("Warning: could not create the mask for {path}: {error}");
                        return None;
                    }
                };
                masks.borrow_mut().insert(key, mask.clone());
                return Some(mask);
            }
        };
        let bytes = pixbuf.read_pixel_bytes();
        let size = px as usize;
        let width = (pixbuf.width().max(0) as usize).min(size);
        let height = (pixbuf.height().max(0) as usize).min(size);
        let channels = pixbuf.n_channels().max(0) as usize;
        let rowstride = pixbuf.rowstride().max(0) as usize;
        let ox = (size - width) / 2;
        let oy = (size - height) / 2;
        let mut alpha = vec![0u8; stride * size];
        for y in 0..height {
            for x in 0..width {
                let value = if channels >= 4 {
                    bytes
                        .get(y * rowstride + x * channels + 3)
                        .copied()
                        .unwrap_or(0)
                } else {
                    255
                };
                alpha[(oy + y) * stride + (ox + x)] = value;
            }
        }
        let mask = match gtk::cairo::ImageSurface::create_for_data(
            alpha,
            gtk::cairo::Format::A8,
            px,
            px,
            stride as i32,
        ) {
            Ok(mask) => mask,
            Err(error) => {
                eprintln!("Warning: could not create the mask for {path}: {error}");
                return None;
            }
        };
        masks.borrow_mut().insert(key, mask.clone());
        Some(mask)
    })
}

// Preserve the supplied SVG strokes, using their alpha as a mask for the CSS color.
fn set_icon(image: &gtk::DrawingArea, path: &str) {
    let path = path.to_owned();
    image.set_draw_func(move |widget, cr, width, height| {
        let color = widget.color();
        cr.set_source_rgba(
            color.red().into(),
            color.green().into(),
            color.blue().into(),
            color.alpha().into(),
        );
        let side = width.min(height).max(1);
        let matrix = cr.matrix();
        let ctm_scale = matrix
            .xx()
            .hypot(matrix.yx())
            .max(matrix.xy().hypot(matrix.yy()));
        let scale = ctm_scale.max(f64::from(widget.scale_factor())).max(1.0);
        let px = (f64::from(side) * scale).round().max(1.) as i32;
        let Some(mask) = icon_mask(&path, px) else {
            return;
        };
        let side_f = f64::from(side);
        let px_f = f64::from(px);
        cr.translate(
            (f64::from(width) - side_f) / 2.,
            (f64::from(height) - side_f) / 2.,
        );
        cr.scale(side_f / px_f, side_f / px_f);
        let _ = cr.mask_surface(&mask, 0., 0.);
    });
}

fn in_notebook(widget: &gtk::Widget) -> bool {
    std::iter::successors(Some(widget.clone()), |w| w.parent())
        .any(|w| w.has_css_class("notebook") || w.has_css_class("edge-notebook"))
}

fn has_resource(path: &str) -> bool {
    gio::resources_get_info(path, gio::ResourceLookupFlags::NONE).is_ok()
}

pub fn refresh_icons(widget: &gtk::Widget, playful: bool, filled_pins: bool) {
    let notebook = in_notebook(widget);
    refresh_icons_inner(widget, playful, notebook, filled_pins);
}

fn refresh_icons_inner(widget: &gtk::Widget, playful: bool, notebook: bool, filled_pins: bool) {
    if let Ok(image) = widget.clone().downcast::<gtk::DrawingArea>() {
        if let Some(name) = image.widget_name().strip_prefix("stickies-edge-") {
            let state = if notebook {
                "notebook-edge"
            } else {
                "standard-edge"
            };
            if !image.has_css_class(state) {
                let candidate = format!("/dev/stickies/Stickies/notebook/icon-{name}.svg");
                let path = if notebook && has_resource(&candidate) {
                    candidate
                } else {
                    let asset = match name {
                        "plus" => "new",
                        "grid" => "notes",
                        _ => "search",
                    };
                    format!("/dev/stickies/Stickies/icons/edge/{asset}.svg")
                };
                set_icon(&image, &path);
                for class in ["notebook-edge", "standard-edge"] {
                    image.remove_css_class(class);
                }
                image.add_css_class(state);
            }
        } else if let Some(name) = image.widget_name().strip_prefix("stickies-icon-") {
            let filled = filled_pins
                && name == "pin"
                && image
                    .parent()
                    .and_downcast::<gtk::ToggleButton>()
                    .is_some_and(|b| b.is_active());
            let state = if notebook {
                if filled {
                    "notebook-filled"
                } else {
                    "notebook-icon"
                }
            } else if playful {
                if filled {
                    "playful-filled"
                } else {
                    "playful-outline"
                }
            } else if filled {
                "standard-filled"
            } else {
                "standard-icon"
            };
            if !image.has_css_class(state) {
                let notebook_asset = if name == "pin" && filled {
                    "pin-filled"
                } else {
                    name
                };
                let notebook_path =
                    format!("/dev/stickies/Stickies/notebook/icon-{notebook_asset}.svg");
                let playful_asset = match name {
                    "plus" => "plus-new-note",
                    "settings" => "settings-gear",
                    "popout" => "pop-out-window",
                    "more" => "more-dots",
                    "pin" if filled => "pin-filled",
                    other => other,
                };
                let path = if notebook && has_resource(&notebook_path) {
                    notebook_path
                } else if playful
                    && !matches!(
                        name,
                        "copy"
                            | "delete"
                            | "bullets"
                            | "numbering"
                            | "restore"
                            | "highlight"
                            | "circle"
                            | "unlock"
                    )
                {
                    format!("/dev/stickies/Stickies/icons/playful/{playful_asset}.svg")
                } else if filled {
                    "/dev/stickies/Stickies/icons/stickies-pin-filled-symbolic.svg".to_string()
                } else {
                    format!("/dev/stickies/Stickies/icons/stickies-{name}-symbolic.svg")
                };
                set_icon(&image, &path);
                for class in [
                    "notebook-icon",
                    "notebook-filled",
                    "playful-filled",
                    "playful-outline",
                    "standard-icon",
                    "standard-filled",
                ] {
                    image.remove_css_class(class);
                }
                image.add_css_class(state);
            }
        }
    }
    let mut child = widget.first_child();
    while let Some(w) = child {
        refresh_icons_inner(&w, playful, notebook, filled_pins);
        child = w.next_sibling();
    }
}
