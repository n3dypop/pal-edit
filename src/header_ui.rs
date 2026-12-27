//! Shared header controls, save menu and world badge.
use super::*;
use lighting::{Signal, flare, mono_halo};
use skill_ui::with_alpha;
use std::time::Instant;

/// A tab change also arrives through shortcuts, links and Back.
#[derive(Default)]
pub(crate) struct HeaderLights {
    active: Signal<Option<Icon>>,
    hover: Option<(Icon, Instant)>,
}

impl HeaderLights {
    pub(super) fn observe(&mut self, active: Option<Icon>, animate: bool) {
        self.active.observe(active, animate.then(Instant::now));
        if !animate {
            self.hover = None;
        }
    }

    fn hover(&mut self, icon: Icon, over: bool) {
        if over {
            self.hover = Some((icon, Instant::now()));
        } else if self.hover.is_some_and(|(target, _)| target == icon) {
            // The next button can get its enter event before this exit.
            self.hover = None;
        }
    }
}

impl Editor {
    /// Keep the glow on the glyph. The control owns its keyboard focus ring,
    /// hit area and tooltip even when the icon is smaller than the button.
    pub(super) fn header_icon(
        &self,
        button: Stateful<Div>,
        icon: Icon,
        ink: u32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.colors;
        let active = self.header_lights.active.current.flatten() == Some(icon);
        let open = (icon == Icon::Folder && self.file_menu.is_some())
            || (icon == Icon::Language && self.language_open == Some("language-first"));
        let selected = active || open;
        let inverted = ink == t.surface;
        let light = self.light_ground() != inverted;
        let highlight = if active {
            self.status_phase(self.header_lights.active.started, 0.85)
                .map_or(0., flare)
        } else {
            0.
        };
        let hover = self
            .header_lights
            .hover
            .filter(|(target, _)| *target == icon)
            .and_then(|(_, at)| self.status_phase(Some(at), 0.46))
            .map_or(0., flare);
        let power = if selected {
            0.22 + 0.15 * highlight
        } else {
            0.
        };
        let hover_power = if selected { power + 0.04 } else { 0.14 } + 0.08 * hover;
        let halo = move |strength| mono_halo(light, strength);
        let glyph = icon
            .view(Icon::TOOL, ink)
            .rounded_full()
            .when(selected, |d| d.shadow(halo(power)))
            .group_hover("header-action", move |s| s.shadow(halo(hover_power)));
        button
            .group("header-action")
            .when(selected, |d| d.bg(with_alpha(t.fg, 0.10)))
            .hover(move |d| {
                if inverted {
                    d.bg(rgb(t.primary_hover))
                } else {
                    d.bg(with_alpha(t.fg, if selected { 0.12 } else { 0.06 }))
                }
            })
            .on_hover(cx.listener(move |e, over: &bool, _, cx| {
                if e.animate {
                    e.header_lights.hover(icon, *over);
                    cx.notify();
                }
            }))
            .child(glyph)
    }

    #[track_caller]
    pub(super) fn header_tool(
        &self,
        id: impl Into<ElementId>,
        icon: Icon,
        label: impl Into<SharedString>,
        ink: u32,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Editor, &mut Context<Editor>) + 'static,
    ) -> Stateful<Div> {
        let button = act(id, cx, f).size(px(32.)).hint(self.colors, label);
        self.header_icon(button, icon, ink, cx)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FileAction {
    Open,
    Backup,
    Review,
    SaveAs,
    Save,
}

impl FileAction {
    pub(super) fn label(self, pending: bool) -> (&'static str, Icon, &'static str) {
        match self {
            Self::Open => ("セーブを開く", Icon::Folder, "Ctrl+O"),
            Self::Backup => ("バックアップと復元", Icon::Archive, ""),
            Self::Review => (
                if pending {
                    "変更予定"
                } else {
                    "変更一覧"
                },
                Icon::Changes,
                "Ctrl+E",
            ),
            Self::SaveAs => ("別名で保存", Icon::SaveAs, "Ctrl+Shift+S"),
            Self::Save => ("上書き保存", Icon::Download, "Ctrl+S"),
        }
    }
    pub(super) fn listed(bar: &TopBar) -> impl Iterator<Item = Self> {
        [
            Self::Open,
            Self::Backup,
            Self::Review,
            Self::SaveAs,
            Self::Save,
        ]
        .into_iter()
        .take(if bar.review { 5 } else { 2 })
    }
    fn blocked(self, bar: &TopBar, pending: bool) -> Option<&'static str> {
        match self {
            Self::Backup | Self::SaveAs | Self::Save if pending => Some("検査して反映"),
            Self::Review | Self::SaveAs | Self::Save if !bar.review => Some("読み取り専用"),
            Self::SaveAs | Self::Save if !bar.save => Some("変更なし"),
            _ => None,
        }
    }
    pub(super) fn enabled(self, bar: &TopBar, pending: bool) -> bool {
        self.blocked(bar, pending).is_none()
    }
}

pub(crate) struct FileMenu {
    bounds: Bounds<Pixels>,
    back: Option<FocusHandle>,
    rows: Vec<(FileAction, FocusHandle)>,
}

impl Editor {
    fn close_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.file_menu.take()
            && let Some(focus) = menu.back
        {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn toggle_files(
        &mut self,
        bounds: Bounds<Pixels>,
        back: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_menu.is_some() {
            self.close_files(window, cx);
            return;
        }
        if self.busy || self.filter.composing() || self.roster_filter.composing() {
            return;
        }
        let rows: Vec<_> = FileAction::listed(&self.top_bar())
            .map(|a| (a, cx.focus_handle()))
            .collect();
        window.focus(&rows[0].1, cx);
        self.file_menu = Some(FileMenu { bounds, back, rows });
        cx.notify();
    }

    fn choose_file(&mut self, action: FileAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_menu.is_none() {
            return;
        }
        self.close_files(window, cx);
        self.run_file(action, cx);
    }

    /// Menu, primary button, command palette and shortcuts share the same
    /// final decision even when a form changed after the menu was opened.
    pub(super) fn run_file(&mut self, action: FileAction, cx: &mut Context<Self>) {
        if self.busy || self.filter.composing() || self.roster_filter.composing() {
            return;
        }
        let pending = self.pending_console().is_some();
        if !action.enabled(&self.top_bar(), pending) {
            if pending && matches!(action, FileAction::Save | FileAction::SaveAs) {
                self.warn_unapplied_world();
            }
            return;
        }
        if matches!(self.panel, Panel::Studio) {
            self.filter.clear();
        }
        match action {
            FileAction::Open => pick_save(self, cx),
            FileAction::Backup => {
                self.enter_file_page(cx);
                self.open_backups(cx)
            }
            FileAction::Review => self.review_changes(cx),
            FileAction::SaveAs => self.save_as(cx),
            FileAction::Save => self.save(cx),
        }
    }

    fn files_key(&mut self, k: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &self.file_menu else { return };
        let key = k.keystroke.key.as_str();
        let bar = self.top_bar();
        let pending = self.pending_console().is_some();
        let enabled: Vec<_> = menu
            .rows
            .iter()
            .filter(|(a, _)| a.enabled(&bar, pending))
            .collect();
        let at = enabled
            .iter()
            .position(|(_, h)| h.is_focused(window))
            .unwrap_or(0);
        let n = enabled.len();
        cx.stop_propagation();
        if k.keystroke.modifiers.control {
            self.close_files(window, cx);
            self.top_key(k, window, cx);
            return;
        }
        let to = match key {
            "escape" | "tab" => return self.close_files(window, cx),
            "enter" | "space" => return self.choose_file(enabled[at].0, window, cx),
            "home" => 0,
            "end" => n - 1,
            "up" => (at + n - 1) % n,
            "down" => (at + 1) % n,
            _ => return,
        };
        window.focus(&enabled[to].1, cx);
        cx.notify();
    }

    fn file_list(&self, bar: &TopBar, count: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.file_menu.as_ref()?;
        let pending = self.pending_console().is_some();
        let t = self.colors;
        let bounds = menu.bounds;
        let mut list = col()
            .id("save-menu")
            .role(Role::Menu)
            .aria_label(tr("セーブデータ"))
            .occlude()
            .w(px(304.))
            .p_1()
            .gap(px(2.))
            .on_key_down(cx.listener(Self::files_key))
            .on_mouse_down_out(cx.listener(move |e, k: &MouseDownEvent, w, cx| {
                if !bounds.contains(&k.position) {
                    e.close_files(w, cx);
                }
            }));
        for (i, (action, handle)) in menu.rows.iter().enumerate() {
            let action = *action;
            if action == FileAction::Review {
                list = list.child(div().h(px(1.)).mx_1().my_1().bg(rgb(t.line)));
            }
            let (name, icon, shortcut) = action.label(pending);
            let reason = action.blocked(bar, pending);
            let active = reason.is_none();
            let ink = if active { t.fg } else { t.disabled };
            let label = if action == FileAction::Review {
                format!("{}   {}", tr(name), count)
            } else {
                tr(name).to_string()
            };
            let item = row()
                .id(("file-action", i))
                .role(Role::MenuItem)
                .aria_label(label.clone())
                .track_focus(handle)
                .h(px(32.))
                .px_2()
                .gap_2()
                .rounded(px(5.))
                .child(icon.view(16., ink))
                .child(txt(label, 13., ink).flex_1().min_w_0().truncate())
                .when(!shortcut.is_empty(), |d| {
                    d.child(txt(shortcut, 11., if active { t.dim } else { t.disabled }))
                });
            list = list.child(if let Some(reason) = reason {
                item.cursor_not_allowed()
                    .hint(t, reason)
                    .aria_label(tr(name))
                    .aria_description(tr(reason))
            } else {
                item.cursor_pointer()
                    .hover(move |d| d.bg(rgb(t.soft)))
                    .focus_visible(keys_ui::ring)
                    .when(!shortcut.is_empty(), |d| {
                        d.aria_keyshortcuts(shortcut.replace("Ctrl", "Control"))
                    })
                    .on_click(cx.listener(move |e, _, w, cx| e.choose_file(action, w, cx)))
            });
        }
        let anchored = anchored()
            .anchor(Anchor::TopRight)
            .attach(bounds, Anchor::BottomRight)
            .offset(point(px(0.), px(6.)))
            .snap_to_window_with_margin(px(8.));
        Some(
            deferred(anchored.child(glass::still(t, None, div().child(list))))
                .with_priority(3)
                .into_any_element(),
        )
    }

    pub(super) fn save_controls(&self, bar: &TopBar, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.colors;
        let open = self.file_menu.is_some();
        let pending = self.pending_console();
        let count = pending.map_or_else(
            || {
                self.data
                    .as_ref()
                    .map_or(0, |s| s.edits.len() + s.journal.len())
            },
            Console::apply_count,
        );
        let mut group = header_group("top-files", "セーブデータ");
        if self.data.is_some() && !bar.review {
            group = group.child(t.badge("読み取り専用", t.gold));
        }
        if FileAction::Save.enabled(bar, pending.is_some()) {
            group = group.child(
                self.header_tool(
                    "save",
                    Icon::Download,
                    "上書き保存・保存前に自動バックアップ（Ctrl+S）",
                    t.surface,
                    cx,
                    |e, cx| e.run_file(FileAction::Save, cx),
                )
                .aria_keyshortcuts("Control+S")
                .bg(rgb(t.fg)),
            );
        }
        let bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
        let measured = bounds.clone();
        let button = row()
            .id("save-data")
            .press("save-data", cx)
            .aria_expanded(open)
            .aria_label(tr("セーブデータ"))
            .relative()
            .flex_none()
            .h(px(32.))
            .px_2()
            .gap_1()
            .rounded(px(6.))
            .cursor_pointer()
            .when(!open, |d| d.hint(t, "セーブデータ"))
            .child(
                canvas(move |b, _, _| measured.set(b), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            );
        let button = self
            .header_icon(button, Icon::Folder, t.fg, cx)
            .when(count > 0, |d| d.child(mono(count.to_string(), 12., t.fg)))
            .child(
                if open {
                    Icon::ChevronUp
                } else {
                    Icon::ChevronDown
                }
                .view(13., t.dim),
            );
        let focus = keys_ui::last_built();
        group
            .child(button.on_click(
                cx.listener(move |e, _, w, cx| e.toggle_files(bounds.get(), focus.clone(), w, cx)),
            ))
            .children(self.file_list(bar, count, cx))
    }
}

// Keep the stripes on the scene clock. A translation of one repeat
// leaves identical edges at the seam, without rebuilding the roster.
const MOD_STRIPES: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="72" height="20">
<path d="M0 0h3l-10 20h-3z M8 0h3l-10 20h-3z M16 0h3l-10 20h-3z M24 0h3l-10 20h-3z M32 0h3l-10 20h-3z M40 0h3l-10 20h-3z M48 0h3l-10 20h-3z M56 0h3l-10 20h-3z M64 0h3l-10 20h-3z M72 0h3l-10 20h-3z"/>
</svg>"#;
const MOD_GLINT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">
<path d="M10 0h5L5 20H0z M18 0h2L10 20H8z"/>
</svg>"#;

fn badge_slide(from: f32, to: f32, millis: u64) -> TimedTransformation {
    let shift = |x| Transformation::translate(point(px(x), px(0.)));
    TimedTransformation::new(std::time::Duration::from_millis(millis))
        .from(shift(from))
        .to(shift(to))
        .with_max_fps(30.)
}

impl Editor {
    pub(super) fn mod_badge(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let light = self.light_ground();
        let (accent, ink) = if light {
            (0xd38b19, 0x804300)
        } else {
            (0xffb454, 0xffcf89)
        };
        let phase = self.status_phase(self.mod_sweep, 1.05);
        row()
            .id("world-mod")
            .relative()
            .overflow_hidden()
            .flex_none()
            .h(px(22.))
            .px(px(7.))
            .gap_1()
            .rounded(px(5.))
            .border_1()
            .border_color(with_alpha(accent, 0.46))
            .bg(linear_gradient(
                110.,
                linear_color_stop(with_alpha(accent, if light { 0.16 } else { 0.21 }), 0.),
                linear_color_stop(with_alpha(accent, if light { 0.045 } else { 0.055 }), 1.),
            ))
            .child(
                svg()
                    .data(MOD_STRIPES)
                    .absolute()
                    .top_0()
                    .left(px(-8.))
                    .w(px(72.))
                    .h(px(20.))
                    .text_color(with_alpha(accent, 0.12))
                    .when(self.animate, |d| {
                        d.with_timed_transformation(badge_slide(0., 8., 1260))
                    }),
            )
            .when(self.animate && phase.is_none(), |row| {
                row.child(
                    svg()
                        .data(MOD_GLINT)
                        .absolute()
                        .top_0()
                        .left_0()
                        .size(px(20.))
                        .text_color(with_alpha(accent, 0.19))
                        .with_timed_transformation(badge_slide(-24., 190., 3800)),
                )
            })
            .on_hover(cx.listener(|e, over: &bool, _, cx| {
                if *over && e.animate {
                    e.mod_sweep = Some(Instant::now());
                    cx.notify();
                }
            }))
            .when_some(phase, |row, p| {
                row.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, w, _| {
                            let width = f32::from(bounds.size.width);
                            let height = f32::from(bounds.size.height);
                            let pos = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
                            let mut band = |x: f32, wide: f32, strength: f32| {
                                let mut path = PathBuilder::fill();
                                path.move_to(pos(x, 0.));
                                path.line_to(pos(x + wide, 0.));
                                path.line_to(pos(x + wide - 10., height));
                                path.line_to(pos(x - 10., height));
                                path.close();
                                if let Ok(path) = path.build() {
                                    w.paint_path(path, with_alpha(accent, strength));
                                }
                            };
                            let x = (width + 42.) * p - 26.;
                            band(x, 5., 0.19);
                            band(x + 8., 2., 0.23);
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .child(bold("MOD", 11.5, ink))
    }
}

#[cfg(test)]
mod tests {
    use super::{FileAction, HeaderLights, Icon, TopBar};

    #[test]
    fn staged_edits_permit_review_but_block_disk_operations() {
        let bar = TopBar {
            dex: true,
            edit: true,
            review: true,
            save: true,
        };
        assert!(FileAction::Review.enabled(&bar, true));
        for action in [FileAction::Save, FileAction::SaveAs, FileAction::Backup] {
            assert!(!action.enabled(&bar, true));
            assert!(action.enabled(&bar, false));
        }
        let clean = TopBar {
            save: false,
            review: false,
            ..bar
        };
        assert!(!FileAction::Save.enabled(&clean, false));
        assert!(!FileAction::Review.enabled(&clean, false));
        assert_eq!(FileAction::listed(&clean).count(), 2);
        assert_eq!(FileAction::listed(&bar).count(), 5);
        assert_eq!(FileAction::Save.blocked(&bar, true), Some("検査して反映"));
        assert!(FileAction::Open.enabled(&clean, false));
    }

    #[test]
    fn leaving_a_button_only_stops_its_own_light() {
        let mut lights = HeaderLights::default();
        lights.hover(Icon::Grid, true);
        lights.hover(Icon::Globe, true);
        lights.hover(Icon::Grid, false);
        assert_eq!(lights.hover.map(|(icon, _)| icon), Some(Icon::Globe));
        lights.hover(Icon::Globe, false);
        assert!(lights.hover.is_none());
    }

    #[test]
    fn disabling_motion_keeps_selection_without_replaying_either_pulse() {
        let mut lights = HeaderLights::default();
        lights.observe(Some(Icon::Grid), true);
        lights.hover(Icon::Globe, true);
        lights.observe(Some(Icon::Globe), true);
        assert!(lights.active.started.is_some());
        lights.observe(Some(Icon::Paldex), false);
        lights.observe(Some(Icon::Paldex), true);
        assert_eq!(lights.active.current.flatten(), Some(Icon::Paldex));
        assert!(lights.active.started.is_none());
        assert!(lights.hover.is_none());
    }
}
