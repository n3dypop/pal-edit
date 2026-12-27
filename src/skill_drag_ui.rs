//! Rearrange an existing array in place. Removing and relearning a move
//! could also remove the corresponding equipment or a whole set of skills.
use super::*;

pub(super) struct SkillList {
    source: PalTarget,
    stats: Stats,
}

impl SkillList {
    pub(super) fn new(s: &Session, mode: Mode) -> Arc<Self> {
        Arc::new(Self {
            source: PalTarget::new(s, s.selected, mode),
            stats: s.current().clone(),
        })
    }

    pub(super) fn current(&self, s: &Session, mode: Mode) -> bool {
        s.selection() == Some(self.source.id)
            && self.source.current(s, mode)
            && s.current() == &self.stats
    }
}

#[derive(Clone)]
pub(super) struct SkillDrag {
    pub(super) list: Arc<SkillList>,
    pub(super) field: Field,
    pub(super) index: usize,
}

impl SkillDrag {
    fn accepts(&self, field: Field, to: Option<usize>) -> bool {
        let values = field.values(&self.list.stats);
        let Some(id) = self.field.values(&self.list.stats).get(self.index) else {
            return false;
        };
        if to.is_some_and(|i| i >= values.len()) {
            return false;
        }
        if self.field == field {
            return to.is_some_and(|i| i != self.index);
        }
        if self.field != Field::Learned || field != Field::Equipped {
            return false;
        }
        if let Some(i) = values.iter().position(|v| v.eq_ignore_ascii_case(id)) {
            return to.is_some_and(|target| target != i);
        }
        to.is_some() || values.len() < field.limit()
    }
}

struct Preview {
    name: String,
    origin: Point<Pixels>,
    theme: Palette,
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div()
            .pl(self.origin.x + px(10.))
            .pt(self.origin.y + px(8.))
            .child(glass::still(
                t,
                None,
                row()
                    .font(sans())
                    .gap_1()
                    .px_2()
                    .py_1()
                    .max_w(px(225.))
                    .child(Icon::Grip.view(14., glass::dim(t)))
                    .child(bold(self.name.clone(), 13., t.fg).truncate()),
            ))
    }
}

impl Editor {
    /// Clicking the same grip twice cancels. A destination in the same
    /// list uses the drag path, including its checks and undo boundary.
    pub(super) fn skill_grip(
        &self,
        drag: SkillDrag,
        skill: &str,
        t: Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let picked = self
            .interaction
            .picked_skill
            .as_ref()
            .filter(|p| p.field == drag.field);
        let (icon, label) = match picked {
            Some(p) if p.index == drag.index => (Icon::Close, "キャンセル"),
            Some(p) if p.index < drag.index => (Icon::ArrowDown, "移動先"),
            Some(_) => (Icon::ArrowUp, "移動先"),
            None => (Icon::Grip, "クリックで移動元と移動先を選択"),
        };
        let selected = picked.is_some_and(|p| p.index == drag.index);
        let hint = format!(
            "{}　{} · {}",
            pal_edit::i18n::text(label),
            drag.index + 1,
            skill
        );
        act(
            ("skill-pick", drag.field as usize * 4096 + drag.index),
            cx,
            move |e, _| {
                if !e
                    .data
                    .as_ref()
                    .is_some_and(|s| drag.list.current(s, e.mode))
                {
                    return;
                }
                if let Some(from) = e
                    .interaction
                    .picked_skill
                    .take()
                    .filter(|p| p.field == drag.field)
                {
                    if from.index != drag.index {
                        e.drop_skill(&from, drag.field, Some(drag.index));
                    }
                } else {
                    e.interaction.picked_skill = Some(drag.clone());
                }
            },
        )
        .size(px(24.))
        .aria_selected(selected)
        .aria_label(hint.clone())
        .when(selected, |d| d.bg(rgb(t.fg)))
        .when(!selected, |d| d.hover(move |d| d.bg(rgb(t.hover))))
        .child(icon.view(16., if selected { t.surface } else { t.dim }))
        .hint(t, hint)
    }

    pub(super) fn skill_source(&self, body: Div, drag: SkillDrag) -> Stateful<Div> {
        let theme = self.colors;
        let kind = drag.field;
        let id = &kind.values(&drag.list.stats)[drag.index];
        let name = self
            .game
            .as_ref()
            .map_or_else(|| id.clone(), |g| g.name(id, kind == Field::Passive));
        let active = self.interaction.drag.clone();
        body.id(("skill-source", kind as usize * 4096 + drag.index))
            .cursor_move()
            .on_drag(drag, move |d, origin, _, cx| {
                active.replace(Some(interaction::DragSource::Skill(d.list.clone())));
                cx.new(|_| Preview {
                    name: name.clone(),
                    origin,
                    theme,
                })
            })
    }

    pub(super) fn skill_target(
        &self,
        area: Stateful<Div>,
        field: Field,
        to: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.colors;
        area.can_drop(move |value, _, _| {
            value
                .downcast_ref::<SkillDrag>()
                .is_some_and(|d| d.accepts(field, to))
        })
        .drag_over::<SkillDrag>(move |style, _, _, _| {
            style
                .bg(rgb(t.drop_bg))
                .border_color(rgb(t.border_hover))
                .shadow(vec![
                    lighting::glow(t.fg, 0.14, 7., 0.).inset(),
                    BoxShadow::new(px(0.), px(-1.5), rgb(t.fg).into()).inset(),
                ])
        })
        .on_drop(cx.listener(move |e, drag: &SkillDrag, _, cx| {
            e.interaction.drag.take();
            e.drop_skill(drag, field, to);
            cx.notify();
        }))
    }

    /// Swaps a skill with the one above it.
    pub(super) fn move_skill_up(&mut self, field: Field, j: usize) {
        let Some(s) = &self.data else {
            return;
        };
        let mut next = s.current().clone();
        let values = match field {
            Field::Passive => &mut next.passives,
            Field::Equipped => &mut next.equipped,
            Field::Learned => &mut next.learned,
        };
        if j == 0 || j >= values.len() {
            return;
        }
        values.swap(j - 1, j);
        self.change(next);
    }

    fn drop_skill(&mut self, drag: &SkillDrag, field: Field, to: Option<usize>) {
        if self.busy || !drag.accepts(field, to) {
            return;
        }
        let Some(s) = &self.data else {
            return;
        };
        if !drag.list.current(s, self.mode)
            || self.game.is_none()
            || !s.world.may_edit(s.player, s.pal())
            || (self.mode == Mode::Normal && cheat_only(s.pal()))
        {
            return self.warn("個体または編集条件が変わりました。ドラッグし直してください".into());
        }
        let mut next = s.current().clone();
        let mut from = drag.index;
        if drag.field != field {
            let id = &next.learned[from];
            let Some(slot) = next
                .equipped
                .iter()
                .position(|v| v.eq_ignore_ascii_case(id))
            else {
                // Use the same eligibility and combination checks as the picker.
                return self.choose_skill(Field::Equipped, to, id);
            };
            from = slot;
        }
        let Some(to) = to else {
            return;
        };
        let values = match field {
            Field::Passive => &mut next.passives,
            Field::Equipped => &mut next.equipped,
            Field::Learned => &mut next.learned,
        };
        let value = values.remove(from);
        values.insert(to, value);
        self.change(next);
        if !self.warning && from != to {
            self.notice = format!("{}  {} → {}", tr("位置"), from + 1, to + 1);
        }
    }

    pub(super) fn scroll_skills(
        &mut self,
        ev: &DragMoveEvent<SkillDrag>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cursor = ev.event.position;
        if !ev.bounds.contains(&cursor) {
            return;
        }
        let top = cursor.y - ev.bounds.top();
        let bottom = ev.bounds.bottom() - cursor.y;
        let edge = px(40.);
        let delta = if top < edge {
            (edge - top) * 0.4
        } else if bottom < edge {
            (bottom - edge) * 0.4
        } else {
            return;
        };
        let scroll = &self.detail_scroll;
        let mut offset = scroll.offset();
        offset.y = (offset.y + delta).clamp(-scroll.max_offset().y, px(0.));
        scroll.set_offset(offset);
        cx.notify();
    }
}
