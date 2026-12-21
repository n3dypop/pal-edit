//! A horizontal slider for a whole number: press or drag on the rail, or,
//! with the focus on it, Left and Right step by one, Page Up and Page Down
//! by ten, Home and End go to the ends. Up and Down keep moving the focus.
//! It reads as a slider with its value, minimum and maximum.
use super::*;
use std::rc::Rc;
use std::sync::Mutex;

/// What a slider sets, given the new value.
pub(super) type SliderSet = Rc<dyn Fn(&mut Editor, i32)>;

impl Editor {
    /// `label` names the value for screen readers, `value` is drawn as the
    /// filled part of the rail in `ink`. `marks` are values drawn as ticks.
    #[track_caller]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn slider(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: i32,
        range: std::ops::RangeInclusive<i32>,
        ink: u32,
        enabled: bool,
        cx: &mut Context<Self>,
        set: SliderSet,
    ) -> Stateful<Div> {
        let t = self.colors;
        let (min, max) = (*range.start(), (*range.end()).max(*range.start() + 1));
        let value = value.clamp(min, max);
        let span = (max - min) as f32;
        let spot: Arc<Mutex<Option<Bounds<Pixels>>>> = Default::default();
        let at = {
            let spot = spot.clone();
            move |x: Pixels| -> Option<i32> {
                let b = (*spot.lock().ok()?)?;
                let k = ((x - b.origin.x) / b.size.width).clamp(0., 1.);
                Some(min + (k * span).round() as i32)
            }
        };
        let id = id.into();
        let site = std::panic::Location::caller();
        let el = div().id(id.clone());
        let el = if enabled {
            keys_ui::focusable(el, site, &id, cx)
        } else {
            el
        };
        let paint = {
            let spot = spot.clone();
            move |b: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
                *spot.lock().unwrap() = Some(b);
                let mid = b.origin.y + b.size.height / 2.;
                let x = b.origin.x + b.size.width * ((value - min) as f32 / span);
                let rail = |x0: Pixels, x1: Pixels, color: u32| {
                    fill(
                        Bounds::new(point(x0, mid - px(2.5)), size(x1 - x0, px(5.))),
                        rgb(color),
                    )
                    .corner_radii(px(2.5))
                };
                window.paint_quad(rail(b.origin.x, b.origin.x + b.size.width, t.line));
                if value > min {
                    window.paint_quad(rail(b.origin.x, x.max(b.origin.x + px(5.)), ink));
                }
                if enabled {
                    window.paint_quad(
                        fill(
                            Bounds::new(point(x - px(7.), mid - px(7.)), size(px(14.), px(14.))),
                            rgb(t.surface),
                        )
                        .corner_radii(px(7.))
                        .border_widths(px(2.5))
                        .border_color(rgb(ink)),
                    );
                }
            }
        };
        let mut el = el
            .role(Role::Slider)
            .aria_label(tr(label.into()))
            .aria_numeric_value(f64::from(value))
            .aria_min_numeric_value(f64::from(min))
            .aria_max_numeric_value(f64::from(max))
            .aria_numeric_value_step(1.)
            .h(px(22.))
            .min_w(px(40.))
            .rounded(px(6.))
            .child(canvas(|_, _, _| {}, paint).size_full());
        if !enabled {
            return el.cursor_not_allowed();
        }
        let down = {
            let (set, at) = (set.clone(), at.clone());
            cx.listener(move |e: &mut Editor, ev: &MouseDownEvent, _, cx| {
                if let Some(v) = at(ev.position.x).filter(|_| !e.busy) {
                    set(e, v);
                    cx.notify();
                }
            })
        };
        let drag = {
            let set = set.clone();
            cx.listener(move |e: &mut Editor, ev: &MouseMoveEvent, _, cx| {
                if ev.dragging()
                    && !e.busy
                    && let Some(v) = at(ev.position.x).filter(|v| *v != value)
                {
                    set(e, v);
                    cx.notify();
                }
            })
        };
        let key = cx.listener(move |e: &mut Editor, k: &KeyDownEvent, _, cx| {
            let m = k.keystroke.modifiers;
            if e.busy || m.control || m.alt || m.platform || m.shift {
                return;
            }
            let next = match k.keystroke.key.as_str() {
                "left" => value - 1,
                "right" => value + 1,
                "pageup" => value + 10,
                "pagedown" => value - 10,
                "home" => min,
                "end" => max,
                _ => return,
            }
            .clamp(min, max);
            cx.stop_propagation();
            if next != value {
                set(e, next);
                cx.notify();
            }
        });
        el = el
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, down)
            .on_mouse_move(drag)
            .on_key_down(key);
        el
    }
}
