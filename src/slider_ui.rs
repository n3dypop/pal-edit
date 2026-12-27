//! A horizontal slider for a whole number: press or drag on the rail, or,
//! with the focus on it, Left and Right step by one, Page Up and Page Down
//! by ten, Home and End go to the ends. Up and Down keep moving the focus.
//! It reads as a slider with its value, minimum and maximum.
use super::*;
use std::rc::Rc;
use std::sync::Mutex;

/// What a slider sets, given the new value.
pub(super) type SliderSet = Rc<dyn Fn(&mut Editor, i32)>;

pub(crate) struct SliderDrag {
    at: Rc<dyn Fn(Pixels) -> Option<i32>>,
    set: SliderSet,
    last: i32,
    id: ElementId,
    initial: i32,
    page: u64,
    target: Option<PalTarget>,
}

impl SliderDrag {
    pub(super) fn current(&self, e: &Editor) -> bool {
        !e.busy
            && self.page == e.view_key()
            && self.target.as_ref().is_none_or(|t| {
                e.data
                    .as_ref()
                    .is_some_and(|s| t.current(s, e.mode) && s.selection() == Some(t.id))
            })
    }
    fn finish(self, e: &mut Editor) {
        if self.target.is_some() && self.last != self.initial && self.current(e) {
            (self.set)(e, self.last);
        }
    }
}

impl Editor {
    pub(super) fn slider_preview(&self, id: impl Into<ElementId>) -> Option<i32> {
        let id = id.into();
        self.interaction
            .slider
            .as_ref()
            .filter(|d| d.id == id && d.current(self))
            .map(|d| d.last)
    }
}

// Keep following the original rail across renders and outside its bounds.
// Crossing any other slider cannot start or retarget a drag.
pub(super) fn capture(cx: &mut Context<Editor>) -> impl IntoElement {
    let cancel = cx.listener(|e: &mut Editor, _: &MouseDownEvent, _, cx| {
        if e.interaction.slider.take().is_some() {
            cx.notify();
        }
    });
    let release = cx.listener(|e: &mut Editor, ev: &MouseUpEvent, _, cx| {
        if ev.button == MouseButton::Left
            && let Some(mut drag) = e.interaction.slider.take()
        {
            if let Some(v) = (drag.at)(ev.position.x) {
                drag.last = v;
            }
            drag.finish(e);
            cx.notify();
        }
    });
    let update = cx.listener(|e: &mut Editor, ev: &MouseMoveEvent, _, cx| {
        let Some(drag) = e.interaction.slider.as_ref() else {
            return;
        };
        if !drag.current(e) || ev.pressed_button != Some(MouseButton::Left) {
            e.interaction.slider = None;
            cx.notify();
            return;
        }
        if let Some(drag) = &mut e.interaction.slider {
            if let Some(value) = (drag.at)(ev.position.x).filter(|v| *v != drag.last) {
                drag.last = value;
                // The guide is a calculator. Only save edits need a commit boundary.
                if drag.target.is_none() {
                    drag.set.clone()(e, value);
                }
                cx.notify();
            }
            cx.stop_propagation();
        }
    });
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, w, cx| {
                if phase.capture() {
                    cancel(ev, w, cx);
                }
            });
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, w, cx| {
                if phase.capture() {
                    update(ev, w, cx);
                }
            });
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, w, cx| {
                if phase.capture() {
                    release(ev, w, cx);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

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
        self.scaled_slider(id, label, value, range, ink, enabled, 1., cx, set)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn scaled_slider(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: i32,
        range: std::ops::RangeInclusive<i32>,
        ink: u32,
        enabled: bool,
        unit: f64,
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
        let dragging = self.slider_preview(id.clone()).is_some();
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
                    if dragging {
                        window.paint_drop_shadows(
                            Bounds::new(point(x - px(7.), mid - px(7.)), size(px(14.), px(14.))),
                            Corners::all(px(7.)),
                            &lighting::mono_halo(t.surface > 0x808080, 0.32),
                        );
                    }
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
            .aria_numeric_value(f64::from(value) * unit)
            .aria_min_numeric_value(f64::from(min) * unit)
            .aria_max_numeric_value(f64::from(max) * unit)
            .aria_numeric_value_step(unit)
            .h(px(24.))
            .min_w(px(40.))
            .rounded(px(6.))
            .child(canvas(|_, _, _| {}, paint).size_full());
        if !enabled {
            return el.cursor_not_allowed();
        }
        let down = {
            let id = id.clone();
            let (set, at) = (set.clone(), at.clone());
            cx.listener(move |e: &mut Editor, ev: &MouseDownEvent, _, cx| {
                if let Some(v) = at(ev.position.x).filter(|_| !e.busy) {
                    let target = if matches!(e.panel, Panel::Dex(_) | Panel::Create(_)) {
                        None
                    } else {
                        let Some(s) = e.data.as_ref() else { return };
                        let Some(i) = s.selection() else { return };
                        Some(PalTarget::new(s, i, e.mode))
                    };
                    if target.is_none() {
                        set(e, v);
                    }
                    e.interaction.slider = Some(SliderDrag {
                        target,
                        id: id.clone(),
                        initial: value,
                        page: e.view_key(),
                        at: Rc::new(at.clone()),
                        set: set.clone(),
                        last: v,
                    });
                    cx.notify();
                }
            })
        };
        let key = cx.listener(move |e: &mut Editor, k: &KeyDownEvent, _, cx| {
            let m = k.keystroke.modifiers;
            if e.busy || m.control || m.alt || m.platform {
                return;
            }
            let next = match k.keystroke.key.as_str() {
                "left" => value.saturating_sub(if m.shift { 10 } else { 1 }),
                "right" => value.saturating_add(if m.shift { 10 } else { 1 }),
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
            .on_key_down(key);
        el
    }
}
