//! The window's size and place, kept in the settings (`window=`) when it
//! closes and used at the next start. A window that would open off every
//! screen, or settings that cannot be read, fall back to the default size
//! in the middle of the main screen.
use super::preferences::{Placement, Preferences};
use gpui::{App, Bounds, Pixels, WindowBounds, point, px, size};

/// The smallest window the editor allows, as in `WindowOptions`.
pub const MIN: (f32, f32) = (1000., 600.);
/// The size of a first start.
pub const DEFAULT: (f32, f32) = (1200., 790.);

/// The bounds kept at the last close, if they still fit on a screen.
pub fn restore(cx: &App) -> Option<WindowBounds> {
    let p = Preferences::load().ok()?.window?;
    let (x, y, w, h) = (p.x as f32, p.y as f32, p.width as f32, p.height as f32);
    if !(MIN.0..=20_000.).contains(&w) || !(MIN.1..=20_000.).contains(&h) {
        return None;
    }
    // At least the left part of the title bar must be on a screen to grab.
    let grab = Bounds::new(point(px(x), px(y)), size(px(w.min(200.)), px(40.)));
    let seen = cx.displays().iter().any(|d| {
        let s = d.bounds().intersect(&grab);
        s.size.width >= px(100.) && s.size.height >= px(20.)
    });
    if !seen {
        return None;
    }
    let bounds = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
    Some(if p.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    })
}

/// The window's restored size and place, with whether it is maximized; a
/// full screen window keeps its size before full screen.
pub fn of(bounds: WindowBounds) -> Option<Placement> {
    let (b, maximized) = match bounds {
        WindowBounds::Windowed(b) | WindowBounds::Fullscreen(b) => (b, false),
        WindowBounds::Maximized(b) => (b, true),
    };
    let n = |v: Pixels| f32::from(v).round() as i32;
    let place = Placement {
        x: n(b.origin.x),
        y: n(b.origin.y),
        width: n(b.size.width),
        height: n(b.size.height),
        maximized,
    };
    (place.width as f32 >= MIN.0 && place.height as f32 >= MIN.1).then_some(place)
}

/// Writes the place into the settings, the rest as saved. Settings that
/// cannot be read are left alone.
pub fn keep(place: Placement) {
    if let Ok(mut prefs) = Preferences::load()
        && prefs.window != Some(place)
    {
        prefs.window = Some(place);
        let _ = prefs.save();
    }
}
