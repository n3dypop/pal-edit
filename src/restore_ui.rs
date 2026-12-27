//! Bring Pals back to full fullness and SAN (and HP in cheat mode), one at
//! a time from the detail sheet or all at once from the command palette.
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
        let state = &s.stats(i).training;
        let treatment = self.mode == Mode::Cheat
            && (matches!(state.health, 1 | 2)
                || (state.health == 3 && g.estimated_hp(p).is_some())
                || state.sick.is_some_and(|i| i < 7)
                || (matches!(state.hunger, 1 | 2)
                    && v.stomach
                        .zip(food)
                        .is_some_and(|(now, max)| i64::from(now) <= max as i64)));
        treatment
            || hp
            || v.sanity.is_some_and(|x| x < 100)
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
                "手持ちパル・パルボックス・同じギルドの拠点にいるパルの{hp}を最大まで回復しますか？\n蘇生と負傷・空腹・病気の治療は Extended mode で行います。\n保存までは「変更」で取り消せます。"
            ))
        {
            return;
        }
        let game = game.clone();
        let world = s.world.clone();
        let edits = s.edits.clone();
        let mode = self.mode;
        let dir = s.dir.clone();
        let player = s.player;
        let focus = only
            .or_else(|| s.selection())
            .and_then(|i| s.world.pals.get(i))
            .map(|p| world.pal_key(p));
        self.run(
            cx,
            "回復できる個体と最大値を確認しています…",
            move || {
                let base = if edits.is_empty() {
                    world.clone()
                } else {
                    Arc::new(world.materialize(&game, mode, &edits)?)
                };
                let target = only
                    .map(|_| {
                        focus
                            .and_then(|key| base.find_pal(key))
                            .context("編集後の個体を特定できません")
                    })
                    .transpose()?;
                let (next, n) = base.restore_pals(player, &game, mode, target)?;
                let selected = focus.and_then(|key| next.find_pal(key));
                let next = Session::from_world(Some(&game), &dir, next, false)?;
                let before: BTreeMap<_, _> = base
                    .pals
                    .iter()
                    .filter(|p| {
                        matches!(
                            p.location,
                            Location::Party | Location::Box | Location::Camp(_)
                        )
                    })
                    .map(|p| (base.pal_key(p), p))
                    .collect();
                let details: Vec<Detail> = next
                    .world
                    .pals
                    .iter()
                    .enumerate()
                    .filter_map(|(i, b)| {
                        let a = *before.get(&next.world.pal_key(b))?;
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
                        let (old, new) = (&a.stats.training, &b.stats.training);
                        use pal_edit::save::{HEALTHS, HUNGERS, SICKNESSES};
                        let condition = |key: Option<&str>| {
                            key.map_or_else(
                                || "なし".to_string(),
                                |key| {
                                    game.ui_text(&format!("COMMON_CONDITION_NAME_{key}"))
                                        .unwrap_or(key)
                                        .to_owned()
                                },
                            )
                        };
                        for (title, a, b) in [
                            (
                                "負傷",
                                HEALTHS.get(old.health as usize).filter(|_| old.health != 0),
                                HEALTHS.get(new.health as usize).filter(|_| new.health != 0),
                            ),
                            (
                                "空腹",
                                HUNGERS.get(old.hunger as usize).filter(|_| old.hunger != 0),
                                HUNGERS.get(new.hunger as usize).filter(|_| new.hunger != 0),
                            ),
                            (
                                "病気",
                                old.sick.and_then(|i| SICKNESSES.get(i as usize)),
                                new.sick.and_then(|i| SICKNESSES.get(i as usize)),
                            ),
                        ] {
                            if a != b {
                                changes.push(Change::set(
                                    title,
                                    condition(a.copied()),
                                    condition(b.copied()),
                                ));
                            }
                        }
                        if changes.is_empty() {
                            return None;
                        }
                        let name = &next.labels[i];
                        Some(Detail::new(
                            "",
                            format!("{name}　{} {} 番", place(a.location), a.slot),
                            changes,
                        ))
                    })
                    .collect();
                let entry = JournalEntry {
                    title: format!("パルを回復　{n} 体"),
                    details: details.into(),
                };
                Ok((next, selected, entry))
            },
            move |e, (next, selected, entry)| e.finish_action(next, selected, entry),
        );
    }
}
