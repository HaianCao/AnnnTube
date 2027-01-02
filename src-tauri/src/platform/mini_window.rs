//! The mini window: the app's own window made small and kept above the others,
//! so a video goes on while another app is used. Leaving it puts the window
//! back as it was.

use std::sync::Mutex;
use tauri::{LogicalSize, Manager, PhysicalPosition, PhysicalSize, Window};

/// Length of the picture's shorter side when the window opens: about the
/// smallest at which its controls still fit. It can be resized from there.
const SHORT_SIDE: f64 = 180.0;
const MIN_SIZE: LogicalSize<f64> = LogicalSize::new(150.0, 110.0);
/// Space left to the edges of the screen.
const MARGIN: f64 = 16.0;

/// The window before it was made small.
struct Before {
    maximized: bool,
    size: PhysicalSize<u32>,
    position: PhysicalPosition<i32>,
}

#[derive(Default)]
struct Mini {
    before: Option<Before>,
    /// Whether the picture in it is wider than tall.
    wide: bool,
    /// The size the user left it at, for wide and for tall pictures.
    wide_size: Option<PhysicalSize<u32>>,
    tall_size: Option<PhysicalSize<u32>>,
    /// Its bottom right corner when last left.
    corner: Option<PhysicalPosition<i32>>,
    /// What was asked for while it was minimized, when Windows gives it no
    /// other size: done once it is back.
    waiting: Option<Option<f64>>,
}

static MINI: Mutex<Mini> = Mutex::new(Mini {
    before: None,
    wide: true,
    wide_size: None,
    tall_size: None,
    corner: None,
    waiting: None,
});

/// The first size for a picture of this width to height, in logical pixels.
fn first_size(aspect: f64) -> LogicalSize<f64> {
    let a = if aspect.is_finite() {
        aspect
    } else {
        16.0 / 9.0
    }
    .clamp(0.5, 2.4);
    if a >= 1.0 {
        LogicalSize::new((SHORT_SIDE * a).round(), SHORT_SIDE)
    } else {
        LogicalSize::new(SHORT_SIDE, (SHORT_SIDE / a).round())
    }
}

/// Where a window of `size` goes so that its bottom right corner is at `corner`,
/// moved as needed to stay on the screen area at `origin` of size `area`.
fn place(
    size: PhysicalSize<u32>,
    corner: PhysicalPosition<i32>,
    origin: PhysicalPosition<i32>,
    area: PhysicalSize<u32>,
) -> PhysicalPosition<i32> {
    let fit = |corner: i32, len: u32, start: i32, room: u32| {
        let last = start + room as i32 - len as i32;
        (corner - len as i32).min(last).max(start)
    };
    PhysicalPosition::new(
        fit(corner.x, size.width, origin.x, area.width),
        fit(corner.y, size.height, origin.y, area.height),
    )
}

/// The normal window's smallest size, from the app's configuration.
fn normal_min_size(window: &Window) -> Option<LogicalSize<f64>> {
    let windows = &window.config().app.windows;
    let own = windows.iter().find(|w| w.label == window.label())?;
    Some(LogicalSize::new(own.min_width?, own.min_height?))
}

impl Mini {
    /// Notes the size and the corner the user gave it.
    fn remember(&mut self, window: &Window) -> tauri::Result<()> {
        let (size, at) = (window.inner_size()?, window.outer_position()?);
        if self.wide {
            self.wide_size = Some(size);
        } else {
            self.tall_size = Some(size);
        }
        self.corner = Some(PhysicalPosition::new(
            at.x + size.width as i32,
            at.y + size.height as i32,
        ));
        Ok(())
    }

    fn enter(&mut self, window: &Window, aspect: f64) -> tauri::Result<()> {
        if self.before.is_some() {
            self.remember(window)?;
        } else {
            let maximized = window.is_maximized()?;
            if maximized {
                window.unmaximize()?;
            }
            self.before = Some(Before {
                maximized,
                size: window.inner_size()?,
                position: window.outer_position()?,
            });
        }
        self.wide = aspect >= 1.0;
        let scale = window.scale_factor()?;
        let kept = if self.wide {
            self.wide_size
        } else {
            self.tall_size
        };
        let size = kept.unwrap_or_else(|| first_size(aspect).to_physical(scale));
        window.set_min_size(Some(MIN_SIZE))?;
        window.set_size(size)?;
        if let Some(screen) = window.current_monitor()? {
            let area = screen.work_area();
            let margin = (MARGIN * scale) as i32;
            let corner = self.corner.unwrap_or(PhysicalPosition::new(
                area.position.x + area.size.width as i32 - margin,
                area.position.y + area.size.height as i32 - margin,
            ));
            window.set_position(place(size, corner, area.position, area.size))?;
        }
        window.set_always_on_top(true)?;
        // Linux and macOS: on every virtual desktop too.
        let _ = window.set_visible_on_all_workspaces(true);
        Ok(())
    }

    fn change(&mut self, window: &Window, aspect: Option<f64>) -> tauri::Result<()> {
        // Minimized, it has the size and the place of a title bar off the screen.
        if window.is_minimized()? {
            self.waiting = Some(aspect);
            return Ok(());
        }
        self.waiting = None;
        match aspect {
            // Never left half way: small, but not on top or without a way back.
            Some(a) => self.enter(window, a).inspect_err(|_| {
                let _ = self.leave(window);
            }),
            None => self.leave(window),
        }
    }

    fn leave(&mut self, window: &Window) -> tauri::Result<()> {
        let Some(before) = self.before.take() else {
            return Ok(());
        };
        // Dragged to the top of the screen it may have become maximized.
        if window.is_maximized()? {
            window.unmaximize()?;
        }
        self.remember(window)?;
        window.set_always_on_top(false)?;
        let _ = window.set_visible_on_all_workspaces(false);
        window.set_min_size(normal_min_size(window))?;
        // First back on its own screen: going to one of another scale resizes it.
        window.set_position(before.position)?;
        window.set_size(before.size)?;
        if before.maximized {
            window.maximize()?;
        }
        Ok(())
    }
}

/// Makes the window small and keeps it on top, for a picture of this `aspect`
/// (width by height), or puts it back when there is none.
#[tauri::command]
pub fn set_mini_window(window: Window, aspect: Option<f64>) -> Result<(), String> {
    let mut mini = MINI.lock().unwrap_or_else(|e| e.into_inner());
    mini.change(&window, aspect).map_err(|e| e.to_string())
}

/// Does what was asked for while the window was minimized, now that it may be
/// back. Changing the window leads here again: then there is nothing to do.
pub fn on_window_shown(window: &Window) {
    let Ok(mut mini) = MINI.try_lock() else {
        return;
    };
    if let Some(aspect) = mini.waiting {
        if let Err(e) = mini.change(window, aspect) {
            eprintln!("[mini window] {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_small_in_the_pictures_shape() {
        assert_eq!(first_size(16.0 / 9.0), LogicalSize::new(320.0, 180.0));
        assert_eq!(first_size(9.0 / 16.0), LogicalSize::new(180.0, 320.0));
        assert_eq!(first_size(1.0), LogicalSize::new(180.0, 180.0));
        // Odd shapes stay usable.
        assert_eq!(first_size(10.0).width, 432.0);
        assert_eq!(first_size(f64::NAN), LogicalSize::new(320.0, 180.0));
    }

    #[test]
    fn stays_on_the_screen() {
        let (origin, area) = (
            PhysicalPosition::new(1920, 0),
            PhysicalSize::new(1920, 1040),
        );
        let size = PhysicalSize::new(320, 180);
        let at = |x, y| place(size, PhysicalPosition::new(x, y), origin, area);
        assert_eq!(at(3824, 1024), PhysicalPosition::new(3504, 844));
        // Its corner was on a screen that is gone.
        assert_eq!(at(9000, 9000), PhysicalPosition::new(3520, 860));
        assert_eq!(at(100, 100), PhysicalPosition::new(1920, 0));
    }
}
