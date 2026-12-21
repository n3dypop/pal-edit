//! Moving Pals by dragging. A Pal picked up anywhere it shows (the party
//! list, the grid of any place) can be dropped on any slot of any place:
//! on an empty slot it moves there, on another Pal the two change places,
//! and on a place's tab, a base's number or the party list it takes that
//! place's first free slot. The move is the same checked transaction as
//! 移動・入替, so it can be undone with 直前の一括操作を戻す.
use super::*;
use pal_edit::save::transfer::{Operation, Order};

/// The Pal being dragged.
pub(crate) struct PalDrag {
    grab: Point<Pixels>,
    name: SharedString,
    picture: Option<Arc<RenderImage>>,
    theme: Palette,
    born: std::time::Instant,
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
        if !matches!(self.panel, Panel::Roster) || self.game.is_none() {
            return card;
        }
        let drag = PalDragData {
            id: i,
            name: s.labels[i].clone().into(),
            picture: s.icons[i].clone(),
            theme: self.colors,
        };
        // GPUI draws the dragged view from where the card was grabbed; the
        // view pads itself by that much to sit beside the pointer instead.
        card.on_drag(drag, |d, grab, _, cx| {
            cx.new(|_| PalDrag {
                grab,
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
        let t = self.colors;
        target
            .drag_over::<PalDragData>(move |style, _, _, _| {
                style.border_color(rgb(t.fg)).bg(rgb(t.soft))
            })
            .on_drop(cx.listener(move |e, d: &PalDragData, _, cx| {
                e.drop_pal(d.id, spot, cx);
                cx.stop_propagation();
            }))
    }

    /// Moves Pal `id` (and, with several chosen, every chosen Pal) to `spot`.
    fn drop_pal(&mut self, id: usize, spot: Spot, cx: &mut Context<Self>) {
        let (Some(s), Some(game)) = (self.data.as_ref(), self.game.clone()) else {
            return;
        };
        if self.busy || !matches!(self.panel, Panel::Roster) {
            return;
        }
        let pal = &s.world.pals[id];
        if pal.location == spot.location && (spot.slot == 0 || pal.slot == spot.slot) {
            return;
        }
        let selected = if s.multi && s.marked.contains(&id) {
            s.selected_ids()
        } else {
            vec![id]
        };
        let occupant = (spot.slot > 0)
            .then(|| {
                s.world.pals.iter().position(|p| {
                    s.visible(p) && p.location == spot.location && p.slot == spot.slot
                })
            })
            .flatten();
        let name = if selected.len() == 1 {
            s.labels[id].clone()
        } else {
            format!("{} 体", selected.len())
        };
        let swap = occupant.filter(|_| selected.len() == 1);
        let desc = match swap {
            Some(other) => format!("{name} と{}を入れ替え", s.labels[other]),
            None if spot.slot > 0 && occupant.is_none() => {
                format!("{name} を{} {} 番へ移動", place(spot.location), spot.slot)
            }
            None => format!("{name} を{}へ移動", place(spot.location)),
        };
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
                return self.warn(format!(
                    "拠点 {n} の解放済みの枠は {open} 枠です　拠点レベルを上げると増えます"
                ));
            }
        }
        if swap.is_none() {
            let free = s
                .world
                .targets(&game, s.player)
                .iter()
                .find(|t| t.location == spot.location)
                .map_or(0, |t| t.free.len());
            if free < selected.len() {
                return self.warn(format!(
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
        let world = s.world.clone();
        let edits = s.edits.clone();
        let dir = s.dir.clone();
        let mode = self.mode;
        self.run(
            cx,
            "移動先の枠と所属を照合しています…",
            move || {
                let (next, focus) = world.transfer(&game, mode, &edits, order)?;
                Ok((Session::from_world(Some(&game), &dir, next, false)?, focus))
            },
            move |e, (next, focus)| e.finish_action(next, focus, desc.into()),
        );
    }
}

/// What travels with the drag.
#[derive(Clone)]
pub(crate) struct PalDragData {
    id: usize,
    name: SharedString,
    picture: Option<Arc<RenderImage>>,
    theme: Palette,
}
