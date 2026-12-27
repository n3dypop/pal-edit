//! The on-screen review and the exported journal share one formatter.
use super::*;

impl Session {
    pub(super) fn journal_edits(&self, game: &Game) -> Option<JournalEntry> {
        if self.edits.is_empty() {
            return None;
        }
        let details = self
            .edits
            .keys()
            .map(|&i| {
                let p = &self.world.pals[i];
                Detail::new(
                    "",
                    format!(
                        "{}　{} / {}",
                        self.labels[i],
                        place(p.location),
                        self.world.slot_text(p)
                    ),
                    self.edit_summary(game, i, true),
                )
            })
            .collect::<Vec<_>>();
        Some(JournalEntry {
            title: format!("個体の編集・複製　{} 体", self.edits.len()),
            details: details.into(),
        })
    }

    pub(super) fn edit_summary(&self, g: &Game, i: usize, full: bool) -> Vec<Change> {
        let s = self;
        let p = &s.world.pals[i];
        let st = s.stats(i);
        let base = &p.stats;
        let mut changes = training_ui::summary(g, &base.training, &st.training);
        if i >= s.world.original_count() {
            let from = &s.world.pals[s.world.origin(i)];
            changes.push(Change::note(format!(
                "複製元　{} / {}",
                place(from.location),
                s.world.slot_text(from)
            )));
            changes.push(Change::note(format!(
                "{}　個体値（攻撃 / 防御 / HP）{} / {} / {}",
                gender_name(&st.training.gender),
                value(st.iv[1]),
                value(st.iv[2]),
                value(st.iv[0])
            )));
        }
        if i >= s.world.original_count() {
            for id in &st.passives {
                changes.push(Change::Add {
                    what: "パッシブ".into(),
                    name: g.name(id, true),
                    skill: Some((id.clone(), true)),
                });
            }
        }
        if st.level != base.level {
            changes.push(Change::set("Lv.", value(base.level), value(st.level)));
        }
        if st.exp != base.exp {
            changes.push(Change::set(
                "EXP",
                base.exp.unwrap_or(0),
                st.exp.unwrap_or(0),
            ));
        }
        for (j, attr) in TALENTS {
            if st.iv[j] != base.iv[j] {
                changes.push(Change::set(
                    format!("個体値 {attr}"),
                    value(base.iv[j]),
                    value(st.iv[j]),
                ));
            }
        }

        for f in [Field::Passive, Field::Equipped, Field::Learned] {
            let (old, new) = (f.values(base), f.values(st));
            if old == new {
                continue;
            }
            let passive = f == Field::Passive;
            for (added, a, b) in [(false, old, new), (true, new, old)] {
                for id in a.iter().filter(|id| !b.contains(id)) {
                    let (what, name) = (f.title().to_owned(), g.name(id, passive));
                    let skill = Some((id.clone(), passive));
                    changes.push(if added {
                        Change::Add { what, name, skill }
                    } else {
                        Change::Remove { what, name, skill }
                    });
                }
            }
            if reordered(old, new) {
                let names = |ids: &[String]| {
                    ids.iter()
                        .enumerate()
                        .map(|(n, id)| {
                            let name = g.name(id, passive);
                            if full {
                                format!("{} {name}", n + 1)
                            } else {
                                name
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("・")
                };
                if full || new.len() <= 5 {
                    changes.push(Change::set(
                        format!("{}の順序", f.title()),
                        names(old),
                        names(new),
                    ));
                } else {
                    let count = old.iter().zip(new).filter(|(a, b)| a != b).count()
                        + old.len().abs_diff(new.len());
                    changes.push(Change::note(format!(
                        "{}の順序　{count} 枠を変更",
                        f.title()
                    )));
                }
            }
        }

        changes
    }
}

impl Editor {
    pub(super) fn save_history(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.data.as_ref() else {
            return;
        };
        let Some(path) = FileDialog::new()
            .add_filter(
                pal_edit::i18n::text("変更履歴（名前や設定値を含みます）"),
                &["json"],
            )
            .set_file_name("pal-changes.json")
            .save_file()
        else {
            return;
        };
        let mut events = s.journal.clone();
        if let Some(game) = self.game.as_ref() {
            events.extend(s.journal_edits(game));
        }
        let world = s.world.clone();
        let edits = s.edits.clone();
        self.run(
            cx,
            "変更履歴を保存しています…",
            move || world.export_history(&path, &edits, &events),
            |e, ()| e.notice = "読み込み後の操作と変更内訳をJSONに保存しました".into(),
        );
    }
}

fn reordered(old: &[String], new: &[String]) -> bool {
    old.iter()
        .filter(|id| new.contains(id))
        .ne(new.iter().filter(|id| old.contains(id)))
}
#[cfg(test)]
mod order_tests {
    use super::reordered;
    #[test]
    fn order_in_the_intersection_matters() {
        let ids = |v: &str| v.chars().map(|c| c.to_string()).collect::<Vec<_>>();
        assert!(!reordered(&ids("ABC"), &ids("ABD")));
        assert!(reordered(&ids("ABC"), &ids("BAD")));
        assert!(!reordered(&ids("AB"), &ids("CAB")));
        assert!(reordered(&ids("AB"), &ids("BCA")));
    }
}
