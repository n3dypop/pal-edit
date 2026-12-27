//! Single-line incremental filter. GPUI/Windows IME ranges are UTF-16 units.
use super::*;
use std::ops::Range;

type Geometry = std::rc::Rc<std::cell::RefCell<Option<(Bounds<Pixels>, Vec<(usize, Pixels)>)>>>;

fn nearest_stop(stops: &[(usize, Pixels)], x: Pixels) -> usize {
    stops
        .iter()
        .min_by(|a, b| {
            f32::from(a.1 - x)
                .abs()
                .total_cmp(&f32::from(b.1 - x).abs())
        })
        .map_or(0, |(i, _)| *i)
}

// IMEs express the selection relative to the replacement in UTF-16.
// Clamp an out-of-date range to the text that survived input limits and
// never place a caret between the two units of a supplementary character.
fn composition_selection(start: usize, text: &str, range: Option<Range<usize>>) -> Range<usize> {
    let end = text.encode_utf16().count();
    let relative = range.unwrap_or(end..end);
    let boundary = |at: usize| {
        let at = at.min(end);
        let split = text
            .encode_utf16()
            .nth(at)
            .is_some_and(|u| (0xdc00..=0xdfff).contains(&u));
        start + at - usize::from(split)
    };
    let a = boundary(relative.start);
    let b = boundary(relative.end);
    a.min(b)..a.max(b)
}

#[::core::prelude::v1::test]
fn composition_caret_is_relative_to_the_mark_and_respects_surrogates() {
    assert_eq!(composition_selection(3, "あい", Some(1..1)), 4..4);
    assert_eq!(composition_selection(2, "🌙日", Some(1..2)), 2..4);
    assert_eq!(composition_selection(5, "日本", Some(1..99)), 6..7);
    assert_eq!(composition_selection(1, "日本", None), 3..3);
    assert_eq!(composition_selection(2, "", Some(0..5)), 2..2);
}

pub struct Filter {
    anchor: Option<usize>,
    geometry: Geometry,
    pub(super) focus: FocusHandle,
    pub text: String,
    marked: Option<Range<usize>>,
    all: bool,
    /// The caret in UTF-16 units; `None` is the end of the text, so text
    /// set from elsewhere is typed after.
    caret: Option<usize>,
    pub naming: bool,
}
impl Filter {
    pub fn new(cx: &mut App) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            text: String::new(),
            marked: None,
            all: false,
            anchor: None,
            geometry: Default::default(),
            caret: None,
            naming: false,
        }
    }
    pub fn clear(&mut self) {
        self.text.clear();
        self.marked = None;
        self.anchor = None;
        self.all = false;
        self.caret = None;
        self.naming = false;
    }
    pub fn composing(&self) -> bool {
        self.marked.as_ref().is_some_and(|m| !m.is_empty())
    }
    pub fn start_name(&mut self, name: &str, window: &mut Window, cx: &mut App) {
        self.clear();
        self.naming = true;
        self.text = name.to_owned();
        self.all = !name.is_empty();
        self.caret = None;
        window.focus(&self.focus, cx);
    }
    fn len(&self) -> usize {
        self.text.encode_utf16().count()
    }
    fn caret(&self) -> usize {
        self.caret.unwrap_or(usize::MAX).min(self.len())
    }
    /// Moves the caret by whole characters, or to an end.
    fn selection(&self) -> Range<usize> {
        if self.all {
            return 0..self.len();
        }
        let end = self.caret();
        let start = self.anchor.unwrap_or(end).min(self.len());
        start.min(end)..start.max(end)
    }
    fn navigate(&mut self, at: usize, extend: bool) {
        let from = self.caret();
        self.anchor = if extend {
            Some(if self.all {
                0
            } else {
                self.anchor.unwrap_or(from)
            })
        } else {
            None
        };
        self.all = false;
        self.caret = Some(at);
    }

    fn step(&mut self, key: &str, extend: bool) {
        let sel = self.selection();
        if !extend && !sel.is_empty() && matches!(key, "left" | "right") {
            self.navigate(if key == "left" { sel.start } else { sel.end }, false);
            return;
        }
        let v: Vec<char> = self.text.chars().collect();
        let mut at = 0;
        let mut k = 0;
        while k < v.len() && at < self.caret() {
            at += v[k].len_utf16();
            k += 1;
        }
        let k = match key {
            "left" => k.saturating_sub(1),
            "right" => (k + 1).min(v.len()),
            "home" => 0,
            _ => v.len(),
        };
        self.navigate(v[..k].iter().map(|c| c.len_utf16()).sum(), extend);
    }
    /// Deletes the character before (`back`) or after the caret.
    fn erase(&mut self, back: bool) {
        let v: Vec<char> = self.text.chars().collect();
        let mut at = 0;
        let mut k = 0;
        while k < v.len() && at < self.caret() {
            at += v[k].len_utf16();
            k += 1;
        }
        let gone = if back {
            k.checked_sub(1)
        } else {
            (k < v.len()).then_some(k)
        };
        if let Some(g) = gone {
            let start: usize = v[..g].iter().map(|c| c.len_utf16()).sum();
            let end = start + v[g].len_utf16();
            self.replace(Some(start..end), "", false);
        }
    }
    fn replace(&mut self, r: Option<Range<usize>>, text: &str, mark: bool) {
        self.replace_input(r, text, mark, None)
    }
    fn replace_input(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        mark: bool,
        new_selection: Option<Range<usize>>,
    ) {
        let caret = self.caret();
        let mut v = self.text.encode_utf16().collect::<Vec<_>>();
        let selection = self.selection();
        let r = r
            .or_else(|| self.marked.clone())
            .or_else(|| (!selection.is_empty()).then_some(selection))
            .unwrap_or(caret..caret);
        if r.start > r.end || r.end > v.len() {
            return;
        }
        let input = text
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect::<String>();
        if v.len() - r.len() + input.encode_utf16().count() > 160 {
            return;
        }
        if [r.start, r.end]
            .iter()
            .any(|i| v.get(*i).is_some_and(|c| (0xdc00..=0xdfff).contains(c)))
        {
            return;
        }
        self.anchor = None;
        self.all = false;
        let end = r.start + input.encode_utf16().count();
        // The Japanese IME ends a composition by sending an empty one; an
        // empty mark is no composition, or the arrow keys would stay
        // with the IME and the caret could not move.
        self.marked = (mark && end > r.start).then_some(r.start..end);
        let start = r.start;
        v.splice(r, input.encode_utf16());
        self.text = String::from_utf16_lossy(&v);
        let next = if mark {
            composition_selection(start, &input, new_selection)
        } else {
            end..end
        };
        self.anchor = (!next.is_empty()).then_some(next.start);
        self.caret = Some(next.end);
    }
    pub fn view(
        &self,
        window: &Window,
        t: Palette,
        naming: bool,
        hint: &'static str,
        cx: &mut Context<Editor>,
    ) -> Stateful<Div> {
        ui::keys_ui::record_control(&self.focus);
        let tags = hint.starts_with("タグを追加");
        let focused = self.focus.is_focused(window);
        let empty = self.text.is_empty();
        let selection = self.selection();
        let caret = self.caret();
        let geometry = self.geometry.clone();
        let entity = cx.entity();
        let focus = self.focus.clone();
        // The hint gives way to the caret, which then sits where typing
        // starts instead of after the hint.
        let display = if self.text.is_empty() && focused {
            String::new()
        } else if self.text.is_empty() {
            pal_edit::i18n::text(hint)
        } else {
            self.text.clone()
        };
        div()
            .id("filter")
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(32.))
            .px_3()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .rounded_md()
            .border_1()
            .bg(rgb(t.surface))
            .border_color(rgb(if focused { t.fg } else { t.border_hover }))
            .track_focus(&self.focus)
            .role(if naming || tags {
                Role::TextInput
            } else {
                Role::SearchInput
            })
            .aria_label(pal_edit::i18n::text(hint))
            .aria_value(self.text.clone())
            .cursor_text()
            .on_click(cx.listener(|e, click: &ClickEvent, w, cx| {
                let f = e.input();
                let pos = f
                    .geometry
                    .borrow()
                    .as_ref()
                    .map(|(_, stops)| nearest_stop(stops, click.position().x));
                if let Some(pos) = pos
                    && !f.composing()
                    && !matches!(click, ClickEvent::Keyboard(_))
                {
                    f.navigate(pos.min(f.len()), click.modifiers().shift);
                }
                w.focus(&f.focus, cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(move |e, k: &KeyDownEvent, w, cx| {
                if e.input().composing() {
                    return;
                }
                if e.popup.open()
                    && (k.keystroke.key == "escape"
                        || (e.popup.is(ui::PopupKind::Commands)
                            && matches!(
                                k.keystroke.key.as_str(),
                                "up" | "down" | "enter" | "pageup" | "pagedown"
                            )))
                {
                    return;
                }
                let f = e.input();
                f.marked = None;
                if naming
                    && matches!(k.keystroke.key.as_str(), "enter" | "escape")
                    && matches!(e.panel, Panel::Settings(_))
                {
                    if k.keystroke.key == "enter" {
                        e.stage_input();
                    } else {
                        e.stop_setting_input();
                    }
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                let f = e.input();
                match k.keystroke.key.as_str() {
                    "enter" if tags => {
                        e.add_tags();
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    "enter" | "down" if !naming && !tags => {
                        if let Some((bounds, _)) = f.geometry.borrow().as_ref()
                            && let Some(next) = ui::keys_ui::first_below(*bounds)
                        {
                            w.focus(&next, cx);
                            cx.notify();
                        }
                        cx.stop_propagation();
                        return;
                    }
                    "enter" if naming => e.rename(),
                    "escape" if naming => {
                        f.clear();
                        e.preset_rename = None;
                    }
                    "a" if k.keystroke.modifiers.control => {
                        f.all = true;
                        f.anchor = None;
                        f.caret = None;
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    "backspace" | "delete" if !f.selection().is_empty() => {
                        f.replace(None, "", false)
                    }
                    "backspace" => f.erase(true),
                    "delete" => f.erase(false),
                    "left" | "right" | "home" | "end"
                        if !k.keystroke.modifiers.control
                            && !k.keystroke.modifiers.alt
                            && !k.keystroke.modifiers.platform =>
                    {
                        f.step(&k.keystroke.key, k.keystroke.modifiers.shift);
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    "c" | "x" if k.keystroke.modifiers.control && !f.selection().is_empty() => {
                        let u = f.text.encode_utf16().collect::<Vec<_>>();
                        cx.write_to_clipboard(ClipboardItem::new_string(String::from_utf16_lossy(
                            &u[f.selection()],
                        )));
                        if k.keystroke.key == "x" {
                            f.replace(None, "", false);
                        } else {
                            cx.stop_propagation();
                            return;
                        }
                    }
                    "escape" if !f.text.is_empty() => f.clear(),
                    "v" if k.keystroke.modifiers.control => {
                        if let Some(t) = cx.read_from_clipboard().and_then(|i| i.text()) {
                            f.replace(None, &t, false)
                        }
                    }
                    _ => return,
                }
                e.query_changed();
                cx.stop_propagation();
                cx.notify();
            }))
            .when(!naming, |d| {
                d.child(
                    if tags {
                        ui::Icon::Tag
                    } else {
                        ui::Icon::Search
                    }
                    .view(16., t.dim),
                )
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, window, cx| {
                        let line = |ink| {
                            window.text_system().shape_line(
                                display.clone().into(),
                                crate::typography::font_px(13.),
                                &crate::typography::runs(
                                    &display,
                                    TextRun {
                                        len: display.len(),
                                        font: ui::sans(),
                                        color: rgb(ink).into(),
                                        background_color: None,
                                        underline: None,
                                        strikethrough: None,
                                    },
                                ),
                                None,
                            )
                        };
                        let shaped = line(if empty { t.dim } else { t.fg });
                        let selected = (focused && !selection.is_empty()).then(|| line(t.surface));
                        let mut units = 0;
                        let mut stops = vec![(0, px(0.))];
                        for (i, c) in display.char_indices() {
                            units += c.len_utf16();
                            stops.push((units, shaped.x_for_index(i + c.len_utf8())));
                        }
                        let pos = |n| {
                            stops
                                .iter()
                                .find(|(u, _)| *u == n)
                                .map_or(px(0.), |(_, x)| *x)
                        };
                        let shift = if focused {
                            (pos(caret) - b.size.width + px(2.)).max(px(0.))
                        } else {
                            px(0.)
                        };
                        let origin = point(b.left() - shift, b.top());
                        let cursor = origin.x + pos(caret);
                        let start = origin.x + pos(selection.start);
                        let end = origin.x + pos(selection.end);
                        for (_, x) in &mut stops {
                            *x += origin.x;
                        }
                        geometry.replace(Some((b, stops)));
                        let lh = b.size.height;
                        window.with_content_mask(Some(ContentMask { bounds: b }), |w| {
                            shaped.paint(origin, lh, TextAlign::Left, None, w, cx).ok();
                            if let Some(selected) = &selected {
                                let bounds =
                                    Bounds::new(point(start, b.top()), size(end - start, lh));
                                w.paint_quad(fill(bounds, rgb(t.fg)));
                                w.with_content_mask(Some(ContentMask { bounds }), |w| {
                                    selected
                                        .paint(origin, lh, TextAlign::Left, None, w, cx)
                                        .ok();
                                });
                            }
                            if focused {
                                w.paint_quad(fill(
                                    Bounds::new(
                                        point(cursor, b.top() + px(2.)),
                                        size(px(1.5), lh - px(4.)),
                                    ),
                                    rgb(t.fg),
                                ));
                            }
                        });
                        if focused {
                            window.handle_input(&focus, ElementInputHandler::new(b, entity), cx);
                        }
                    },
                )
                .h(px(22.))
                .min_w_0()
                .flex_1(),
            )
    }
}

// Text, selection and the IME's composition must refer to the same field.
fn active_input<T>(popup: bool, roster: bool, overlay: T, list: T, form: T) -> T {
    if popup {
        overlay
    } else if roster {
        list
    } else {
        form
    }
}

impl Editor {
    fn input(&mut self) -> &mut Filter {
        active_input(
            self.popup.open(),
            matches!(self.panel, Panel::Roster),
            &mut self.popup.input,
            &mut self.roster_filter,
            &mut self.filter,
        )
    }
}

#[::core::prelude::v1::test]
fn composition_in_a_popup_overrides_both_underlying_inputs() {
    let mut fields = [Some(0..2), Some(1..2), None];
    let [popup, roster, form] = &mut fields;
    *active_input(true, true, popup, roster, form) = Some(2..5);
    for on_list in [true, false] {
        assert_eq!(
            *active_input(true, on_list, &fields[0], &fields[1], &fields[2]),
            Some(2..5)
        );
    }
    assert_eq!(fields, [Some(2..5), Some(1..2), None]);
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.input().text.encode_utf16().collect::<Vec<_>>();
        let s = String::from_utf16(text.get(r.clone())?).ok()?;
        *actual = Some(r);
        Some(s)
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let filter = self.input();
        Some(UTF16Selection {
            range: filter.selection(),
            reversed: filter.anchor.is_some_and(|a| a > filter.caret()),
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        active_input(
            self.popup.open(),
            matches!(self.panel, Panel::Roster),
            &self.popup.input,
            &self.roster_filter,
            &self.filter,
        )
        .marked
        .clone()
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.input().marked = None;
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        t: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input().replace(r, t, false);
        self.query_changed();
        w.notify_text_input_changed(&self.input().focus);
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        t: &str,
        new_selection: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input().replace_input(r, t, true, new_selection);
        self.query_changed();
        w.notify_text_input_changed(&self.input().focus);
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        b: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let f = self.input();
        let borrowed = f.geometry.borrow();
        let (_, stops) = borrowed.as_ref()?;
        let at = |n| {
            stops
                .iter()
                .find(|(u, _)| *u == n)
                .map_or(b.left(), |(_, x)| *x)
                .clamp(b.left(), b.right())
        };
        let x = at(range.start);
        Some(Bounds::new(
            point(x, b.top()),
            size((at(range.end) - x).max(px(1.)), b.size.height),
        ))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let f = self.input();
        let len = f.len();
        f.geometry
            .borrow()
            .as_ref()
            .map(|(_, stops)| nearest_stop(stops, p.x).min(len))
    }
}
