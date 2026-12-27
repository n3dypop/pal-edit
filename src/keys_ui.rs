//! Keyboard operation. Every clickable control is a tab stop whose own
//! frame is drawn stronger while the keyboard moves focus, Enter and Space press it, and the
//! scroll area holding the focused control follows it into view.
//!
//! The arrow keys move to the nearest control in their direction within the
//! same area (a scroll area, or everything outside one), Home and End to the
//! area's first and last control, and F6 and Shift+F6 to the next and
//! previous area.
//!
//! Controls are built by free functions without the window, so their focus
//! handles live here, keyed by call site and element id, and are dropped
//! once a frame no longer draws them.
use super::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::Location;

thread_local! {
    static CENTER: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
    static JUMP: Cell<Option<(Bounds<Pixels>,bool)>> = const { Cell::new(None) };
    static WAS_CARD: Cell<Option<bool>> = const { Cell::new(None) };
    static EDGE: Cell<Option<(Bounds<Pixels>,bool)>> = const { Cell::new(None) };
    static VIRTUAL: RefCell<Vec<ScrollHandle>> = const { RefCell::new(Vec::new()) };
    static FRAME: Cell<u64> = const { Cell::new(0) };
    static FOCUS_POWER: Cell<f32> = const {Cell::new(0.)};
    static RING: Cell<u32> = const { Cell::new(0xededed) };
    static FOCUSED: RefCell<Option<FocusHandle>> = const { RefCell::new(None) };
    static HANDLES: RefCell<HashMap<u64, (FocusHandle, u64)>> = RefCell::new(HashMap::new());
    static SCROLLS: RefCell<HashMap<u64, (ScrollHandle, u64)>> = RefCell::new(HashMap::new());
    static DRAWN: RefCell<Vec<ScrollHandle>> = const { RefCell::new(Vec::new()) };
    static CARDS: RefCell<HashMap<u64, (usize, Option<roster_ui::Side>)>> = RefCell::new(HashMap::new());
    static POPUP_CONTROLS: RefCell<Option<Vec<FocusHandle>>> = const { RefCell::new(None) };
    static POPUP_BUTTONS: RefCell<HashMap<PopupKind, u64>> = RefCell::new(HashMap::new());
    static BUILT_KEY: Cell<u64> = const { Cell::new(0) };
    static TARGET: Cell<Option<(u64, Bounds<Pixels>)>> = const { Cell::new(None) };
    static PLACES: RefCell<Vec<(u64, Bounds<Pixels>)>> = const { RefCell::new(Vec::new()) };
    static REGIONS: RefCell<Vec<Bounds<Pixels>>> = const { RefCell::new(Vec::new()) };
    static FOLLOWED: Cell<u64> = const { Cell::new(0) };
    /// Where the focused control was last drawn, kept after it goes away.
    static LAST_AT: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
    /// How many times the focused control has been built this frame, so a
    /// row can tell whether one of its own buttons holds focus.
    static BUILT: Cell<u64> = const { Cell::new(0) };
    /// Whether the last input was a key, and since when focus has been on
    /// the control it is on.
    static KEYBOARD: Cell<bool> = const { Cell::new(false) };
    static SINCE: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
    /// A scroll bar being dragged: its area, where the press began, the
    /// offset then, and content pixels per pointer pixel.
    static GRAB: RefCell<Option<(ScrollHandle, Pixels, Pixels, f32)>> = const { RefCell::new(None) };
}

/// The width kept free for the bar at the right of every scroll area.
pub(super) const GUTTER: f32 = 10.;

/// Every scroll area drawn this frame gets a thin bar at its right edge,
/// sized to the share of the content in view: it shows how far the list
/// goes and can be dragged. Painted over the areas, under the opening
/// screen; the wheel and keys scroll as before.
pub(super) fn scrollbars(t: Palette) -> impl IntoElement {
    bars(t, false)
}

/// A modal owns the scrollbars and keyboard scrolling. Background
/// scrollbars register capture handlers, so occlusion alone is not enough.
pub(super) fn begin_dialog() {
    DRAWN.with_borrow_mut(|d| d.clear());
}

/// Deferred lists are laid out after the regular window canvas, so both
/// focus following and the visible thumb belong in the deferred layer.
pub(super) fn popup_bar(t: Palette) -> impl IntoElement {
    bars(t, true)
}
fn bars(t: Palette, popup: bool) -> impl IntoElement {
    canvas(
        move |_, window, _| {
            if popup {
                follow_focus(window)
            }
        },
        move |bounds, _, window, _| {
            let grabbed = GRAB.with_borrow(|g| g.as_ref().map(|(h, ..)| h.clone()));
            for h in DRAWN.with_borrow(|d| d.clone()) {
                let b = h.bounds();
                if popup && !bounds.contains(&b.center()) {
                    continue;
                }
                let max = h.max_offset().y;
                if max <= px(1.) || b.size.height <= px(40.) {
                    continue;
                }
                let view = b.size.height;
                let thumb = (view * (f32::from(view) / f32::from(view + max)))
                    .max(px(28.))
                    .min(view);
                let travel = (view - thumb).max(px(1.));
                let at = (-h.offset().y).clamp(px(0.), max);
                let y = b.origin.y + travel * (f32::from(at) / f32::from(max));
                let active = grabbed.as_ref().is_some_and(|g| g.bounds() == b);
                let width = if active { px(6.) } else { px(4.) };
                let rect = Bounds::new(
                    point(b.origin.x + b.size.width - width - px(2.), y + px(2.)),
                    size(width, thumb - px(4.)),
                );
                let mut color: Hsla = rgb(if active { t.dim } else { t.border_hover }).into();
                color.a = if active { 0.9 } else { 0.7 };
                window.paint_quad(fill(rect, color).corner_radii(px(3.)));
                if popup {
                    continue;
                }
                let strip = Bounds::new(
                    point(b.origin.x + b.size.width - px(10.), b.origin.y),
                    size(px(10.), view),
                );
                let ratio = f32::from(max) / f32::from(travel);
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if !phase.capture()
                        || e.button != MouseButton::Left
                        || !strip.contains(&e.position)
                    {
                        return;
                    }
                    // A press off the bar jumps there first, then drags.
                    let mut start = -h.offset().y;
                    if !(rect.origin.y..rect.origin.y + rect.size.height).contains(&e.position.y) {
                        start =
                            ((e.position.y - b.origin.y - thumb / 2.) * ratio).clamp(px(0.), max);
                        h.set_offset(point(h.offset().x, -start));
                    }
                    GRAB.set(Some((h.clone(), e.position.y, start, ratio)));
                    cx.stop_propagation();
                    window.refresh();
                });
            }
            if popup {
                return;
            }
            window.on_mouse_event(|e: &MouseMoveEvent, phase, window, cx| {
                if !phase.capture() {
                    return;
                }
                let Some((h, from, start, ratio)) = GRAB.with_borrow(|g| g.clone()) else {
                    return;
                };
                if e.pressed_button != Some(MouseButton::Left) {
                    GRAB.set(None);
                    window.refresh();
                    return;
                }
                let max = h.max_offset().y;
                let next = (start + (e.position.y - from) * ratio).clamp(px(0.), max);
                h.set_offset(point(h.offset().x, -next));
                cx.stop_propagation();
                window.refresh();
            });
            window.on_mouse_event(|_: &MouseUpEvent, phase, window, _| {
                if phase.capture() && GRAB.with_borrow(|g| g.is_some()) {
                    GRAB.set(None);
                    window.refresh();
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

fn key(site: &'static Location<'static>, id: &impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    (site.file(), site.line(), site.column()).hash(&mut h);
    id.hash(&mut h);
    h.finish()
}

/// A slot of `map` for this frame. A key already taken this frame (the same
/// control drawn twice) gets the next free variant, so the order decides.
fn claim<T: Clone>(
    map: &RefCell<HashMap<u64, (T, u64)>>,
    mut k: u64,
    make: impl FnOnce() -> T,
) -> (u64, T) {
    let frame = FRAME.get();
    let mut map = map.borrow_mut();
    while map.get(&k).is_some_and(|(_, f)| *f == frame) {
        k = k.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(1);
    }
    let entry = map.entry(k).or_insert_with(|| (make(), frame));
    entry.1 = frame;
    (k, entry.0.clone())
}

/// Called before drawing a frame.
pub(super) fn begin(window: &Window, cx: &App, t: Palette) {
    // The next layout supplies the edge row of a virtual list. Keep
    // the old focus alive until the new controls have been registered.
    CENTER.set(None);
    EDGE.set(JUMP.take());
    let frame = FRAME.get() + 1;
    FRAME.set(frame);
    RING.set(t.fg);
    let now = window.focused(cx);
    if FOCUSED.with_borrow(|f| *f != now) || SINCE.get().is_none() {
        SINCE.set(Some(std::time::Instant::now()));
    }
    KEYBOARD.set(window.last_input_was_keyboard());
    FOCUSED.replace(now);
    DRAWN.with_borrow_mut(|d| d.clear());
    VIRTUAL.with_borrow_mut(|d| d.clear());
    PLACES.with_borrow_mut(|d| d.clear());
    POPUP_BUTTONS.with_borrow_mut(|m| m.clear());
    REGIONS.with_borrow_mut(|d| d.clear());
    TARGET.set(None);
    CARDS.with_borrow_mut(|cards| cards.clear());
    HANDLES.with(|m| m.borrow_mut().retain(|_, (_, f)| *f + 1 >= frame));
    SCROLLS.with(|m| m.borrow_mut().retain(|_, (_, f)| *f + 1 >= frame));
}

/// Makes `el` a tab stop pressed by Enter and Space, its frame drawn
/// stronger while it has keyboard focus.
pub(super) fn focusable(
    el: Stateful<Div>,
    site: &'static Location<'static>,
    id: &impl Hash,
    cx: &mut App,
) -> Stateful<Div> {
    let (k, handle) = HANDLES.with(|m| {
        claim(m, key(site, id), || {
            cx.focus_handle().tab_stop(true).tab_index(0)
        })
    });
    BUILT_KEY.set(k);
    record_control(&handle);
    let focused = FOCUSED.with_borrow(|f| f.as_ref() == Some(&handle));
    if focused {
        BUILT.set(BUILT.get() + 1);
    }
    el.track_focus(&handle).focus_visible(ring).child(
        canvas(
            move |bounds, _, _| {
                PLACES.with_borrow_mut(|p| p.push((k, bounds)));
                if focused {
                    TARGET.set(Some((k, bounds)));
                    LAST_AT.set(Some(bounds));
                    WAS_CARD.set(
                        CARDS.with_borrow(|cards| cards.get(&k).map(|(_, side)| side.is_none())),
                    );
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0(),
    )
}

/// A mark to pass to `keyboard_focus_since` after building some controls.
pub(super) fn focus_mark() -> u64 {
    BUILT.get()
}

/// Since when focus has been where it is, if a control built after `mark`
/// holds it and the last input was a key: then a card shown on hover is
/// shown for it too.
pub(super) fn keyboard_focus_since(mark: u64) -> Option<std::time::Instant> {
    (KEYBOARD.get() && BUILT.get() > mark)
        .then(|| SINCE.get())
        .flatten()
}

/// Called immediately after building a card's own tab stop.
pub(super) fn record_card(id: usize, side: Option<roster_ui::Side>) {
    CARDS.with_borrow_mut(|cards| cards.insert(BUILT_KEY.get(), (id, side)));
}

/// Read the current focus handle at key-down. Focus can move without a
/// rebuild. Never fall back to a stale rectangle or a non-card control.
pub(super) fn focused_card(
    focus: &FocusHandle,
) -> Option<(usize, Option<roster_ui::Side>, Bounds<Pixels>)> {
    let key = HANDLES.with_borrow(|handles| {
        handles
            .iter()
            .find(|(_, (h, _))| h == focus)
            .map(|(k, _)| *k)
    })?;
    let (id, side) = CARDS.with_borrow(|cards| cards.get(&key).copied())?;
    let bounds =
        PLACES.with_borrow(|places| places.iter().find(|(k, _)| *k == key).map(|(_, b)| *b))?;
    Some((id, side, bounds))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Left,
    Right,
    Up,
    Down,
    First,
    Last,
    NextArea,
    PrevArea,
}

/// An area of the window: its content (scrolled out of view included) and
/// the part shown, from a scroll area or a `region`, as drawn last frame.
#[derive(Clone)]
struct Area {
    content: Bounds<Pixels>,
    shown: Bounds<Pixels>,
    scroll: Option<ScrollHandle>,
}

fn areas() -> Vec<Area> {
    let mut out: Vec<Area> = DRAWN.with_borrow(|d| {
        d.iter()
            .map(|h| {
                let (b, off, max) = (h.bounds(), h.offset(), h.max_offset());
                let content = Bounds::new(
                    point(b.left() + off.x, b.top() + off.y),
                    size(b.size.width + max.x, b.size.height + max.y),
                );
                Area {
                    content,
                    shown: b,
                    scroll: Some(h.clone()),
                }
            })
            .collect()
    });
    out.extend(REGIONS.with_borrow(|r| {
        r.iter()
            .map(|b| Area {
                content: *b,
                shown: *b,
                scroll: None,
            })
            .collect::<Vec<_>>()
    }));
    out
}

/// The innermost area whose content holds `r`.
fn area_of(r: &Bounds<Pixels>, areas: &[Area]) -> Option<usize> {
    let mut best: Option<(f32, usize)> = None;
    for (i, a) in areas.iter().enumerate() {
        let c = a.content;
        let inside = r.left() >= c.left() - px(1.)
            && r.right() <= c.right() + px(1.)
            && r.top() >= c.top() - px(1.)
            && r.bottom() <= c.bottom() + px(1.);
        let size = f32::from(c.size.width) * f32::from(c.size.height);
        if inside && best.is_none_or(|(s, _)| size < s) {
            best = Some((size, i));
        }
    }
    best.map(|(_, i)| i)
}

/// The innermost pane that holds the centre of `r`.
fn pane_of(r: &Bounds<Pixels>, panes: &[Bounds<Pixels>]) -> Option<usize> {
    let c = r.center();
    let mut best: Option<(f32, usize)> = None;
    for (i, p) in panes.iter().enumerate() {
        let area = f32::from(p.size.width) * f32::from(p.size.height);
        if p.contains(&c) && best.is_none_or(|(s, _)| area < s) {
            best = Some((area, i));
        }
    }
    best.map(|(_, i)| i)
}

fn reading(a: &Bounds<Pixels>, b: &Bounds<Pixels>) -> std::cmp::Ordering {
    let overlap = a.bottom().min(b.bottom()) - a.top().max(b.top());
    if overlap >= a.size.height.min(b.size.height) * 0.5 {
        return f32::from(a.left()).total_cmp(&f32::from(b.left()));
    }
    by_top(a, b)
}

fn by_top(a: &Bounds<Pixels>, b: &Bounds<Pixels>) -> std::cmp::Ordering {
    let key = |r: &Bounds<Pixels>| (f32::from(r.top()).round(), f32::from(r.left()).round());
    key(a)
        .partial_cmp(&key(b))
        .unwrap_or(std::cmp::Ordering::Equal)
}

/// With no control further up or down, scroll the area holding `focused`
/// by one step instead, so text below the last control can still be read.
pub(super) fn nudge(focused: Option<&FocusHandle>, down: bool) -> bool {
    let Some(f) = focused else { return false };
    let Some(k) = HANDLES.with_borrow(|m| m.iter().find(|(_, (h, _))| h == f).map(|(k, _)| *k))
    else {
        return false;
    };
    let Some(r) = PLACES.with_borrow(|p| p.iter().find(|(p, _)| *p == k).map(|(_, r)| *r)) else {
        return false;
    };
    let scrolls: Vec<Area> = areas().into_iter().filter(|a| a.scroll.is_some()).collect();
    // The list holding the control, or else the largest one in its pane,
    // such as the text under a row of header buttons.
    let panes: Vec<Bounds<Pixels>> = REGIONS.with_borrow(|r| r.clone());
    let pane = pane_of(&r, &panes);
    let size = |b: &Bounds<Pixels>| f32::from(b.size.width) * f32::from(b.size.height);
    let Some(h) = area_of(&r, &scrolls)
        .or_else(|| {
            (0..scrolls.len())
                .filter(|&i| pane_of(&scrolls[i].shown, &panes) == pane)
                .max_by(|&a, &b| size(&scrolls[a].shown).total_cmp(&size(&scrolls[b].shown)))
        })
        .and_then(|i| scrolls[i].scroll.clone())
    else {
        return false;
    };
    let (off, max) = (h.offset(), h.max_offset());
    let y = (off.y + if down { px(-60.) } else { px(60.) })
        .min(px(0.))
        .max(-max.y);
    if y == off.y {
        return false;
    }
    h.set_offset(point(off.x, y));
    true
}

/// Each pane with its first control in view, panes in reading order: top
/// to bottom, left to right. The pane is None for controls outside them.
fn pane_starts() -> Vec<(Option<usize>, Bounds<Pixels>, u64)> {
    let places = PLACES.with_borrow(|p| p.clone());
    let areas = areas();
    let panes: Vec<Bounds<Pixels>> = REGIONS.with_borrow(|r| r.clone());
    // In view: not scrolled out of the pane or of a list inside it.
    let seen = |r: &Bounds<Pixels>| {
        (pane_of(r, &panes).is_some() || panes.is_empty())
            && area_of(r, &areas).is_none_or(|i| areas[i].shown.contains(&r.center()))
    };
    let mut firsts: Vec<(Option<usize>, Bounds<Pixels>, u64)> = Vec::new();
    for (k, r) in places.iter().filter(|(_, r)| seen(r)) {
        let a = pane_of(r, &panes);
        match firsts.iter_mut().find(|(g, _, _)| *g == a) {
            Some(entry) if reading(r, &entry.1).is_lt() => *entry = (a, *r, *k),
            Some(_) => {}
            None => firsts.push((a, *r, *k)),
        }
    }
    // A pane is placed by its corner, unless other panes lie inside it:
    // then by its own first control, which sits beside them.
    let inside = |p: &Bounds<Pixels>, o: &Bounds<Pixels>| {
        p != o
            && p.left() >= o.left()
            && p.top() >= o.top()
            && p.right() <= o.right()
            && p.bottom() <= o.bottom()
    };
    let rect = |g: &Option<usize>, first: &Bounds<Pixels>| match g {
        Some(i) if !panes.iter().any(|p| inside(p, &panes[*i])) => panes[*i],
        _ => *first,
    };
    firsts.sort_by(|a, b| by_top(&rect(&a.0, &a.1), &rect(&b.0, &b.1)));
    firsts
}

/// Where the keyboard focus goes when the focused control is no longer
/// drawn, from the controls of the last frame. After a change of screen it
/// is the first control below the top bar; otherwise the first control of
/// the pane that held the lost one at `was`.
fn landing(was: Option<Bounds<Pixels>>, new_screen: bool) -> Option<FocusHandle> {
    let firsts = pane_starts();
    let panes: Vec<Bounds<Pixels>> = REGIONS.with_borrow(|r| r.clone());
    if new_screen
        && let Some(center) = CENTER.get()
        && let Some((_, _, k)) = firsts.iter().find(|(_, r, _)| center.contains(&r.center()))
    {
        return focus_of(*k);
    }
    if let Some(old) = was.filter(|_| !new_screen) {
        let pane = pane_of(&old, &panes);
        let areas = areas();
        let nearest = PLACES.with_borrow(|places| {
            places
                .iter()
                .filter(|(k, r)| {
                    if let Some(party) = WAS_CARD.get()
                        && CARDS.with_borrow(|cards| cards.values().any(|v| v.1.is_none() == party))
                    {
                        return CARDS.with_borrow(|cards| {
                            cards.get(k).is_some_and(|v| v.1.is_none() == party)
                        });
                    }
                    pane_of(r, &panes) == pane
                        && area_of(r, &areas).is_none_or(|i| areas[i].shown.contains(&r.center()))
                })
                .min_by_key(|(_, r)| {
                    let d = r.center() - old.center();
                    (f32::from(d.x).hypot(f32::from(d.y)) * 10.) as u64
                })
                .map(|(k, _)| *k)
        });
        if let Some(k) = nearest {
            return focus_of(k);
        }
    }
    let same = was.filter(|_| !new_screen).and_then(|r| {
        let pane = pane_of(&r, &panes)?;
        firsts.iter().find(|(g, _, _)| *g == Some(pane))
    });
    let pick = same.or_else(|| firsts.get(1).or(firsts.first()))?;
    HANDLES.with_borrow(|m| m.get(&pick.2).map(|(h, _)| h.clone()))
}

fn focus_of(k: u64) -> Option<FocusHandle> {
    HANDLES.with_borrow(|m| m.get(&k).map(|(h, _)| h.clone()))
}

pub(super) fn mark_trigger(kind: PopupKind) {
    POPUP_BUTTONS.with_borrow_mut(|m| {
        m.insert(kind, BUILT_KEY.get());
    });
}

pub(super) fn trigger(kind: PopupKind) -> Option<(FocusHandle, Bounds<Pixels>)> {
    let k = POPUP_BUTTONS.with_borrow(|m| m.get(&kind).copied())?;
    let bounds = PLACES.with_borrow(|p| p.iter().find(|(key, _)| *key == k).map(|(_, b)| *b))?;
    Some((focus_of(k)?, bounds))
}

pub(crate) fn record_control(handle: &FocusHandle) {
    POPUP_CONTROLS.with_borrow_mut(|list| {
        if let Some(list) = list {
            list.push(handle.clone());
        }
    });
}

pub(super) fn popup_controls<T>(build: impl FnOnce() -> T) -> (T, Vec<FocusHandle>) {
    begin_dialog();
    POPUP_CONTROLS.set(Some(Vec::new()));
    let result = build();
    (result, POPUP_CONTROLS.take().unwrap_or_default())
}

pub(super) fn last_built() -> Option<FocusHandle> {
    focus_of(BUILT_KEY.get())
}

/// Overlay the focus mark after opaque map tiles have been painted.
pub(super) fn above_map(el: Stateful<Div>) -> Stateful<Div> {
    let active = KEYBOARD.get()
        && last_built().is_some_and(|h| FOCUSED.with_borrow(|f| f.as_ref() == Some(&h)));
    el.when(active, |d| {
        let mut d = d;
        for (w, h, color) in [
            (21., 5., 0),
            (5., 21., 0),
            (19., 2., 0xffffff),
            (2., 19., 0xffffff),
        ] {
            d = d.child(
                div()
                    .absolute()
                    .top(relative(0.5))
                    .left(relative(0.5))
                    .ml(px(-w / 2.))
                    .mt(px(-h / 2.))
                    .w(px(w))
                    .h(px(h))
                    .bg(rgb(color)),
            );
        }
        d.child(
            div()
                .absolute()
                .inset_0()
                .border_2()
                .border_color(rgb(RING.get()))
                .child(
                    div()
                        .size_full()
                        .border_1()
                        .border_color(rgb(if RING.get() > 0x808080 { 0 } else { 0xffffff })),
                ),
        )
    })
}

fn edge(places: impl Iterator<Item = (u64, Bounds<Pixels>)>, last: bool) -> Option<u64> {
    // Reduce in layout order. Vertical overlap is not a total ordering.
    places
        .reduce(|a, b| {
            if reading(&a.1, &b.1).is_lt() == last {
                b
            } else {
                a
            }
        })
        .map(|v| v.0)
}

pub(crate) fn first_below(input: Bounds<Pixels>) -> Option<FocusHandle> {
    let areas = areas();
    let found = PLACES.with_borrow(|p| {
        edge(
            p.iter().copied().filter(|(_, r)| {
                r.top() >= input.bottom() - px(1.)
                    && r.right() > input.left()
                    && r.left() < input.right()
                    && area_of(r, &areas).is_none_or(|i| areas[i].shown.contains(&r.center()))
            }),
            false,
        )
    });
    found.and_then(focus_of)
}

fn virtual_edge(f: &FocusHandle, last: bool) -> bool {
    let here = HANDLES.with_borrow(|m| m.iter().find(|(_, (h, _))| h == f).map(|(k, _)| *k));
    let rect = PLACES.with_borrow(|p| p.iter().find(|(k, _)| Some(*k) == here).map(|(_, b)| *b));
    let Some(rect) = rect else { return false };
    VIRTUAL.with_borrow(|lists| {
        lists.iter().any(|h| {
            let b = h.bounds();
            if !b.contains(&rect.center()) || h.max_offset().y <= px(0.) {
                return false;
            }
            h.set_offset(point(
                h.offset().x,
                if last { -h.max_offset().y } else { px(0.) },
            ));
            JUMP.set(Some((b, last)));
            true
        })
    })
}

/// The control to focus for `step` from `focused`, among the controls drawn
/// in the last frame. None leaves the focus where it is.
pub(super) fn step_from(focused: Option<&FocusHandle>, step: Step) -> Option<FocusHandle> {
    let places = PLACES.with_borrow(|p| p.clone());
    let areas = areas();
    let handle = |k: u64| HANDLES.with_borrow(|m| m.get(&k).map(|(h, _)| h.clone()));
    let here = focused.and_then(|f| {
        HANDLES.with_borrow(|m| m.iter().find(|(_, (h, _))| h == f).map(|(k, _)| *k))
    });
    let from = here.and_then(|k| places.iter().find(|(p, _)| *p == k).map(|(_, r)| *r));
    // The marked panes. A control cut off at a pane's edge still belongs
    // to the pane that holds its centre.
    let panes: Vec<Bounds<Pixels>> = REGIONS.with_borrow(|r| r.clone());
    let pane_of = |r: &Bounds<Pixels>| pane_of(r, &panes);
    // In view: not scrolled out of the pane or of a list inside it.
    let seen = |r: &Bounds<Pixels>| {
        (pane_of(r).is_some() || panes.is_empty())
            && area_of(r, &areas).is_none_or(|i| areas[i].shown.contains(&r.center()))
    };
    if matches!(step, Step::NextArea | Step::PrevArea) {
        let firsts = pane_starts();
        if firsts.is_empty() {
            return None;
        }
        let current = from.map(|r| pane_of(&r));
        let n = firsts.len();
        let index = match current.and_then(|c| firsts.iter().position(|(g, _, _)| *g == c)) {
            Some(i) if step == Step::NextArea => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None if step == Step::NextArea => 0,
            None => n - 1,
        };
        return handle(firsts[index].2);
    }
    let (k, from) = (here?, from?);
    let group = area_of(&from, &areas);
    let mut same: Vec<_> = places
        .iter()
        .filter(|(p, r)| *p != k && area_of(r, &areas) == group)
        .copied()
        .collect();
    if matches!(step, Step::First | Step::Last) {
        // The first or last of the same list, within the same pane: a
        // control outside any list is not grouped with the whole window.
        let pane = pane_of(&from);
        if group.is_none_or(|i| areas[i].scroll.is_none()) {
            same.retain(|(_, r)| pane_of(r) == pane);
        }
        same.push((k, from));
        let pick = edge(same.iter().copied(), step == Step::Last)?;
        return (pick != k).then(|| handle(pick)).flatten();
    }
    // The nearest control in the step's direction: first in the same list,
    // then anywhere in view in the same pane, such as from a header row
    // into the list under it.
    let nearest = |candidates: &[(u64, Bounds<Pixels>)]| {
        let c = from.center();
        let mut best: Option<(f32, u64)> = None;
        for (p, r) in candidates {
            let rc = r.center();
            // Distance along the step, the gap across it, and the centre offset.
            let (ahead, along, across, off) = match step {
                Step::Down => (
                    rc.y > c.y + px(1.) && r.top() > from.top() + px(1.),
                    r.top() - from.bottom(),
                    (r.left().max(from.left()) - r.right().min(from.right())),
                    rc.x - c.x,
                ),
                Step::Up => (
                    rc.y < c.y - px(1.) && r.bottom() < from.bottom() - px(1.),
                    from.top() - r.bottom(),
                    (r.left().max(from.left()) - r.right().min(from.right())),
                    rc.x - c.x,
                ),
                Step::Right => (
                    rc.x > c.x + px(1.) && r.left() > from.left() + px(1.),
                    r.left() - from.right(),
                    (r.top().max(from.top()) - r.bottom().min(from.bottom())),
                    rc.y - c.y,
                ),
                _ => (
                    rc.x < c.x - px(1.) && r.right() < from.right() - px(1.),
                    from.left() - r.right(),
                    (r.top().max(from.top()) - r.bottom().min(from.bottom())),
                    rc.y - c.y,
                ),
            };
            if !ahead {
                continue;
            }
            let score = f32::from(along).max(0.)
                + 3. * f32::from(across).max(0.)
                + 0.05 * f32::from(off).abs();
            if best.is_none_or(|(s, _)| score < s) {
                best = Some((score, *p));
            }
        }
        best.map(|(_, p)| p)
    };
    let pane = pane_of(&from);
    let wider: Vec<_> = places
        .iter()
        .filter(|(p, r)| *p != k && pane_of(r) == pane && seen(r))
        .copied()
        .collect();
    handle(nearest(&same).or_else(|| nearest(&wider))?)
}

pub(super) fn set_focus_light(e: &Editor) {
    let phase = if KEYBOARD.get() {
        e.status_phase(SINCE.get(), 0.32)
    } else {
        None
    };
    FOCUS_POWER.set(phase.map_or(0., lighting::flare));
}

/// The control's own frame, stronger: its border turns the text colour and
/// a line of the same colour thickens it inward, following its corners. A
/// control without a border gets that line alone at its edge. Nothing is
/// drawn outside the control, so nothing near it is covered, and the frame
/// is thicker than the single text-coloured border of a selected item.
pub(super) fn ring(s: StyleRefinement) -> StyleRefinement {
    let line = RING.get();
    s.border_color(rgb(line)).shadow(vec![
        lighting::glow(line, 0.22 * FOCUS_POWER.get(), 8., 1.).inset(),
        BoxShadow::new(px(0.), px(0.), rgb(line).into())
            .spread_radius(px(1.5))
            .inset(),
    ])
}

/// For a tab, whose frame is its underline: the underline turns the text
/// colour and doubles in height, and nothing crosses its caption. Set
/// after `act`, in place of `ring`.
pub(super) fn underline(s: StyleRefinement) -> StyleRefinement {
    let line = RING.get();
    s.border_color(rgb(line)).shadow(vec![
        BoxShadow::new(px(0.), px(-4.), rgb(line).into()).inset(),
    ])
}

pub(super) trait Press {
    /// Makes a control with its own click handler reachable by keyboard.
    /// `id` tells apart the controls drawn by one line of code.
    #[track_caller]
    fn press(self, id: impl Hash, cx: &mut App) -> Self;
}
impl Press for Stateful<Div> {
    #[track_caller]
    fn press(self, id: impl Hash, cx: &mut App) -> Self {
        focusable(self, Location::caller(), &id, cx).role(Role::Button)
    }
}

pub(super) trait Checked {
    /// Reads as a check box (or a switch) that is on or off.
    fn checked(self, role: Role, on: bool) -> Self;
}
impl Checked for Stateful<Div> {
    fn checked(self, role: Role, on: bool) -> Self {
        self.role(role)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
    }
}

pub(super) trait Region {
    /// Marks a part of the window, such as a pane or a bar, that the arrow
    /// keys stay inside and F6 moves between.
    fn region(self) -> Self;
    fn center_region(self) -> Self;
}
impl Region for Div {
    fn center_region(self) -> Self {
        self.region().child(
            canvas(|b, _, _| CENTER.set(Some(b)), |_, _, _, _| {})
                .absolute()
                .inset_0(),
        )
    }
    fn region(self) -> Self {
        self.child(
            canvas(
                |bounds, _, _| REGIONS.with_borrow_mut(|r| r.push(bounds)),
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
    }
}

pub(super) trait Follow {
    /// Scrolls vertically and follows the keyboard focus.
    #[track_caller]
    fn scroll_y(self, id: impl Hash) -> Self;
    /// Tracks `handle` and follows the keyboard focus.
    fn follow(self, handle: &ScrollHandle) -> Self;
}
impl Follow for Stateful<Div> {
    #[track_caller]
    fn scroll_y(self, id: impl Hash) -> Self {
        let site = Location::caller();
        let (_, handle) = SCROLLS.with(|m| claim(m, key(site, &id), ScrollHandle::new));
        self.overflow_y_scroll().follow(&handle)
    }
    fn follow(self, handle: &ScrollHandle) -> Self {
        DRAWN.with_borrow_mut(|d| d.push(handle.clone()));
        // The bar is painted at the area's right edge: keep a gutter there
        // so it never covers text, chevrons or controls.
        self.track_scroll(handle).scrollbar_width(px(GUTTER))
    }
}

/// Lets the keys reach the rows of a virtual list: its rows group together,
/// and Up and Down past the drawn rows scroll it.
pub(super) fn follow_list(handle: &UniformListScrollHandle) {
    let base = handle.0.borrow().base_handle.clone();
    VIRTUAL.with_borrow_mut(|d| d.push(base.clone()));
    DRAWN.with_borrow_mut(|d| d.push(base));
}

/// Drawn last: once per keyboard focus change, scrolls the innermost area
/// holding the focused control so the control is fully visible.
pub(super) fn follow_focus(window: &mut Window) {
    if EDGE.get().is_some() {
        window.refresh();
    }
    let Some((k, r)) = TARGET.take() else {
        return;
    };
    if FOLLOWED.replace(k) == k || !window.last_input_was_keyboard() {
        return;
    }
    let mut best: Option<(f32, ScrollHandle)> = None;
    for h in DRAWN.with_borrow(|d| d.clone()) {
        let b = h.bounds();
        let (off, max) = (h.offset(), h.max_offset());
        let top = b.top() + off.y;
        let bottom = top + b.size.height + max.y;
        let inside = r.left() >= b.left() - px(1.)
            && r.right() <= b.right() + px(1.)
            && r.top() >= top - px(1.)
            && r.bottom() <= bottom + px(1.);
        let area = f32::from(b.size.width) * f32::from(b.size.height);
        if inside && best.as_ref().is_none_or(|(a, _)| area < *a) {
            best = Some((area, h));
        }
    }
    let Some((_, h)) = best else {
        return;
    };
    let (b, off, max) = (h.bounds(), h.offset(), h.max_offset());
    let margin = px(12.);
    let y = if r.top() < b.top() {
        off.y + (b.top() - r.top()) + margin
    } else if r.bottom() > b.bottom() {
        off.y - (r.bottom() - b.bottom()) - margin
    } else {
        return;
    };
    h.set_offset(point(off.x, y.min(px(0.)).max(-max.y)));
    window.refresh();
}

impl Editor {
    /// When the focused control goes away (a panel closed or changed), keys
    /// sent to it would reach nothing. Hand the focus back to the window, so
    /// Tab starts again from the top and the roster keys keep working. A
    /// control focused since the last frame gets one frame to appear.
    ///
    /// When the keyboard moved the focus, it lands on a control instead, so
    /// a screen reader names where it is: after a change of screen the first
    /// control below the top bar, otherwise the first of the same pane.
    /// Runs before `begin`, while the last frame's controls are known.
    pub(super) fn keep_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let screen = std::mem::discriminant(&self.panel);
        let changed = self.screen != Some(screen);
        if changed {
            self.screen = Some(screen);
            self.new_screen = true;
            // Creation loads asynchronously. Its launching tab may already
            // have handed focus to a temporary roster control. Keep Escape
            // reachable until the new controls report their positions.
            if matches!(self.panel, Panel::Create(_)) {
                window.focus(&self.grid_focus, cx);
            }
        }
        if let Some((b, last)) = EDGE.take()
            && !changed
        {
            let pick = PLACES.with_borrow(|p| {
                edge(
                    p.iter().copied().filter(|(_, r)| b.contains(&r.center())),
                    last,
                )
            });
            if let Some(h) = pick.and_then(focus_of) {
                window.focus(&h, cx);
                self.last_focus = Some(h);
                self.new_screen = false;
                return;
            }
        }
        let focused = window.focused(cx);
        let gone = focused.as_ref().is_some_and(|f| !f.is_rendered(window));
        if changed && window.last_input_was_keyboard() {
            // Wait until the incoming screen has reported its controls.
            self.last_focus = focused;
            cx.on_next_frame(window, |_, _, cx| cx.notify());
            return;
        }
        if self.new_screen
            && !changed
            && window.last_input_was_keyboard()
            && (self.last_focus == focused || focused.is_none())
            && !self.filter.focus.is_focused(window)
            && !self.roster_filter.focus.is_focused(window)
            && let Some(handle) = landing(None, true)
        {
            window.focus(&handle, cx);
            self.new_screen = false;
        } else if focused.is_none() || (gone && self.last_focus == focused) {
            let landing = (gone && window.last_input_was_keyboard())
                .then(|| landing(LAST_AT.get(), self.new_screen))
                .flatten();
            window.focus(landing.as_ref().unwrap_or(&self.grid_focus), cx);
            self.new_screen = false;
        } else if gone {
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        } else if !changed && self.last_focus == focused {
            self.new_screen = false;
        }
        self.last_focus = window.focused(cx);
    }

    /// Arrow keys, Home, End and F6 move the focus. See the module notes.
    pub(super) fn step_key(
        &mut self,
        k: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = k.keystroke.modifiers;
        if m.control || m.alt || m.platform {
            return;
        }
        let step = match (k.keystroke.key.as_str(), m.shift) {
            ("left", false) => Step::Left,
            ("right", false) => Step::Right,
            ("up", false) => Step::Up,
            ("down", false) => Step::Down,
            ("home", false) => Step::First,
            ("end", false) => Step::Last,
            ("f6", false) => Step::NextArea,
            ("f6", true) => Step::PrevArea,
            _ => return,
        };
        let focused = window.focused(cx);
        if matches!(step, Step::First | Step::Last)
            && focused
                .as_ref()
                .is_some_and(|f| virtual_edge(f, step == Step::Last))
        {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let Some(next) = step_from(focused.as_ref(), step) else {
            if matches!(step, Step::Up | Step::Down) && nudge(focused.as_ref(), step == Step::Down)
            {
                cx.stop_propagation();
                window.refresh();
            }
            return;
        };
        window.focus(&next, cx);
        cx.stop_propagation();
        cx.notify();
    }

    /// Tab and Shift+Tab move between controls from anywhere in the window.
    pub(super) fn tab_key(
        &mut self,
        k: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = k.keystroke.modifiers;
        if k.keystroke.key != "tab" || m.control || m.alt || m.platform {
            return;
        }
        if matches!(self.panel, Panel::Roster)
            && !self.popup.open()
            && let Some(current) = window.focused(cx)
            && focused_card(&current).is_some()
            && let Some(next) = step_from(
                Some(&current),
                if m.shift {
                    Step::PrevArea
                } else {
                    Step::NextArea
                },
            )
        {
            window.focus(&next, cx);
        } else if m.shift {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        cx.stop_propagation();
        cx.notify();
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn a_short_footer_label_precedes_the_taller_control_on_its_right() {
    let b = |x: f32, y: f32, h: f32| Bounds::new(point(px(x), px(y)), size(px(30.), px(h)));
    let row = [(1, b(8., 792., 14.)), (2, b(422., 787., 26.))];
    assert_eq!(edge(row.into_iter(), false), Some(1));
    assert_eq!(edge(row.into_iter(), true), Some(2));
}
