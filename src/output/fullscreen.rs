//! Selects the native winit window and makes it fullscreen on the Titan output.

use slint::winit_030::winit;
use slint::winit_030::winit::window::Fullscreen;

use crate::error::Result;

/// Makes `window` fullscreen on the `connector` monitor.
///
/// If the compositor does not expose that monitor, an error is returned instead
/// of falling back to the primary screen.
pub fn fullscreen_on(window: &winit::window::Window, connector: &str) -> Result<()> {
    let monitors: Vec<_> = window.available_monitors().collect();
    let names: Vec<String> = monitors.iter().filter_map(|m| m.name()).collect();

    let target = monitors
        .iter()
        .find(|m| m.name().as_deref() == Some(connector))
        .or_else(|| {
            // The Titan's physical size is 720x1280; if the user rotated the
            // monitor in GNOME, winit reports it as 1280x720.
            monitors.iter().find(|m| {
                let size = m.size();
                (size.width == 720 && size.height == 1280)
                    || (size.width == 1280 && size.height == 720)
            })
        });

    match target {
        Some(monitor) => {
            window.set_fullscreen(Some(Fullscreen::Borderless(Some(monitor.clone()))));
            Ok(())
        }
        None => Err(crate::error::AppError::MonitorUnavailable(
            connector.to_string(),
            names.join(", "),
        )),
    }
}

/// Checks that the window is actually fullscreen on `connector`.
///
/// Needed because on Wayland the `set_fullscreen` request can be issued before
/// the window is mapped; the compositor then places it on the active output and
/// ignores the requested one.
pub fn is_fullscreen_on(window: &winit::window::Window, connector: &str) -> bool {
    if window.fullscreen().is_none() {
        return false;
    }
    window
        .current_monitor()
        .and_then(|m| m.name())
        .is_some_and(|name| name == connector)
}
