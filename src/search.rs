//! Single-line incremental filter. GPUI/Windows IME ranges are UTF-16 units.
use super::*;
use std::ops::Range;

pub struct Filter {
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
            caret: None,
            naming: false,
        }
    }
    pub fn clear(&mut self) {
        self.text.clear();
        self.marked = None;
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
    fn step(&mut self, key: &str) {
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
        self.all = false;
        self.caret = Some(v[..k].iter().map(|c| c.len_utf16()).sum());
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
        let caret = self.caret();
        let mut v = self.text.encode_utf16().collect::<Vec<_>>();
        let r = if self.all {
            Some(r.unwrap_or(0..v.len()))
        } else {
            r
        };
        self.all = false;
        let r = r.or(self.marked.take()).unwrap_or(caret..caret);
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
        let end = r.start + input.encode_utf16().count();
        // The Japanese IME ends a composition by sending an empty one; an
        // empty mark is no composition, or the arrow keys would stay
        // with the IME and the caret could not move.
        self.marked = (mark && end > r.start).then_some(r.start..end);
        let start = r.start;
        v.splice(r, input.encode_utf16());
        self.text = String::from_utf16_lossy(&v);
        self.caret = Some(if self.marked.is_some() { start } else { end });
    }
    pub fn view(
        &self,
        window: &Window,
        t: Palette,
        naming: bool,
        hint: &'static str,
        cx: &mut Context<Editor>,
    ) -> Stateful<Div> {
        let focused = self.focus.is_focused(window);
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
            .border_color(rgb(if focused { t.fg } else { t.border }))
            .track_focus(&self.focus)
            .role(if naming {
                Role::TextInput
            } else {
                Role::SearchInput
            })
            .aria_label(pal_edit::i18n::text(hint))
            .aria_value(self.text.clone())
            .cursor_text()
            .on_click(cx.listener(|e, _, w, cx| {
                let f = e.input();
                f.all = false;
                w.focus(&f.focus, cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(move |e, k: &KeyDownEvent, _, cx| {
                let f = e.input();
                if f.composing() {
                    return;
                }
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
                    "enter" if naming => e.rename(),
                    "escape" if naming => {
                        f.clear();
                        if e.preset_rename.take().is_none() {
                            e.panel = Panel::Training(Page::Basic);
                        }
                    }
                    "a" if k.keystroke.modifiers.control => {
                        f.all = true;
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    "backspace" | "delete" if f.all => f.replace(None, "", false),
                    "backspace" => f.erase(true),
                    "delete" => f.erase(false),
                    "left" | "right" | "home" | "end"
                        if k.keystroke.modifiers.number_of_modifiers() == 0 =>
                    {
                        f.step(&k.keystroke.key);
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    "c" | "x" if k.keystroke.modifiers.control && f.all => {
                        cx.write_to_clipboard(ClipboardItem::new_string(f.text.clone()));
                        if k.keystroke.key == "x" {
                            f.replace(None, "", false);
                        } else {
                            cx.stop_propagation();
                            return;
                        }
                    }
                    "escape" => f.clear(),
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
            .when(!naming, |d| d.child(ui::Icon::Search.view(16., t.dim)))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_size(px(13.))
                    .text_color(rgb(if self.text.is_empty() { t.dim } else { t.fg }))
                    .truncate()
                    .when(focused && self.all && !self.text.is_empty(), |d| {
                        d.bg(rgb(t.soft))
                    })
                    .child(if focused && !self.all {
                        // The caret sits where typing goes.
                        let mut at = 0;
                        let cut = display
                            .char_indices()
                            .find(|(_, c)| {
                                let past = at >= self.caret();
                                at += c.len_utf16();
                                past
                            })
                            .map_or(display.len(), |(i, _)| i);
                        format!("{}▏{}", &display[..cut], &display[cut..])
                    } else {
                        display
                    }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        if focused {
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, entity),
                                cx,
                            )
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}

impl Editor {
    fn input(&mut self) -> &mut Filter {
        if matches!(self.panel, Panel::Roster) {
            &mut self.roster_filter
        } else {
            &mut self.filter
        }
    }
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
        let (n, at) = (self.input().len(), self.input().caret());
        Some(UTF16Selection {
            range: if self.input().all { 0..n } else { at..at },
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        if matches!(self.panel, Panel::Roster) {
            self.roster_filter.marked.clone()
        } else {
            self.filter.marked.clone()
        }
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
        _: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input().replace(r, t, true);
        self.query_changed();
        w.notify_text_input_changed(&self.input().focus);
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        b: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(b)
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.input().caret())
    }
}
