//! Moving Pals by dragging. A Pal picked up anywhere it shows (the party
//! list, the grid of any place) can be dropped on any slot of any place:
//! on an empty slot it moves there, on another Pal the two change places,
//! and on a place's tab, a base's number or the party list it takes that
//! place's first free slot. The move is the same checked transaction as
//! 移動・入替, so it can be undone with 直前の一括操作を戻す.
use super::*;
use std::{cell::Cell, rc::Rc};
type Hover = Rc<Cell<Option<(Point<Pixels>, Icon)>>>;
use pal_edit::save::transfer::{Operation, Order};

/// The Pal being dragged.
pub(crate) struct PalDrag {
    grab: Point<Pixels>,
    name: SharedString,
    picture: Option<Arc<RenderImage>>,
    theme: Palette,
    born: std::time::Instant,
    hover: Hover,
}

impl Render for PalDrag {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let face = row()
            .size(px(34.))
            .flex_none()
            .justify_center()
            .rounded_full()
            .bg(rgb(t.avatar))
            .border_1()
            .border_color(rgb(t.ring));
        let face = match &self.picture {
            Some(p) => face.child(img(p.clone()).size(px(32.)).rounded_full()),
            None => face,
        };
        let body = row()
            .font(sans())
            .gap_2()
            .pl_1()
            .pr_3()
            .py_1()
            .max_w(px(240.))
            .child(face)
            .children(
                self.hover
                    .get()
                    .filter(|(p, _)| *p == window.mouse_position())
                    .map(|(_, icon)| {
                        row().gap_1().child(icon.view(16., t.fg)).child(txt(
                            match icon {
                                Icon::CircleCross => "変更なし",
                                Icon::LockClosed => "要確認",
                                Icon::ArrowLeftArrowRight => "移動・入替",
                                _ => "移動",
                            },
                            12.,
                            t.fg,
                        ))
                    }),
            )
            .child(bold(self.name.clone(), 13., t.fg).truncate());
        // Picked up under the pointer, a little to its lower right.
        div()
            .pl(self.grab.x + px(14.))
            .pt(self.grab.y + px(12.))
            .child(glass::card(t, None, self.born, window, body))
    }
}

/// Where a dropped Pal goes: a place and its slot (one-based), or 0 for
/// the place's first free slot.
#[derive(Clone, Copy)]
pub(super) struct Spot {
    pub(super) location: Location,
    pub(super) slot: u32,
}

impl Editor {
    /// `card` (Pal `i`) made something to pick up and drag.
    pub(super) fn pal_source(&self, card: Stateful<Div>, s: &Session, i: usize) -> Stateful<Div> {
        // Moving checks the game's tables, so it needs the game.
        if self.interaction.destination.is_some()
            || !matches!(self.panel, Panel::Roster)
            || self.game.is_none()
        {
            return card;
        }
        let active = self.interaction.drag.clone();
        let drag = PalDragData {
            source: PalTarget::new(s, i, self.mode),
            selection: self.interaction.marked.clone(),
            hover: Rc::default(),
            name: s.labels[i].clone().into(),
            picture: s.icons[i].clone(),
            theme: self.colors,
        };
        // GPUI draws the dragged view from where the card was grabbed; the
        // view pads itself by that much to sit beside the pointer instead.
        card.on_drag(drag, move |d, grab, _, cx| {
            active.replace(Some(interaction::DragSource::Pal(Box::new(d.clone()))));
            cx.new(|_| PalDrag {
                grab,
                hover: d.hover.clone(),
                name: d.name.clone(),
                picture: d.picture.clone(),
                theme: d.theme,
                born: std::time::Instant::now(),
            })
        })
    }

    /// `target` made a place to drop a Pal on, sending it to `spot`.
    pub(super) fn pal_target<E>(&self, target: E, spot: Spot, cx: &mut Context<Self>) -> E
    where
        E: InteractiveElement + Styled,
    {
        self.pane_target(target, spot, None, cx)
    }

    pub(super) fn pane_target<E>(
        &self,
        target: E,
        spot: Spot,
        side: Option<roster_ui::Side>,
        cx: &mut Context<Self>,
    ) -> E
    where
        E: InteractiveElement + Styled,
    {
        let t = self.colors;
        let editor = cx.weak_entity();
        target
            .drag_over::<PalDragData>(move |style, drag, w, app| {
                let hint = editor
                    .upgrade()
                    .and_then(|editor| editor.read(app).move_hint(drag, spot));
                let same = editor
                    .upgrade()
                    .and_then(|ed| {
                        ed.read(app).data.as_ref().map(|s| {
                            s.world.pals.get(drag.source.id).is_some_and(|p| {
                                p.location == spot.location
                                    && (p.slot == spot.slot || spot.slot == 0)
                            })
                        })
                    })
                    .unwrap_or(false);
                drag.hover.set(Some((
                    w.mouse_position(),
                    hint.unwrap_or(if same {
                        Icon::CircleCross
                    } else {
                        Icon::LockClosed
                    }),
                )));
                if hint.is_some() {
                    style
                        .border_color(rgb(t.fg))
                        .bg(rgb(t.soft))
                        .shadow(lighting::inside_light(t))
                } else {
                    style.cursor_not_allowed()
                }
            })
            .on_drop(cx.listener(move |e, d: &PalDragData, _, cx| {
                if d.current(e) {
                    e.drop_pal(d.source.id, spot, side, cx);
                }
                e.interaction.drag.take();
                cx.stop_propagation();
            }))
    }

    pub(super) fn cancel_destination(&mut self) {
        self.interaction.destination = None;
        if self.notice == "移動先を選択中。Escで中止" {
            self.notice.clear();
        }
    }
    pub(super) fn pick_destination(
        &mut self,
        spot: Spot,
        side: Option<roster_ui::Side>,
        cx: &mut Context<Self>,
    ) {
        let Some((source, selection)) = self.interaction.destination.take() else {
            return;
        };
        self.cancel_destination();
        let (Some(s), Some(game)) = (&self.data, &self.game) else {
            return;
        };
        if !source.current(s, self.mode) || selection.as_deref() != s.multi.then_some(&s.marked) {
            self.warn("要確認".into());
            return;
        }
        let (order, swap) = match prepare_move(s, game, source.id, spot) {
            Ok(Some(plan)) => plan,
            Ok(None) => return,
            Err(err) => return self.warn(err),
        };
        let action = if swap.is_some() {
            "移動・入替"
        } else {
            "移動"
        };
        let label = swap.map_or_else(
            || format!("{} / {}", tr(place(spot.location)), spot.slot),
            |i| s.pal_at(i),
        );
        if confirm(&format!(
            "{}\n{} → {}",
            tr(action),
            s.target_name(&order.selected),
            label
        )) {
            self.drop_pal(source.id, spot, side, cx);
        }
    }

    /// Moves Pal `id` (and, with several chosen, every chosen Pal) to `spot`.
    fn drop_pal(
        &mut self,
        id: usize,
        spot: Spot,
        side: Option<roster_ui::Side>,
        cx: &mut Context<Self>,
    ) {
        let (Some(s), Some(game)) = (self.data.as_ref(), self.game.clone()) else {
            return;
        };
        if self.busy || !matches!(self.panel, Panel::Roster) {
            return;
        }
        let (order, swap) = match prepare_move(s, &game, id, spot) {
            Ok(Some(plan)) => plan,
            Ok(None) => return,
            Err(reason) => return self.warn(reason),
        };
        let name = s.target_name(&order.selected);
        let desc = match swap {
            Some(other) => format!("{name} と{}を入れ替え", s.pal_at(other)),
            None if order.first > 0 => {
                format!("{name} を{} {} 番へ移動", place(spot.location), order.first)
            }
            None => format!("{name} を{}へ移動", place(spot.location)),
        };
        let world = s.world.clone();
        let edits = s.edits.clone();
        let dir = s.dir.clone();
        let mode = self.mode;
        self.run(
            cx,
            "移動先の枠と所属を照合しています…",
            move || Session::transfer_checked(&world, &game, mode, &edits, order, &dir),
            move |e, (next, focus)| {
                // Follow the destination only after the transfer is validated.
                if let (Some(side), Some(s)) = (side, &mut e.data) {
                    s.grid.activate(side);
                }
                e.complete_action(next, focus, desc.into(), true)
            },
        );
    }
}

/// What travels with the drag.
#[derive(Clone)]
pub(crate) struct PalDragData {
    source: PalTarget,
    selection: Option<Rc<BTreeSet<usize>>>,
    hover: Hover,
    name: SharedString,
    picture: Option<Arc<RenderImage>>,
    theme: Palette,
}

impl PalDragData {
    pub(super) fn current(&self, e: &Editor) -> bool {
        !e.busy
            && matches!(e.panel, Panel::Roster)
            && e.data.as_ref().is_some_and(|s| {
                self.source.current(s, e.mode)
                    && self.selection.as_deref() == s.multi.then_some(&s.marked)
            })
    }
}
impl Editor {
    /// Only preview slot and route feasibility. The transfer still revalidates
    /// the materialized world and every changed file after the drop.
    fn move_hint(&self, d: &PalDragData, spot: Spot) -> Option<Icon> {
        if !d.current(self) {
            return None;
        }
        let s = self.data.as_ref()?;
        let game = self.game.as_ref()?;
        let (order, swap) = prepare_move(s, game, d.source.id, spot).ok()??;
        s.world
            .check_move(game, self.mode, &order)
            .then_some(if swap.is_some() {
                Icon::ArrowLeftArrowRight
            } else {
                Icon::ArrowUp
            })
    }
}

/// The hover hint and the drop use the same selection, destination,
/// occupancy and capacity rules. A drop on the source is a no-op.
fn prepare_move(
    s: &Session,
    game: &Game,
    id: usize,
    spot: Spot,
) -> std::result::Result<Option<(Order, Option<usize>)>, String> {
    if spot.location == Location::Global && s.world.storage(spot.location, s.player).is_none() {
        return Err("このセーブにグローバルパルボックスがありません".into());
    }
    let Some(pal) = s.world.pals.get(id) else {
        return Ok(None);
    };
    if pal.location == spot.location && (spot.slot == 0 || pal.slot == spot.slot) {
        return Ok(None);
    }
    let selected = if s.multi && s.marked.contains(&id) {
        s.selected_ids()
    } else {
        vec![id]
    };
    if selected.iter().any(|&i| i >= s.world.pals.len()) {
        return Ok(None);
    }
    let occupant = (spot.slot > 0)
        .then(|| {
            s.world
                .pals
                .iter()
                .position(|p| s.visible(p) && p.location == spot.location && p.slot == spot.slot)
        })
        .flatten();
    let swap = occupant.filter(|_| selected.len() == 1);
    if let Location::Camp(n) = spot.location
        && let Some(cap) = game
            .camp_caps()
            .zip(s.world.camp_level(n))
            .and_then(|(caps, level)| caps.get(level).copied())
    {
        let at_camp = || s.world.pals.iter().filter(|p| p.location == spot.location);
        let here = at_camp().count();
        // A world whose settings let more Pals work keeps them usable.
        let open = at_camp()
            .map(|p| p.slot as usize)
            .max()
            .unwrap_or(0)
            .max(here)
            .max(cap);
        let coming = selected
            .iter()
            .filter(|&&i| s.world.pals[i].location != spot.location)
            .count();
        if spot.slot as usize > open || (swap.is_none() && here + coming > open) {
            return Err(format!(
                "拠点 {n} の解放済みの枠は {open} 枠です。空きのある拠点を選んでください"
            ));
        }
    }
    if let Some(reason) = s
        .world
        .storage(spot.location, s.player)
        .and_then(|storage| storage.problem.as_ref())
    {
        return Err(reason.clone());
    }
    if swap.is_none() {
        let free = s
            .world
            .targets(game, s.player)
            .iter()
            .find(|t| t.location == spot.location)
            .map_or(0, |t| t.free.len());
        if free < selected.len() {
            if selected.len() > 1 {
                return Err(format!(
                    "{}に空きが足りません。複数の個体は空き枠に順に移動します",
                    place(spot.location)
                ));
            }
            return Err(format!(
                "{}に空きが足りません　パルの上に落とすと入れ替えます",
                place(spot.location)
            ));
        }
    }
    let order = Order {
        player: s.player,
        selected,
        operation: Operation::Move,
        destination: spot.location,
        // Several Pals dropped on a taken slot fill the free slots instead.
        first: if occupant.is_some() && swap.is_none() {
            0
        } else {
            spot.slot
        },
    };
    Ok(Some((order, swap)))
}
