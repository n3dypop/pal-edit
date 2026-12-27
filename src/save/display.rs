//! Requests to show a summoned Pal. The save retains the request flag, not
//! the selected individual's ID. Never remove, transfer or edit the Pal.
#[path = "display_table.rs"]
mod table;
use super::*;
use crate::save::{Location, Pal, files, player::quests::display_journal, roster};
use std::path::Path;

pub(super) const SECTION: &str = "パルを見せる依頼";
const FLAGS: &str = "PalDisplayNPCDataTableProgress";
const TALKS: &str = "NPCTalkCountMap";
const ORDER: &str = "order";

// Accepting the initial conversation consumes no XP. Keep its option
// independent of the reward cursor and remove stale presentation prompts.
pub(super) fn restrict(entry: &mut Setting, reason: &str) {
    if entry.section == SECTION
        && let Control::Choice(list) = &mut entry.control
    {
        std::sync::Arc::make_mut(list).retain(|(v, _)| v == "0" || v == ORDER);
        let status = if entry.value == "0" && list.iter().any(|(v, _)| v == ORDER) {
            "初回受注のみ可能"
        } else {
            entry.control = Control::ReadOnly;
            "提示不可"
        };
        let rest = entry.detail.split_once('　').map_or("", |(_, s)| s);
        entry.detail = format!("{status}　{reason}　{rest}");
    } else {
        entry.control = Control::ReadOnly;
        entry.detail = format!("{reason}　{}", entry.detail);
    }
}

pub(super) fn result<'a>(key: &str, value: &'a str) -> &'a str {
    if key.starts_with("record/PalDisplayNPCDataTableProgress/") && value.len() == 32 {
        "1"
    } else {
        value
    }
}

fn matches_request(p: &Pal, player: usize, species: &str, g: &Game) -> bool {
    if p.location != Location::Party
        || p.player != Some(player)
        || !p.editable
        || p.npc.is_some()
        || !(1..=5).contains(&p.slot)
    {
        return false;
    }
    let id = p.id.strip_prefix("BOSS_").unwrap_or(&p.id);
    id.eq_ignore_ascii_case(species)
        && g.assets
            .species_id(&p.id)
            .is_some_and(|s| s.eq_ignore_ascii_case(species))
}

// Re-open the serialized slots before awarding anything. In particular, an
// ID supplied by a caller cannot stand in for an absent or downed party Pal.
pub(super) fn verify_party(
    w: &World,
    player: usize,
    selected: &[usize],
    updates: &Updates,
) -> Result<()> {
    let d = w.setting_read(updates, Path::new(files::LEVEL))?;
    let parsed = roster::parse(&d, &w.profiles, true)?;
    let mut used = HashSet::new();
    for index in selected {
        let p = &w.pals[*index];
        let (row, actual) = parsed
            .pals
            .iter()
            .enumerate()
            .find(|(_, v)| v.instance == p.instance)
            .context("提示する個体が見つかりません")?;
        ensure!(
            used.insert(p.instance)
                && actual.player == Some(player)
                && actual.location == Location::Party
                && actual.editable
                && actual.id == p.id
                && actual.slot == p.slot
                && actual.npc.is_none(),
            "提示する個体の所有者・手持ち枠が一致しません"
        );
        let f = &parsed.layouts[row].fields;
        let hp = f
            .get("Hp", "StructProperty:FixedPoint64")?
            .fields(&d)?
            .get("Value", "Int64Property")?
            .value(&d)?;
        ensure!(i64::from_le_bytes(hp) > 0, "戦闘不能のパルは提示できません");
    }
    Ok(())
}

impl Document<'_> {
    pub(super) fn display_requests(&mut self, fields: &Fields, save: &Fields) -> Result<isize> {
        let mut flags = rows(self.data, fields, FLAGS, Kind::Flag)?
            .into_iter()
            .map(|r| (r.id.to_ascii_lowercase(), r))
            .collect::<BTreeMap<_, _>>();
        let existing = flags.len();
        let mut added = vec![];
        let mut n = 0;
        let talks = rows(self.data, fields, TALKS, Kind::Int)?
            .into_iter()
            .map(|r| (r.id.to_ascii_uppercase(), r))
            .collect::<BTreeMap<_, _>>();
        let mut new_talks = vec![];
        let mut spoken = 0;
        let mut delta = 0;
        let areas = table::areas(self.game);
        let mut state = display_journal(self.data, save);
        match areas {
            Err(err) => {
                self.experience.missing.push("DT_PalDisplayNPCData");
                self.add(
                    SECTION,
                    "palDisplay/error",
                    "提示依頼を保護中",
                    format!("{err:#}"),
                    "",
                    Control::ReadOnly,
                )?;
            }
            Ok(areas) => {
                // The journal borrows quest IDs until all area transitions are
                // flushed. A missing or legacy journal cannot grant a reward.
                let mut journal = state.as_mut();
                for area in &areas {
                    let first = self.entries.len();
                    let complete = area
                        .requests
                        .iter()
                        .map(|r| {
                            flags
                                .get(&r.id.to_ascii_lowercase())
                                .is_some_and(|e| e.value == 1)
                        })
                        .collect::<Vec<_>>();
                    let done = complete.iter().take_while(|&&v| v).count();
                    let talk = talks.get(&area.flow);
                    let count = talk.map_or(0, |e| e.value);
                    let active = if complete[done..].contains(&true) {
                        Err(anyhow::anyhow!("受領履歴の順序が不明です"))
                    } else {
                        match &journal {
                            Ok(j) => j.ordered(&area.quest, done, complete.len(), count),
                            Err(e) => Err(anyhow::anyhow!("{e:#}")),
                        }
                    };
                    if let Ok(ordered) = &active {
                        self.display_state
                            .insert(area.letter, (done, *ordered, count));
                    }
                    for (i, r) in area.requests.iter().enumerate() {
                        let entry = flags.remove(&r.id.to_ascii_lowercase());
                        if complete[i] {
                            self.experience.received += r.steps;
                        }
                        let mut choices = self
                            .world
                            .pals
                            .iter()
                            .enumerate()
                            .filter(|(_, p)| matches_request(p, self.player, &r.species, self.game))
                            .collect::<Vec<_>>();
                        let present = !choices.is_empty();
                        choices.retain(|(_, p)| p.vitals.hp.is_some_and(|hp| hp > 0));
                        choices.sort_by_key(|(_, p)| p.slot);
                        let order = i == 0 && matches!(active, Ok(false));
                        let species = self
                            .game
                            .assets
                            .character(&r.species, None)
                            .unwrap_or_else(|| r.species.clone());
                        let title = format!(
                            "{}1　{}/{}　{}",
                            area.letter,
                            i + 1,
                            complete.len(),
                            species
                        );
                        let ready = done == i && active.is_ok();
                        let value = if complete[i] {
                            "1"
                        } else if i == 0 && matches!(active, Ok(true)) {
                            ORDER
                        } else {
                            "0"
                        };
                        let status = if let Err(e) = &active {
                            format!("保護中　{e:#}")
                        } else if complete[i] {
                            "受領済み".into()
                        } else if !ready {
                            "前の依頼から順に進めてください".into()
                        } else if self.mode != Mode::Cheat {
                            "受注と提示は Extended mode 専用".into()
                        } else if choices.is_empty() && present {
                            if order {
                                "初回受注可能。提示には HP が残っている個体が必要です".into()
                            } else {
                                "提示には HP が残っている個体が必要です".into()
                            }
                        } else if choices.is_empty() && order {
                            "初回受注可能。提示には対象のパルを手持ちに入れてください".into()
                        } else if choices.is_empty() {
                            "対象のパルを手持ちに入れてください".into()
                        } else if order {
                            "個体を選ぶと初回受注と提示をまとめて記録".into()
                        } else {
                            "手持ちから提示する個体を選んでください".into()
                        };
                        let control = if ready
                            && self.mode == Mode::Cheat
                            && (order || !choices.is_empty())
                        {
                            let mut list = vec![(
                                value.to_owned(),
                                if value == ORDER {
                                    "受注済み・提示しない"
                                } else {
                                    "未選択"
                                }
                                .to_string(),
                            )];
                            if order {
                                list.push((ORDER.into(), "最初の会話で依頼を受ける".into()))
                            }
                            for (_, p) in &choices {
                                let nick = &p.stats.training.nickname;
                                let label = if nick.is_empty() { &species } else { nick };
                                list.push((
                                    p.selection_id(),
                                    format!(
                                        "手持ち {}　{}　Lv.{}",
                                        p.slot,
                                        label,
                                        p.stats.level.unwrap_or(1)
                                    ),
                                ));
                            }
                            Control::Choice(list.into())
                        } else {
                            Control::ReadOnly
                        };
                        let rewards = r
                            .rewards
                            .iter()
                            .map(|(id, qty)| {
                                format!(
                                    "{} {qty} 個",
                                    self.game.assets.item(id).unwrap_or_else(|| id.clone())
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("、");
                        let ids = r
                            .rewards
                            .iter()
                            .map(|(id, _)| id.as_str())
                            .collect::<Vec<_>>()
                            .join(",");
                        if ready {
                            self.experience.next.push((first + i, r.steps));
                        }
                        let detail = format!(
                            "{status}　会話と進行の再現には推定を含みます　{rewards}　対象ID={}　報酬ID={ids}",
                            r.species
                        );
                        let Some(change) = self.add(
                            SECTION,
                            &format!("{FLAGS}/{}", r.id),
                            title,
                            detail,
                            value,
                            control,
                        )?
                        else {
                            continue;
                        };
                        ensure!(
                            ready && self.mode == Mode::Cheat,
                            "提示済み、または未対応の依頼です"
                        );
                        let j = journal.as_mut().map_err(|e| anyhow::anyhow!("{e:#}"))?;
                        let mut increment = 0;
                        if order {
                            j.order(&area.quest);
                            increment += 1;
                        }
                        if change != ORDER {
                            let (index, _) = choices
                                .iter()
                                .find(|(_, p)| p.selection_id() == change)
                                .context("提示できる手持ちのパルを選んでください")?;
                            self.presented.push(*index);
                            if let Some(old) = entry {
                                self.patch.replace(old.span, vec![1]);
                            } else {
                                added.extend(encoded(&r.id));
                                added.push(1);
                                n += 1;
                            }
                            self.exchanges.extend(r.rewards.iter().map(|give| Exchange {
                                take: None,
                                give: give.clone(),
                                display: true,
                            }));
                            self.experience.steps.push(r.steps);
                            if i + 1 == complete.len() {
                                j.complete(&area.quest);
                            }
                            increment += 1;
                        }
                        let updated = count
                            .checked_add(increment)
                            .context("会話の記録が上限を超えます")?;
                        self.display_state.insert(
                            area.letter,
                            (done + usize::from(change != ORDER), true, updated),
                        );
                        if let Some(talk) = talk {
                            self.patch
                                .replace(talk.span.clone(), updated.to_le_bytes().to_vec());
                        } else {
                            new_talks.extend(encoded(&area.flow));
                            new_talks.extend(updated.to_le_bytes());
                            spoken += 1;
                        }
                    }
                }
                if let Ok(j) = state {
                    delta = j.write(self.data, save, &mut self.patch)?;
                }
            }
        }
        for entry in flags.into_values() {
            if entry.value == 1 {
                self.experience.unknown = true;
            }
            self.add(
                STATS,
                &format!("{FLAGS}/{}", entry.id),
                format!("パルを見せる依頼・{}", entry.id),
                "本体の依頼と照合できないため保護",
                entry.value,
                Control::ReadOnly,
            )?;
        }
        self.append_flags(fields, FLAGS, existing, n, added)?;
        self.append_records(fields, TALKS, Kind::Int, talks.len(), spoken, new_talks)?;
        Ok(delta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_xp_still_allows_one_initial_conversation() {
        let mut row = Setting {
            category: None,
            section: SECTION.into(),
            key: String::new(),
            name: String::new(),
            detail: "prompt　details　対象ID=test".into(),
            value: "0".into(),
            control: Control::Choice(
                ["0", ORDER, "party"]
                    .map(|v| (v.into(), v.into()))
                    .to_vec()
                    .into(),
            ),
        };
        restrict(&mut row, "empty");
        assert!(matches!(&row.control, Control::Choice(c) if c.len()==2 && c[1].0==ORDER));
        assert!(!row.detail.contains("prompt"));
        assert!(row.detail.ends_with("details　対象ID=test"));
        row.value = ORDER.into();
        restrict(&mut row, "empty");
        assert!(matches!(row.control, Control::ReadOnly));
    }
}
