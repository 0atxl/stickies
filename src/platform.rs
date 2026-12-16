//! Desktop-specific notification and fullscreen state.

#[cfg(target_os = "linux")]
use gtk::{gio, glib, prelude::*};
#[cfg(target_os = "linux")]
use serde::Deserialize;
#[cfg(target_os = "linux")]
use std::{cell::RefCell, path::PathBuf, rc::Rc};

#[cfg(target_os = "linux")]
#[derive(Deserialize)]
struct NotificationSettings {
    dnd: bool,
}

pub struct DndWatch {
    #[cfg(target_os = "linux")]
    _monitors: Rc<RefCell<Vec<(PathBuf, gio::FileMonitor)>>>,
    #[cfg(target_os = "windows")]
    source: Option<gtk::glib::SourceId>,
}

#[cfg(target_os = "linux")]
impl Drop for DndWatch {
    fn drop(&mut self) {
        self._monitors.borrow_mut().clear();
    }
}

#[cfg(target_os = "windows")]
impl Drop for DndWatch {
    fn drop(&mut self) {
        if let Some(source) = self.source.take() {
            source.remove();
        }
    }
}

#[cfg(target_os = "linux")]
pub fn watch_do_not_disturb(on_change: impl Fn(bool) + 'static) -> Option<DndWatch> {
    std::env::var_os("OMARCHY_PATH")?;
    let state = glib::home_dir().join(".local/state/omarchy");
    let notifications = state.join("notifications");
    // Current Omarchy writes quiet.json even with a custom XDG_STATE_HOME.
    // Older versions keep DND in notifications.json at the top level. Either
    // layout can appear after startup, so resolve the file on every read.
    let read: Rc<dyn Fn() -> bool> = {
        let (state, notifications) = (state.clone(), notifications.clone());
        Rc::new(move || {
            let path = if notifications.is_dir() {
                notifications.join("quiet.json")
            } else {
                state.join("notifications.json")
            };
            std::fs::read_to_string(path)
                .ok()
                .and_then(|text| serde_json::from_str::<NotificationSettings>(&text).ok())
                .is_some_and(|settings| settings.dnd)
        })
    };
    on_change(read());
    let on_change: Rc<dyn Fn(bool)> = Rc::new(on_change);
    let monitors = Rc::new(RefCell::new(Vec::new()));
    // The state directory and its notifications subdirectory may not exist
    // yet. Watch every existing level. The state directory's parent is watched
    // only while the state directory is missing.
    let chain = [state.parent()?.to_path_buf(), state, notifications];
    let directories = if chain[1].is_dir() {
        &chain[1..]
    } else {
        &chain[..]
    };
    watch_dnd_chain(directories, &monitors, &on_change, &read);
    if monitors.borrow().is_empty() {
        return None;
    }
    Some(DndWatch {
        _monitors: monitors,
    })
}

// A directory monitor reports only its own entries, so each monitor adds the
// next directory once that directory appears.
#[cfg(target_os = "linux")]
fn watch_dnd_chain(
    directories: &[PathBuf],
    monitors: &Rc<RefCell<Vec<(PathBuf, gio::FileMonitor)>>>,
    on_change: &Rc<dyn Fn(bool)>,
    read: &Rc<dyn Fn() -> bool>,
) {
    for directory in directories {
        let watched = monitors.borrow().iter().any(|(path, _)| path == directory);
        if watched || !directory.is_dir() {
            continue;
        }
        let Ok(monitor) = gio::File::for_path(directory).monitor_directory(
            gio::FileMonitorFlags::WATCH_MOVES,
            None::<&gio::Cancellable>,
        ) else {
            continue;
        };
        let (directories, handler_monitors, on_change, read) = (
            directories.to_vec(),
            monitors.clone(),
            on_change.clone(),
            read.clone(),
        );
        monitor.connect_changed(move |_, file, other, _| {
            let relevant = |file: &gio::File| {
                file.basename().is_some_and(|name| {
                    matches!(
                        name.to_str(),
                        Some("quiet.json" | "notifications.json" | "notifications" | "omarchy")
                    )
                })
            };
            if relevant(file) || other.is_some_and(relevant) {
                watch_dnd_chain(&directories, &handler_monitors, &on_change, &read);
                on_change(read());
            }
        });
        monitors.borrow_mut().push((directory.clone(), monitor));
    }
}

#[cfg(target_os = "windows")]
pub fn watch_do_not_disturb(on_change: impl Fn(bool) + 'static) -> Option<DndWatch> {
    use std::{cell::Cell, time::Duration};
    use windows_sys::Win32::UI::Shell::{
        QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
        SHQueryUserNotificationState,
    };

    // A failed query has no state to report, so callers keep the last known one.
    let query = || -> Option<(bool, bool)> {
        let mut state: i32 = 0;
        if unsafe { SHQueryUserNotificationState(&mut state) } != 0 {
            return None;
        }
        // Presentation mode is explicit. Quiet time is a first-login/upgrade
        // period, not the Windows DND switch, which this API does not expose.
        let dnd = state == QUNS_PRESENTATION_MODE;
        let fullscreen = matches!(
            state,
            QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE
        );
        Some((dnd, fullscreen))
    };

    // Nothing is known before the first successful query.
    let (initial_dnd, initial_fs) = query().unwrap_or((false, false));
    crate::edge_surface::set_fullscreen_busy(initial_fs);
    on_change(initial_dnd);

    let last_dnd = Cell::new(initial_dnd);
    let last_fs = Cell::new(initial_fs);
    let source = gtk::glib::timeout_add_local(Duration::from_secs(2), move || {
        let Some((dnd, fullscreen)) = query() else {
            return gtk::glib::ControlFlow::Continue;
        };
        if last_fs.replace(fullscreen) != fullscreen {
            crate::edge_surface::set_fullscreen_busy(fullscreen);
        }
        if last_dnd.replace(dnd) != dnd {
            on_change(dnd);
        }
        gtk::glib::ControlFlow::Continue
    });

    Some(DndWatch {
        source: Some(source),
    })
}
