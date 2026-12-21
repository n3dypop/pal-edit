//! Bring Pals back to full fullness and SAN (and HP in cheat mode), one at
//! a time from the detail sheet or all at once from the toolbar.
use super::*;

impl Editor {
    /// Whether the selected Pal's saved bars are short of full. HP counts
    /// only in cheat mode, as the save gate restores it only there.
    pub(super) fn needs_restore(&self, s: &Session, i: usize) -> bool {
        let p = &s.world.pals[i];
        let Some(g) = &self.game else {
            return false;
        };
        if !matches!(
            p.location,
            Location::Party | Location::Box | Location::Camp(_)
        ) || !s.world.may_edit(s.player, p)
        {
            return false;
        }
        let v = p.vitals;
        let food = g.food(p).0;
        let hp = self.mode == Mode::Cheat
            && v.hp
                .zip(g.pal_stats(p, s.stats(i)))
                .is_some_and(|(hp, sheet)| hp / 1000 < sheet[0].total);
        hp || v.sanity.is_some_and(|x| x < 100)
            || v.stomach
                .zip(food)
                .is_some_and(|(now, max)| i64::from(now) < max as i64)
    }

    /// Restore one Pal (`Some` index) or every Pal in reach (`None`).
    pub(super) fn restore(&mut self, only: Option<usize>, cx: &mut Context<Self>) {
        let (Some(game), Some(s)) = (&self.game, &self.data) else {
            return;
        };
        let hp = if self.mode == Mode::Cheat {
            "HP・満腹度・SAN"
        } else {
            "満腹度・SAN（HP は Extended mode のみ）"
        };
        if only.is_none()
            && !confirm(&format!(
                "手持ちパル・パルボックス・同じギルドの拠点にいるパルの{hp}を最大まで回復しますか？\n戦闘不能の蘇生と病気の治療は Extended mode で行います。\n保存までは「変更」で取り消せます。"
            ))
        {
            return;
        }
        let game = game.clone();
        let world = s.world.clone();
        let edits = s.edits.clone();
        let labels = s.labels.clone();
        let mode = self.mode;
        let dir = s.dir.clone();
        let player = s.player;
        let focus = s
            .world
            .pals
            .get(only.unwrap_or(s.selected))
            .map(|p| (p.player, p.location, p.slot));
        self.run(
            cx,
            "回復できる個体と最大値を確認しています…",
            move || {
                let base = if edits.is_empty() {
                    world.clone()
                } else {
                    Arc::new(world.materialize(&game, mode, &edits)?)
                };
                let (next, n) = base.restore_pals(player, &game, mode, only)?;
                let details: Vec<Detail> = base
                    .pals
                    .iter()
                    .zip(&next.pals)
                    .enumerate()
                    .filter(|(_, (a, b))| a.vitals != b.vitals)
                    .map(|(i, (a, b))| {
                        let (x, y) = (a.vitals, b.vitals);
                        let mut changes = vec![];
                        let show = |v: Option<i64>| v.map_or("-".into(), |v| v.to_string());
                        if x.hp != y.hp {
                            changes.push(Change::set(
                                "HP",
                                show(x.hp.map(|h| h / 1000)),
                                show(y.hp.map(|h| h / 1000)),
                            ));
                        }
                        if x.stomach != y.stomach {
                            changes.push(Change::set(
                                "満腹度",
                                show(x.stomach.map(i64::from)),
                                show(y.stomach.map(i64::from)),
                            ));
                        }
                        if x.sanity != y.sanity {
                            changes.push(Change::set(
                                "SAN",
                                show(x.sanity.map(i64::from)),
                                show(y.sanity.map(i64::from)),
                            ));
                        }
                        let name = labels.get(i).cloned().unwrap_or_default();
                        Detail::new(
                            "",
                            format!("{name}　{} {} 番", place(a.location), a.slot),
                            changes,
                        )
                    })
                    .collect();
                let entry = JournalEntry {
                    title: format!("パルを回復　{n} 体"),
                    details: details.into(),
                };
                let selected = next
                    .pals
                    .iter()
                    .position(|p| Some((p.player, p.location, p.slot)) == focus);
                Ok((
                    Session::from_world(Some(&game), &dir, next, false)?,
                    selected,
                    entry,
                ))
            },
            move |e, (next, selected, entry)| e.finish_action(next, selected, entry),
        );
    }
}
