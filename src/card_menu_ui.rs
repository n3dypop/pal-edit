//! The menu a pal's card opens on a right click, or with Shift+F10 or the
//! menu key on the focused card: what the pane's buttons do for this pal,
//! and its species links, each with its key. Up and Down move through the
//! items, Enter and Space choose one, Escape and Tab close the menu.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Duplicate,
    Move,
    Protect,
    Multi,
    Dex,
    Parents,
    Delete,
}

impl Item {
    fn icon(self) -> Icon {
        match self {
            Self::Duplicate => Icon::Duplicate,
            Self::Move => Icon::Move,
            Self::Protect => Icon::LockClosed,
            Self::Multi => Icon::Grid,
            Self::Dex => Icon::Paldex,
            Self::Parents => Icon::Egg,
            Self::Delete => Icon::Trash,
        }
    }

    fn label(self, multi: bool) -> &'static str {
        match self {
            Self::Duplicate => "複製",
            Self::Move => "移動・入替",
            Self::Protect => "タグ・削除保護",
            Self::Multi if multi => "複数選択を終了",
            Self::Multi => "複数選択を開始",
            Self::Dex => "図鑑で見る",
            Self::Parents => "配合の親候補",
            Self::Delete => "削除",
        }
    }

    fn keys(self, multi: bool) -> &'static str {
        match self {
            Self::Duplicate => "Ctrl+D",
            Self::Move => "Ctrl+M",
            Self::Multi if !multi => "Ctrl+クリック",
            Self::Delete => "Delete",
            _ => "",
        }
    }
}

pub(crate) struct CardMenu {
    at: Point<Pixels>,
    /// Groups of items, drawn with a rule between them.
    groups: Vec<Vec<Item>>,
    focus: Vec<FocusHandle>,
    /// Where the focus was when the menu opened, to return it on close.
    back: Option<FocusHandle>,
    multi: bool,
    born: std::time::Instant,
}

impl CardMenu {
    fn items(&self) -> impl Iterator<Item = Item> + '_ {
        self.groups.iter().flatten().copied()
    }
}

impl Editor {
    /// Open the menu for the selected pals, its top left at `at`. The card
    /// clicked is selected first, as a left click would.
    pub(super) fn open_card_menu(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.data.as_ref() else { return };
        if self.busy || !matches!(self.panel, Panel::Roster) || s.world.pals.is_empty() {
            return;
        }
        let multi = s.multi;
        let p = s.pal();
        let editable = if multi {
            true
        } else {
            s.world.may_edit(s.player, p) && (self.mode == Mode::Cheat || !cheat_only(p))
        };
        let mut own = vec![];
        if editable {
            own.extend([Item::Duplicate, Item::Move]);
        }
        own.extend([Item::Protect, Item::Multi]);
        let mut groups = vec![own];
        if !multi && let Some(g) = &self.game {
            let mut species = vec![Item::Dex];
            if g.has_parents(p) {
                species.push(Item::Parents);
            }
            groups.push(species);
        }
        if editable {
            groups.push(vec![Item::Delete]);
        }
        let count = groups.iter().map(Vec::len).sum();
        let focus: Vec<FocusHandle> = (0..count).map(|_| cx.focus_handle()).collect();
        let back = window.focused(cx);
        window.focus(&focus[0], cx);
        self.menu = Some(CardMenu {
            at,
            groups,
            focus,
            back,
            multi,
            born: std::time::Instant::now(),
        });
        cx.notify();
    }

    /// Open the menu for the selected pal by the keyboard, under the
    /// focused control.
    pub(super) fn open_card_menu_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = keys_ui::focused_bounds()
            .map(|b| point(b.left() + px(12.), b.bottom() - px(8.)))
            .unwrap_or_else(|| point(px(420.), px(200.)));
        self.open_card_menu(at, window, cx);
    }

    fn close_card_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(m) = self.menu.take()
            && let Some(back) = m.back
        {
            window.focus(&back, cx);
        }
        cx.notify();
    }

    fn choose(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        let multi = self.menu.as_ref().is_some_and(|m| m.multi);
        self.close_card_menu(window, cx);
        let id = self.data.as_ref().map(|s| s.pal().id.clone());
        match item {
            Item::Duplicate if multi => self.arrange(1, None),
            Item::Duplicate => self.panel = Panel::Duplicate(Draft::default()),
            Item::Move => self.arrange(0, None),
            Item::Protect => self.open_labels(),
            Item::Multi if multi => self.end_multi(),
            Item::Multi => self.start_multi(),
            Item::Dex => self.open_dex_at(id.map(|id| (pal_edit::dex::Cat::Pal, id)), cx),
            Item::Parents => {
                if let Some(id) = id {
                    self.open_parents(id, cx)
                }
            }
            Item::Delete => self.arrange(2, None),
        }
        cx.notify();
    }

    fn menu_key(&mut self, k: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.menu.as_ref() else { return };
        let now = m.focus.iter().position(|h| h.is_focused(window));
        let n = m.focus.len();
        let to = match k.keystroke.key.as_str() {
            "down" => Some(now.map_or(0, |i| (i + 1) % n)),
            "up" => Some(now.map_or(n - 1, |i| (i + n - 1) % n)),
            "home" => Some(0),
            "end" => Some(n - 1),
            "escape" | "tab" => {
                self.close_card_menu(window, cx);
                cx.stop_propagation();
                return;
            }
            "enter" | "space" => {
                if let Some(item) = now.and_then(|i| m.items().nth(i)) {
                    self.choose(item, window, cx);
                }
                cx.stop_propagation();
                return;
            }
            _ => None,
        };
        if let Some(to) = to {
            window.focus(&m.focus[to], cx);
        }
        // The menu keeps the keys while it is open.
        cx.stop_propagation();
    }

    /// The open menu, drawn above everything at its place.
    pub(super) fn card_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let m = self.menu.as_ref()?;
        let t = self.colors;
        let mut list = col().p_1().w(px(236.)).gap(px(1.));
        let mut k = 0;
        for (g, group) in m.groups.iter().enumerate() {
            if g > 0 {
                list = list.child(div().h(px(1.)).mx_1().my_1().bg(rgb(t.line)));
            }
            for &item in group {
                let ink = if item == Item::Delete { t.gold } else { t.fg };
                let keys = item.keys(m.multi);
                let label = item.label(m.multi);
                let handle = m.focus[k].clone();
                k += 1;
                list = list.child(
                    row()
                        .id(("card-menu", k))
                        .role(Role::MenuItem)
                        .aria_label(tr(if keys.is_empty() {
                            label.to_owned()
                        } else {
                            format!("{label}　{keys}")
                        }))
                        .track_focus(&handle)
                        .focus(|s| s.bg(rgb(t.soft)))
                        .focus_visible(keys_ui::ring)
                        .h(px(30.))
                        .px_2()
                        .gap_2()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(move |d| d.bg(rgb(t.soft)))
                        .child(item.icon().view(15., ink))
                        .child(txt(label, 13., ink).flex_1())
                        .when(!keys.is_empty(), |d| {
                            d.child(mono(keys, 11., glass::dim(t)))
                        })
                        .on_click(cx.listener(move |e, _, window, cx| e.choose(item, window, cx))),
                );
            }
        }
        let body = div()
            .id("card-menu")
            .role(Role::Menu)
            .aria_label(tr("個体の操作"))
            .occlude()
            .on_key_down(cx.listener(Self::menu_key))
            .on_mouse_down_out(cx.listener(|e, _, window, cx| e.close_card_menu(window, cx)))
            .child(list);
        let card = glass::card(t, None, m.born, window, div().child(body));
        Some(
            deferred(
                anchored()
                    .position(m.at)
                    .snap_to_window_with_margin(px(8.))
                    .child(card),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}
