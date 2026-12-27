//! Undo boundaries are mutations, never view changes or disk writes.
//! Store only affected rows for single or mass stat edits. Worlds share
//! immutable source buffers, but structural changes still have a smaller cap.
use super::*;
use std::collections::VecDeque;

/// A missing value means the original record, including its original audit.
/// The containing world is held stable between structural undo boundaries.
#[derive(Default)]
struct FieldDelta(BTreeMap<usize, Option<Stats>>);

impl FieldDelta {
    fn capture(edits: &Changes, ids: impl IntoIterator<Item = usize>) -> Self {
        Self(
            ids.into_iter()
                .map(|i| (i, edits.get(&i).cloned()))
                .collect(),
        )
    }

    fn swap(&mut self, edits: &mut Changes) {
        for (&i, value) in &mut self.0 {
            *value = match value.take() {
                Some(old) => edits.insert(i, old),
                None => edits.remove(&i),
            };
        }
    }
}

const EXTENDED_PENDING: &str =
    "Extended mode で適用した変更があります。変更を戻すか、保存して開き直してください";
const STANDARD_BLOCKED: &str =
    "Standard mode で許可されない変更があります。該当個体の変更を戻してください";

impl Session {
    pub(crate) fn check_mode(&self, mode: Mode) -> Result<()> {
        ensure!(mode == Mode::Cheat || !self.needs_cheat, EXTENDED_PENDING);
        Ok(())
    }

    pub(crate) fn check_standard(&self, game: Option<&Game>) -> Result<()> {
        self.check_mode(Mode::Normal)?;
        for (&i, st) in &self.edits {
            let g = game.context("本体の設定が必要です")?;
            ensure!(
                g.validate_change(&self.world, i, st, Mode::Normal).is_ok(),
                STANDARD_BLOCKED
            );
        }
        Ok(())
    }
}

enum Frame {
    Fields(FieldDelta, Option<usize>, usize, Option<&'static str>),
    World(Box<Session>),
}
#[derive(Default)]
pub(super) struct Timeline {
    past: VecDeque<Frame>,
    future: VecDeque<Frame>,
    initial: Option<Arc<World>>,
}
impl Timeline {
    pub(crate) fn start(world: &Arc<World>) -> Self {
        Self {
            initial: Some(world.clone()),
            ..Self::default()
        }
    }
    pub(crate) fn fields(&mut self, s: &Session, ids: impl IntoIterator<Item = usize>) {
        self.named_fields(s, ids, None);
    }

    pub(crate) fn named_fields(
        &mut self,
        s: &Session,
        ids: impl IntoIterator<Item = usize>,
        action: Option<&'static str>,
    ) {
        let delta = FieldDelta::capture(&s.edits, ids);
        if !delta.0.is_empty() {
            self.record(Frame::Fields(delta, s.selection(), s.player, action));
        }
    }

    pub(crate) fn next_label(&self, redo: bool) -> String {
        let title = pal_edit::i18n::text(if redo { "やり直す" } else { "元に戻す" });
        let stack = if redo { &self.future } else { &self.past };
        match stack.back() {
            Some(Frame::Fields(delta, _, _, Some(action))) => format!(
                "{title} · {} · {}",
                pal_edit::i18n::text(action),
                pal_edit::i18n::text(&format!("{} 体", delta.0.len()))
            ),
            _ => title,
        }
    }
    pub(crate) fn snapshot(&mut self, s: Session) {
        self.record(Frame::World(Box::new(s)))
    }
    fn record(&mut self, f: Frame) {
        self.future.clear();
        self.past.push_back(f);
        if self.past.len() > 128 {
            self.past.pop_front();
        }
        if self
            .past
            .iter()
            .filter(|x| matches!(x, Frame::World(_)))
            .count()
            > 12
        {
            while let Some(Frame::Fields(..)) = self.past.pop_front() {}
        }
    }
    pub(crate) fn available(&self, redo: bool) -> usize {
        if redo {
            self.future.len()
        } else {
            self.past.len()
        }
    }
}
impl Editor {
    /// Discard to the originally verified in-memory world. A reload from
    /// disk would both lose the redo boundary and accept an external write.
    pub(crate) fn discard_structural(&mut self, cx: &mut Context<Self>) {
        let (Some(s), Some(g), Some(initial)) =
            (&self.data, self.game.clone(), self.timeline.initial.clone())
        else {
            return;
        };
        let dir = s.dir.clone();
        let player = s.player;
        let grid = s.grid.clone();
        let key = s.selection().map(|i| s.world.pal_key(&s.world.pals[i]));
        self.run(
            cx,
            "元に戻す",
            move || {
                let mut next = Session::from_world(Some(&g), &dir, (*initial).clone(), false)?;
                next.player = player.min(next.world.players.len().saturating_sub(1));
                next.grid = grid;
                let focus = key.and_then(|k| next.world.find_pal(k));
                Ok((next, focus))
            },
            |e, (mut next, focus)| {
                let Some(old) = e.data.take() else { return };
                next.initial = old.initial.clone();
                e.timeline.snapshot(old);
                e.data = Some(next);
                e.panel = Panel::Roster;
                e.settings_cache = None;
                e.expire_tabs();
                e.filter.clear();
                e.resume_roster(focus);
                e.notice = "変更を破棄しました".into()
            },
        )
    }
    pub(super) fn time_step(&mut self, redo: bool) {
        if self.busy || self.filter.naming {
            return;
        }
        let (Some(s), Some(g)) = (&mut self.data, &self.game) else {
            return;
        };
        let action_label = self.timeline.next_label(redo);
        let h = &mut self.timeline;
        let (src, dst) = if redo {
            (&mut h.future, &mut h.past)
        } else {
            (&mut h.past, &mut h.future)
        };
        // A mode change must not turn Undo/Redo into another way to
        // commit an Extended-only world or field change. Preserve the
        // frame on refusal so it can still be used in Extended mode.
        if self.mode == Mode::Normal
            && let Some(frame) = src.back()
        {
            let valid = match frame {
                Frame::World(old) => old.check_standard(Some(g)).is_ok(),
                Frame::Fields(delta, ..) => delta.0.iter().all(|(&i, value)| {
                    value
                        .as_ref()
                        .is_none_or(|st| g.validate_change(&s.world, i, st, Mode::Normal).is_ok())
                }),
            };
            if !valid {
                self.warn(STANDARD_BLOCKED.into());
                return;
            }
        }
        let Some(frame) = src.pop_back() else { return };
        let mut previous = None;
        match frame {
            Frame::World(mut old) => {
                std::mem::swap(s, &mut *old);
                dst.push_back(Frame::World(old));
            }
            Frame::Fields(mut delta, focus, player, action) => {
                previous = focus.map(|i| (i, s.stats(i).clone()));
                delta.swap(&mut s.edits);
                for &i in delta.0.keys() {
                    let issues = match s.edits.get(&i) {
                        Some(st) => g.audit(&s.world.pals[i], st).issues,
                        None => s.original_issues.get(&i).cloned().unwrap_or_default(),
                    };
                    if issues.is_empty() {
                        s.issues.remove(&i);
                    } else {
                        s.issues.insert(i, issues);
                    }
                }
                dst.push_back(Frame::Fields(delta, s.selection(), s.player, action));
                s.player = player;
                s.selection_active = focus.is_some();
                if let Some(i) = focus {
                    s.selected = i;
                }
            }
        }
        s.summary_validation.get_mut().clear();
        s.generation = Arc::new(());
        s.marked.clear();
        s.multi = false;
        let id = s.selection();
        self.expire_tabs();
        self.settings_cache = None;
        self.panel = Panel::Roster;
        self.report = Report::default();
        self.preset_view = None;
        self.resolve = None;
        self.filter.clear();
        self.warning = false;
        if let Some(i) = id {
            self.reveal(i);
            if let Some((id, old)) = previous
                && id == i
                && let Some(s) = self.data.as_ref()
                && &old != s.current()
            {
                self.effects
                    .history_change(i, &old, s.current(), self.animate);
            }
        }
        self.notice = action_label;
    }
}

#[cfg(test)]
mod tests {
    use super::{Changes, FieldDelta, Stats};
    use pal_edit::save::Training;

    fn stats(level: u8) -> Stats {
        Stats {
            training: Training {
                nickname: String::new(),
                gender: String::new(),
                rank: 1,
                progress: 0,
                souls: [0; 4],
                awakened: false,
                sealed: false,
                work: Default::default(),
                friendship: 0,
                favorite: 0,
                health: 0,
                hunger: 0,
                sick: None,
            },
            level: Some(level),
            exp: None,
            iv: [None; 3],
            passives: vec![],
            learned: vec![],
            equipped: vec![],
        }
    }

    #[test]
    fn mixed_changes_round_trip_without_replacing_other_records() {
        let mut edits = Changes::from([(7, stats(8)), (12, stats(5)), (35, stats(1))]);
        let mut delta = FieldDelta::capture(&edits, [7, 7, 9, 12]);
        assert_eq!(delta.0.len(), 3);
        edits.insert(7, stats(10));
        edits.insert(9, stats(15));
        edits.remove(&12);
        edits.insert(35, stats(6));
        let after = edits.clone();
        delta.swap(&mut edits);
        assert_eq!(
            edits,
            Changes::from([(7, stats(8)), (12, stats(5)), (35, stats(6))])
        );
        delta.swap(&mut edits);
        assert_eq!(edits, after);
    }
}
