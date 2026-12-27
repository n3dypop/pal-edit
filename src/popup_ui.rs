//! Transient tools leave the current panel and its search/scroll state mounted.
use super::*;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PopupKind {
    Roster,
    Guide,
    Commands,
    Items,
    Labels,
    Rename,
    Experience,
}
use PopupKind::*;

impl PopupKind {
    fn title(self) -> &'static str {
        match self {
            Roster | Guide => "絞り込みと並べ替え",
            Commands => "コマンド",
            Items => "プリセット",
            Labels => "タグ・削除保護",
            Rename => "ニックネーム",
            Experience => "累積経験値",
        }
    }
    fn text(self) -> bool {
        matches!(self, Commands | Labels | Rename | Experience)
    }
    fn modal(self) -> bool {
        matches!(self, Commands | Items)
    }
    fn size(self) -> (f32, f32) {
        match self {
            Roster => (370., 610.),
            Guide => (406., 520.),
            Commands => (572., 510.),
            Items => (564., 560.),
            Labels => (370., 332.),
            Rename => (378., 176.),
            Experience => (398., 326.),
        }
    }
}

pub(super) trait PopupTrigger {
    fn popup_trigger(self, kind: PopupKind) -> Self;
}
impl PopupTrigger for Stateful<Div> {
    fn popup_trigger(self, kind: PopupKind) -> Self {
        keys_ui::mark_trigger(kind);
        self
    }
}

pub(crate) struct Popup {
    kind: Option<PopupKind>,
    born: Instant,
    root: FocusHandle,
    back: Option<FocusHandle>,
    anchor: Option<Bounds<Pixels>>,
    opening: bool,
    pub(super) counts: std::cell::Cell<[Option<usize>; 2]>,
    pub(crate) input: search::Filter,
}

impl Popup {
    pub(crate) fn new(cx: &mut App) -> Self {
        Self {
            kind: None,
            born: Instant::now(),
            root: cx.focus_handle(),
            back: None,
            anchor: None,
            opening: false,
            counts: Default::default(),
            input: search::Filter::new(cx),
        }
    }
    pub(crate) fn open(&self) -> bool {
        self.kind.is_some()
    }
    pub(crate) fn is(&self, kind: PopupKind) -> bool {
        self.kind == Some(kind)
    }
}

// Keep results visible to the left of filters. For inline editing prefer
// the space below the trigger, then above, clamping both axes after resize.
fn placement(
    kind: PopupKind,
    viewport: Size<Pixels>,
    anchor: Option<Bounds<Pixels>>,
) -> (f32, f32, f32, f32) {
    let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
    let (w, h) = kind.size();
    let w = w.min((vw - 28.).max(1.));
    let mut h = h.min((vh - 84.).max(1.));
    let (mut x, mut y) = ((vw - w) / 2., (vh - h) / 2.);
    if !kind.modal()
        && let Some(a) = anchor
    {
        let right = f32::from(a.right());
        let top = f32::from(a.top());
        let bottom = f32::from(a.bottom());
        if matches!(kind, Roster | Guide) {
            x = if kind == Roster {
                vw - w - 12.
            } else {
                // The guide can have a gallery toggle after its filter.
                right + 56.
            };
            y = top;
            h = h.min((vh - y - 46.).max(290.));
        } else {
            x = if kind == Labels {
                vw - w - 12.
            } else {
                right - w
            };
            y = if bottom + 8. + h <= vh - 42. {
                bottom + 8.
            } else {
                top - h - 8.
            };
        }
    }
    (
        x.clamp(12., (vw - w - 12.).max(12.)),
        y.clamp(12., (vh - h - 42.).max(12.)),
        w,
        h,
    )
}

impl Editor {
    pub(super) fn open_popup(&mut self, kind: PopupKind) {
        if self.busy || self.preset_view.is_some() || self.popup.open() {
            return;
        }
        self.popup.kind = Some(kind);
        self.popup.born = Instant::now();
        self.popup.opening = true;
        self.popup.input.clear();
    }

    pub(crate) fn close_popup(&mut self) {
        if self.popup.is(Commands) {
            self.clear_commands();
        }
        self.popup.kind = None;
        self.popup.input.clear();
        self.popup.opening = false;
    }

    pub(super) fn sync_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kind = self.popup.kind;
        if let Some(k) = kind {
            let valid = match k {
                Roster => matches!(self.panel, Panel::Roster),
                Guide => matches!(self.panel, Panel::Dex(_)),
                Commands => self.has_workspace(),
                Items => self.item_destination().is_some(),
                Labels => self
                    .data
                    .as_ref()
                    .is_some_and(|s| !s.selected_ids().is_empty()),
                Rename | Experience => {
                    matches!(self.panel, Panel::Training(Page::Basic)) && self.game.is_some()
                }
            };
            if !valid || self.preset_view.is_some() || (k != Guide && self.data.is_none()) {
                self.close_popup();
            }
        }
        let Some(kind) = self.popup.kind else {
            if let Some(back) = self.popup.back.take() {
                window.focus(
                    if back.is_rendered(window) {
                        &back
                    } else {
                        &self.grid_focus
                    },
                    cx,
                );
            }
            return;
        };
        let trigger = keys_ui::trigger(kind);
        if let Some((_, bounds)) = &trigger {
            self.popup.anchor = Some(*bounds);
        }
        if self.popup.opening {
            self.popup.opening = false;
            self.popup.anchor = trigger.as_ref().map(|(_, b)| *b);
            self.popup.back = window
                .focused(cx)
                .or_else(|| trigger.map(|(h, _)| h))
                .or_else(|| Some(self.grid_focus.clone()));
            if matches!(kind, Rename | Experience) {
                let st = self.data.as_ref().unwrap().current();
                let text = if kind == Rename {
                    st.training.nickname.clone()
                } else {
                    st.exp.unwrap_or_default().to_string()
                };
                self.popup.input.start_name(&text, window, cx);
            } else if kind.text() {
                window.focus(&self.popup.input.focus, cx);
            } else {
                window.focus(&self.popup.root, cx);
            }
        } else if !self.popup.root.contains_focused(window, cx) {
            window.focus(&self.popup.root, cx);
        }
    }

    fn popup_key(
        &mut self,
        k: &KeyDownEvent,
        handles: &[FocusHandle],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.popup.input.composing() {
            return;
        }
        let Some(kind) = self.popup.kind else { return };
        let key = k.keystroke.key.as_str();
        let m = k.keystroke.modifiers;
        let input = self.popup.input.focus.is_focused(window);
        if key == "escape" || (kind == Commands && m.control && key == "k") {
            self.close_popup();
        } else if kind.text() && m.control && key == "f" {
            window.focus(&self.popup.input.focus, cx);
        } else if key == "tab" || (!input && matches!(key, "up" | "down" | "left" | "right")) {
            self.popup_step(
                handles,
                window,
                cx,
                !m.shift && !matches!(key, "left" | "up"),
            );
        } else if !input && matches!(key, "home" | "end") {
            if let Some(h) = if key == "home" {
                handles.first()
            } else {
                handles.last()
            } {
                window.focus(h, cx);
            }
        } else if kind != Commands
            || !input
            || m != Modifiers::default()
            || !self.command_key(key, cx)
        {
            // Unhandled typing must propagate to GPUI's text input handler.
            return;
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn popup_step(
        &self,
        handles: &[FocusHandle],
        window: &mut Window,
        cx: &mut Context<Self>,
        forward: bool,
    ) {
        let n = handles.len();
        if n == 0 {
            return;
        }
        let i = handles.iter().position(|h| h.is_focused(window));
        let next = if forward {
            (i.map_or(0, |v| v + 1)) % n
        } else {
            (i.unwrap_or(0) + n - 1) % n
        };
        window.focus(&handles[next], cx);
    }

    pub(super) fn popup_layer(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let kind = self.popup.kind?;
        let t = self.colors;
        let (x, y, w, h) = placement(kind, window.viewport_size(), self.popup.anchor);
        let title = kind.title();
        let (body, handles) = keys_ui::popup_controls(|| {
            let close = t.tool(
                "popup-close",
                Icon::Close,
                "閉じる",
                t.dim,
                cx,
                |e, _| e.close_popup(),
            );
            let mut header = row()
                .gap_2()
                .flex_none()
                .child(bold(title, 15., t.fg))
                .child(gap());
            let content = match kind {
                Roster => self.roster_options(self.data.as_ref()?, cx),
                Guide => self.guide_options(cx)?,
                Commands => self.command_list(window, cx),
                Items => self.item_set_dialog(cx)?,
                Labels => self.labels_view(self.data.as_ref()?, window, cx),
                Rename | Experience => self.training_input(kind, window, cx),
            };
            if matches!(kind, Roster | Guide) {
                header = header.child(t.tool(
                    "reset-conditions",
                    Icon::Reset,
                    "詳細をリセット",
                    t.dim,
                    cx,
                    move |e, _| {
                        if kind == Roster {
                            e.clear_roster_options()
                        } else {
                            e.clear_guide_options()
                        }
                    },
                ));
            }
            Some(
                col()
                    .w(px(w))
                    .h(px(h))
                    .p_3()
                    .gap_2()
                    .child(header.child(close))
                    .child(t.line())
                    .child(content),
            )
        });
        let card = glass::card(t, None, self.popup.born, window, body?)
            .id("workspace-popup")
            .track_focus(&self.popup.root)
            .role(Role::Dialog)
            .aria_label(tr(title))
            .occlude()
            .on_key_down(cx.listener(move |e, k, w, cx| e.popup_key(k, &handles, w, cx)));
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .child(
                    div()
                        .id("popup-backdrop")
                        .absolute()
                        .inset_0()
                        .when(kind.modal(), |d| d.bg(hsla(0., 0., 0., 0.36)))
                        .on_click(cx.listener(|e, _, _, cx| {
                            if !e.busy && !e.popup.input.composing() {
                                e.close_popup();
                                cx.notify();
                            }
                            cx.stop_propagation();
                        })),
                )
                .child(div().absolute().left(px(x)).top(px(y)).child(card))
                .child(keys_ui::scrollbars(t)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{PopupKind::*, placement};
    use gpui::{Bounds, point, px, size};

    #[test]
    fn filter_cards_clear_the_results_and_footer() {
        for (kind, vw, vh, right, top, results_edge) in [
            (Roster, 1536., 900., 1031., 62., 1151.),
            (Roster, 1000., 620., 438., 131., 615.),
            (Guide, 1536., 900., 499., 66., 548.),
            (Guide, 1000., 620., 463., 66., 512.),
        ] {
            let rect = Bounds::new(point(px(right - 32.), px(top)), size(px(32.), px(32.)));
            let (x, y, w, h) = placement(kind, size(px(vw), px(vh)), Some(rect));
            assert!(x >= results_edge && x + w <= vw - 12.);
            assert!(y >= 54. && y + h <= vh - 42.);
        }
    }

    #[test]
    fn anchored_inputs_flip_up_and_modals_ignore_the_trigger() {
        let anchor = Bounds::new(point(px(540.), px(476.)), size(px(32.), px(32.)));
        let window = size(px(1000.), px(620.));
        for kind in [Rename, Experience] {
            let (x, y, w, h) = placement(kind, window, Some(anchor));
            assert!(y + h <= 476. && x + w <= 572.);
        }
        for kind in [Items, Commands] {
            assert_eq!(
                placement(kind, window, Some(anchor)),
                placement(kind, window, None)
            );
        }
    }
}
