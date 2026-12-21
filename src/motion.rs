//! Motion tokens shared by the interface. Keyboard actions and changes made
//! many times a day never animate; these are for occasional moments, and
//! only while the 演出の動き preference lets things move.
use std::time::Duration;

/// A small element appearing: a chip, a preview of what will be made.
pub(super) const ENTER: Duration = Duration::from_millis(180);
/// How far an entering element rises into place, in pixels.
pub(super) const RISE: f32 = 4.;

/// A view taking another's place: a screen, a tab, a page of the grid.
pub(crate) const SHIFT: Duration = Duration::from_millis(220);

/// The entrance of whatever a part of the screen shows now. Each frame tells
/// it what is shown (`see`); when that changes, the new view comes in, from
/// the side it lies on or rising from below, and fades up from faint.
#[derive(Clone, Copy, Default)]
pub(crate) struct Transition {
    key: Option<u64>,
    at: Option<std::time::Instant>,
    dir: f32,
}

impl Transition {
    /// Notes the view shown under `key`. A new one enters from `dir`: −1
    /// from the left, 1 from the right, 0 rising from below.
    pub(crate) fn see(&mut self, key: u64, dir: f32) {
        if self.key.is_some_and(|k| k != key) {
            self.at = Some(std::time::Instant::now());
            self.dir = dir;
        }
        self.key = Some(key);
    }

    /// How far the entrance has come, 0 to 1; 1 once settled, or at once
    /// when things may not move.
    pub(crate) fn progress(&self, moving: bool) -> f32 {
        match self.at {
            Some(at) if moving => (at.elapsed().as_secs_f32() / SHIFT.as_secs_f32()).min(1.),
            _ => 1.,
        }
    }

    /// `view` placed where its entrance has come to.
    pub(crate) fn enter(&self, view: gpui::Div, moving: bool) -> gpui::Div {
        use gpui::{Styled, px};
        let p = self.progress(moving);
        if p >= 1. {
            return view;
        }
        let e = ease_out(p);
        let (dx, dy) = if self.dir == 0. {
            (0., 10. * (1. - e))
        } else {
            (32. * self.dir * (1. - e), 0.)
        };
        view.relative()
            .left(px(dx))
            .top(px(dy))
            .opacity(0.2 + 0.8 * e)
    }
}

/// Entrances and exits: cubic-bezier(0.23, 1, 0.32, 1). Fast at first,
/// settling softly; never ease-in for interface motion.
pub(super) fn ease_out(t: f32) -> f32 {
    bezier(0.23, 1., 0.32, 1., t)
}

/// Movement on screen: cubic-bezier(0.77, 0, 0.175, 1).
#[allow(dead_code)]
pub(super) fn ease_in_out(t: f32) -> f32 {
    bezier(0.77, 0., 0.175, 1., t)
}

/// The CSS cubic-bezier timing function through (x1, y1) and (x2, y2).
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let curve = |a: f32, b: f32, s: f32| {
        let u = 1. - s;
        3. * u * u * s * a + 3. * u * s * s * b + s * s * s
    };
    let slope = |a: f32, b: f32, s: f32| {
        let u = 1. - s;
        3. * u * u * a + 6. * u * s * (b - a) + 3. * s * s * (1. - b)
    };
    // Newton's method on x(s) = t, falling back to bisection.
    let mut s = t;
    for _ in 0..6 {
        let dx = slope(x1, x2, s);
        if dx.abs() < 1e-5 {
            break;
        }
        s = (s - (curve(x1, x2, s) - t) / dx).clamp(0., 1.);
    }
    if (curve(x1, x2, s) - t).abs() > 1e-4 {
        let (mut lo, mut hi) = (0f32, 1f32);
        for _ in 0..24 {
            s = (lo + hi) / 2.;
            if curve(x1, x2, s) < t {
                lo = s;
            } else {
                hi = s;
            }
        }
    }
    curve(y1, y2, s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_start_and_end_in_place() {
        for f in [ease_out, ease_in_out] {
            assert!(f(0.).abs() < 1e-3);
            assert!((f(1.) - 1.).abs() < 1e-3);
        }
        // Values of the same curves solved independently by bisection.
        assert!((ease_out(0.3) - 0.8430).abs() < 1e-3);
        assert!((ease_in_out(0.5) - 0.5960).abs() < 1e-3);
    }
}
