use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, path::PathBuf, sync::Mutex};
use tauri::{
    AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewWindow, Window,
};

#[derive(Default)]
pub struct WindowBounds(Mutex<HashMap<String, Bounds>>);

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Bounds {
    x: Option<i32>,
    y: Option<i32>,
    width: u32,
    height: u32,
    #[serde(default)]
    maximized: bool,
}

impl Bounds {
    fn update(&mut self, current: Self) {
        if current.maximized {
            self.maximized = true;
        } else {
            *self = current;
        }
    }
}

fn bounds_path(app: &AppHandle, label: &str) -> Option<PathBuf> {
    Some(app.path().app_config_dir().ok()?.join(if label == "main" {
        "window-main.json".to_owned()
    } else {
        format!("{label}.json")
    }))
}

fn read_bounds(window: &Window) -> Option<Bounds> {
    let size = window.inner_size().ok()?;
    if window.is_minimized().unwrap_or(false) || size.width == 0 || size.height == 0 {
        return None;
    }
    let position = window.outer_position().ok();
    Some(Bounds {
        x: position.map(|pos| pos.x),
        y: position.map(|pos| pos.y),
        width: size.width,
        height: size.height,
        maximized: false,
    })
}

pub fn save(app: &AppHandle, label: &str) -> Option<()> {
    let path = bounds_path(app, label)?;
    let bounds = app
        .state::<WindowBounds>()
        .0
        .lock()
        .ok()?
        .get(label)
        .copied()?;
    fs::create_dir_all(path.parent()?).ok()?;
    crate::data_dir::atomic(&path, &serde_json::to_vec(&bounds).ok()?).ok()?;
    Some(())
}

pub fn remember(window: &Window) {
    let Some(mut bounds) = read_bounds(window) else {
        return;
    };
    if window.label() == "main" {
        // Windows reports the first Moved/Resized of a maximize before is_maximized turns true; a window that
        // covers its monitor's work area counts as maximized too, so its normal geometry is kept.
        bounds.maximized =
            window.is_maximized().unwrap_or(false) || covers_work_area(window, &bounds);
    }
    if let Ok(mut last) = window.state::<WindowBounds>().0.lock() {
        let entry = last.entry(window.label().to_owned()).or_insert(bounds);
        entry.update(bounds);
    }
}

fn covers_work_area(window: &Window, bounds: &Bounds) -> bool {
    let (Some(x), Some(y), Ok(outer)) = (bounds.x, bounds.y, window.outer_size()) else {
        return false;
    };
    let Ok(Some(monitor)) = window.current_monitor() else {
        return false;
    };
    let area = monitor.work_area();
    covers(
        x,
        y,
        outer.width,
        outer.height,
        area.position.x,
        area.position.y,
        area.size.width,
        area.size.height,
    )
}

/// True when the outer window rectangle reaches every edge of the work area (maximized frames may overhang).
#[allow(clippy::too_many_arguments)]
fn covers(
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    area_x: i32,
    area_y: i32,
    area_width: u32,
    area_height: u32,
) -> bool {
    area_width > 0
        && area_height > 0
        && x <= area_x
        && y <= area_y
        && i64::from(x) + i64::from(width) >= i64::from(area_x) + i64::from(area_width)
        && i64::from(y) + i64::from(height) >= i64::from(area_y) + i64::from(area_height)
}

pub fn show_main(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("main") {
        let restored = restore(&window);
        // Seed the normal geometry even if maximizing produces the first resize.
        let normal = restored.or_else(|| {
            let size = window.inner_size().ok()?;
            let position = window.outer_position().ok();
            Some(Bounds {
                x: position.map(|p| p.x),
                y: position.map(|p| p.y),
                width: size.width,
                height: size.height,
                maximized: false,
            })
        });
        if let Some(bounds) = normal
            && let Ok(mut last) = app.state::<WindowBounds>().0.lock()
        {
            last.insert("main".into(), bounds);
        }
        window.show()?;
        if restored.is_some_and(|b| b.maximized) {
            let _ = window.maximize();
        }
    }
    Ok(())
}

pub fn restore_tool(window: &WebviewWindow) {
    restore(window);
}

fn restore(window: &WebviewWindow) -> Option<Bounds> {
    let path = bounds_path(window.app_handle(), window.label())?;
    let bounds: Bounds = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let monitors = window.available_monitors().ok()?;
    let monitor = monitors
        .iter()
        .find(|monitor| {
            let area = monitor.work_area();
            let (Some(x), Some(y)) = (bounds.x, bounds.y) else {
                return false;
            };
            let x = i64::from(x) + i64::from(bounds.width) / 2 - i64::from(area.position.x);
            let y = i64::from(y) + i64::from(bounds.height) / 2 - i64::from(area.position.y);
            (0..i64::from(area.size.width)).contains(&x)
                && (0..i64::from(area.size.height)).contains(&y)
        })
        .cloned()
        .or_else(|| window.primary_monitor().ok().flatten())
        .or_else(|| monitors.into_iter().next())?;
    let area = monitor.work_area();
    let inner = window.inner_size().ok()?;
    let outer = window.outer_size().ok()?;
    let frame_width = outer.width.saturating_sub(inner.width);
    let frame_height = outer.height.saturating_sub(inner.height);
    let (origin, available) = if area.size.width == 0 || area.size.height == 0 {
        (monitor.position(), monitor.size())
    } else {
        (&area.position, &area.size)
    };
    let (min_width, min_height) = if window.label() == "main" {
        (800., 500.)
    } else {
        (640., 480.)
    };
    let scale = monitor.scale_factor();
    let (x, width, min_width) = fit_axis(
        bounds.x,
        bounds.width,
        origin.x,
        available.width,
        frame_width,
        min_width * scale,
    );
    let (y, height, min_height) = fit_axis(
        bounds.y,
        bounds.height,
        origin.y,
        available.height,
        frame_height,
        min_height * scale,
    );
    if let (Some(x), Some(y)) = (x, y) {
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }
    // Logical, so the minimum stays the same on a monitor with another scale factor.
    let _ = window.set_min_size(Some(LogicalSize::new(
        f64::from(min_width) / scale,
        f64::from(min_height) / scale,
    )));
    let _ = window.set_size(PhysicalSize::new(width, height));
    Some(Bounds {
        x,
        y,
        width,
        height,
        ..bounds
    })
}

fn fit_axis(
    position: Option<i32>,
    size: u32,
    origin: i32,
    available: u32,
    frame: u32,
    minimum: f64,
) -> (Option<i32>, u32, u32) {
    let max = available.saturating_sub(frame).max(1);
    let min = (minimum.round() as u32).clamp(1, max);
    let size = size.clamp(min, max);
    let spare = available.saturating_sub(size.saturating_add(frame));
    let position = position.map(|pos| {
        i64::from(pos).clamp(i64::from(origin), i64::from(origin) + i64::from(spare)) as i32
    });
    (position, size, min)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_covering_the_work_area_counts_as_maximized() {
        // Maximized on Windows: the frame overhangs the work area by a few pixels.
        assert!(covers(-9, -9, 3858, 2089, 0, 0, 3840, 2071));
        assert!(covers(2551, -9, 2578, 1408, 2560, 0, 2560, 1390));
        assert!(!covers(2575, 399, 1016, 1329, 2560, 0, 2560, 1390));
        assert!(!covers(0, 0, 3840, 2071, 0, 0, 0, 0));
    }
    #[test]
    fn old_tool_bounds_are_normal() {
        let bounds: Bounds =
            serde_json::from_str(r#"{"x":-20,"y":0,"width":900,"height":600}"#).unwrap();
        assert!(!bounds.maximized);
    }

    #[test]
    fn maximizing_preserves_normal_geometry_until_restored() {
        let mut saved = Bounds {
            x: Some(50),
            y: Some(80),
            width: 900,
            height: 600,
            maximized: false,
        };
        saved.update(Bounds {
            x: Some(0),
            y: Some(0),
            width: 1920,
            height: 1080,
            maximized: true,
        });
        assert!(saved.maximized);
        assert_eq!(
            (saved.x, saved.y, saved.width, saved.height),
            (Some(50), Some(80), 900, 600)
        );
        saved.update(Bounds {
            width: 1100,
            maximized: false,
            ..saved
        });
        assert!(!saved.maximized);
        assert_eq!(saved.width, 1100);
    }

    #[test]
    fn fits_frame_and_minimum_in_work_area() {
        assert_eq!(
            fit_axis(Some(3000), 400, -1920, 1920, 16, 1200.),
            (Some(-1216), 1200, 1200)
        );
        assert_eq!(
            fit_axis(Some(-2000), 1600, 20, 700, 10, 800.),
            (Some(20), 690, 690)
        );
        assert_eq!(fit_axis(None, 900, 0, 1920, 0, 640.), (None, 900, 640));
    }
}
