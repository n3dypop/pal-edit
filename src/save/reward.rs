//! NPC reward records and their corresponding backpack transactions.
use super::{
    records::{RecordValues, name, read_text, word},
    *,
};

const GOALS: &str = "NPCAchivementRewardFlag";
const TRADES: &str = "NpcItemTradeFlag";
pub(super) const SECTION: &str = "NPC報酬";

struct Offer {
    key: String,
    threshold: i64,
    steps: usize,
    exchange: Exchange,
}

struct Series {
    title: &'static str,
    progress: Progress,
    offers: Vec<Offer>,
}

#[derive(Clone, Copy, Default)]
struct Progress {
    opened: i64,
    before: i64,
    after: i64,
}

impl Progress {
    fn check_opened(self, mode: Mode, title: &str, threshold: i64) -> Result<()> {
        ensure!(
            mode == Mode::Cheat || self.opened >= threshold,
            "Standard mode では読み込み時に条件を満たした報酬だけ受け取れます　{}　{} / {}",
            title,
            self.opened,
            threshold
        );
        Ok(())
    }
}

fn achievement_progress(
    values: &RecordValues,
    original: &RecordValues,
    opened: Option<&RecordValues>,
    known_boss: impl Fn(&str) -> bool,
    known_species: impl Fn(&str) -> bool,
) -> [Progress; 3] {
    let mut progress = [Progress::default(); 3];
    for (k @ (key, id), &value) in values {
        let before = original.get(k).copied().unwrap_or(value);
        let initial = opened.map_or(before, |rows| rows.get(k).copied().unwrap_or(0));
        match *key {
            "NormalBossDefeatFlag" if known_boss(id) && !id.starts_with("region_") => {
                progress[0].opened += initial;
                progress[0].before += before;
                progress[0].after += value;
            }
            "PalCaptureCount" if known_species(id) => {
                let flag = ("PaldeckUnlockFlag", id.clone());
                let registered = values.get(&flag);
                let prior = original.get(&flag).or(registered);
                if initial > 0 && opened.map_or(prior, |rows| rows.get(&flag)) == Some(&1) {
                    progress[1].opened += initial;
                    progress[2].opened += 1;
                }
                if before > 0 && prior == Some(&1) {
                    progress[1].before += before;
                    progress[2].before += 1;
                }
                if value > 0 && registered == Some(&1) {
                    progress[1].after += value;
                    progress[2].after += 1;
                }
            }
            _ => {}
        }
    }
    progress
}

// Supported rows grant exactly one deterministic stack. Reject extra items,
// lottery syntax, unknown suffixes or a different sequence of stages.
fn grant(d: &[u8], pos: &mut usize, last: bool) -> Option<((String, u32), usize)> {
    let text = read_text(d, pos)?;
    let steps = word(d, *pos)? as usize;
    let (item, amount) = text
        .strip_prefix("((")?
        .strip_suffix("))")?
        .split_once(',')?;
    if item.is_empty()
        || !item.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        || !amount.bytes().all(|b| b.is_ascii_digit())
        || steps != if last { 2 } else { 1 }
    {
        return None;
    }
    *pos += 4;
    let count = amount.parse().ok()?;
    (count > 0).then(|| ((item.to_string(), count), steps))
}

fn achievements(game: &Game, progress: [Progress; 3]) -> Option<Vec<Series>> {
    let (names, d) = game.assets.table("DT_AchivementRewardNPC").ok()?;
    if !names
        .iter()
        .any(|n| n == "PalRecordCountRewardData_DataAsset")
        || word(&d, 10)? != 26
    {
        return None;
    }
    let mut groups = vec![];
    let mut i = 14;
    for (index, (prefix, title, len)) in [
        ("BossDefeat", "ボス討伐", 6),
        ("PalCapture", "捕獲数", 10),
        ("PalDex", "図鑑登録", 10),
    ]
    .into_iter()
    .enumerate()
    {
        let mut offers = vec![];
        let mut previous = 0;
        for step in 1..=len {
            let key = name(&names, &d, i)?;
            if key != format!("{prefix}_{step}") {
                return None;
            }
            let offset = match d.get(i + 8..i + 10)? {
                [128, 9] if index == 0 && *d.get(i + 10)? == 2 => 11,
                [0, 9] if index != 0 && *d.get(i + 14)? as usize == index => 10,
                _ => return None,
            };
            let threshold = i64::from(word(&d, i + offset)?);
            if threshold <= previous {
                return None;
            }
            previous = threshold;
            i += 15;
            let (give, steps) = grant(&d, &mut i, step == len)?;
            offers.push(Offer {
                key,
                threshold,
                steps,
                exchange: Exchange {
                    take: None,
                    give,
                    display: false,
                },
            });
        }
        groups.push(Series {
            title,
            progress: progress[index],
            offers,
        });
    }
    (i + 4 == d.len()).then_some(groups)
}

fn cooking(game: &Game) -> Option<Vec<Series>> {
    let (names, d) = game.assets.table("DT_ItemRequestNPCData").ok()?;
    if !names.iter().any(|n| n == "PalCircumRequestData_DataAsset") || word(&d, 10)? != 11 {
        return None;
    }
    let mut offers = vec![];
    let mut i = 14;
    for step in 1..=10 {
        let key = name(&names, &d, i)?;
        if key != format!("FoodNPC_A_{step}") || d.get(i + 8..i + 11)? != [128, 11, 1] {
            return None;
        }
        let item = name(&names, &d, i + 11)?;
        let amount = word(&d, i + 19)?;
        if amount == 0 {
            return None;
        }
        i += 23;
        let (give, steps) = grant(&d, &mut i, step == 10)?;
        offers.push(Offer {
            key,
            threshold: step,
            steps,
            exchange: Exchange {
                display: false,
                take: Some((item, amount)),
                give,
            },
        });
    }
    // The extra trade cannot be issued by the editor. It still consumes
    // a bonus row if present in the player's delivery history.
    if name(&names, &d, i)? != "Pizza_1"
        || d.get(i + 8..i + 11)? != [0, 11, 1]
        || name(&names, &d, i + 11)? != "Baked_Berries"
        || word(&d, i + 19)? != 1
    {
        return None;
    }
    i += 23;
    read_text(&d, &mut i)?;
    (word(&d, i)? == 1 && i + 8 == d.len()).then_some(vec![Series {
        title: "料理の依頼",
        progress: Progress::default(),
        offers,
    }])
}

impl Document<'_> {
    // Read the opening image only when a Standard claim needs proof.
    // The active document can already contain earlier, unsaved applies.
    fn opening_records(&self) -> Result<RecordValues> {
        let files = self.world.files.as_ref().context("ワールドがありません")?;
        let path = files
            .players()
            .nth(self.player)
            .context("プレイヤーの保存先が不明です")?;
        let d = crate::save::codec::decode(&files.read_original(path)?)?;
        let (_, class, version) = Source::Player.schema();
        let top = gvas::open(&d, class)?;
        ensure!(
            top.integer(&d, "Version")? == version,
            "対象外のバージョンです"
        );
        let player = top
            .get("SaveData", "StructProperty:PalWorldPlayerSaveData")?
            .fields(&d)?;
        ensure!(
            player.guid(&d, "PlayerUId")? == self.world.profiles[self.player].user,
            "記録の所有者が一致しません"
        );
        let record = player
            .get(
                "RecordData",
                "StructProperty:PalLoggedinPlayerSaveDataRecordData",
            )?
            .fields(&d)?;
        let mut values = RecordValues::new();
        for (key, kind) in [
            ("NormalBossDefeatFlag", Kind::Flag),
            ("PalCaptureCount", Kind::Int),
            ("PaldeckUnlockFlag", Kind::Flag),
        ] {
            for row in rows(&d, &record, key, kind)? {
                values.insert((key, row.id.to_lowercase()), i64::from(row.value));
            }
        }
        Ok(values)
    }

    pub(super) fn rewards(
        &mut self,
        f: &Fields,
        values: &RecordValues,
        original: &RecordValues,
    ) -> Result<()> {
        let bosses = self.game.assets.bosses().ok();
        let prefix = format!("record/{GOALS}/");
        let opened = (self.mode == Mode::Normal
            && self.changes.keys().any(|k| k.starts_with(&prefix)))
        .then(|| self.opening_records())
        .transpose()?;
        let progress = achievement_progress(
            values,
            original,
            opened.as_ref(),
            |id| bosses.as_ref().is_some_and(|b| b.contains_key(id)),
            |id| self.game.assets.species_id(id).is_some(),
        );
        let meals = cooking(self.game);
        self.claims(f, TRADES, meals, "DT_ItemRequestNPCData")?;
        let (goals, table) = if bosses.is_some() {
            (achievements(self.game, progress), "DT_AchivementRewardNPC")
        } else {
            (None, "DT_BossSpawnerLoactionData")
        };
        self.claims(f, GOALS, goals, table)
    }

    fn claims(
        &mut self,
        f: &Fields,
        key: &str,
        series: Option<Vec<Series>>,
        table: &'static str,
    ) -> Result<()> {
        let known = series.as_ref().is_some_and(|s| !s.is_empty());
        if !known {
            self.experience.missing.push(table);
            self.add(
                SECTION,
                &format!("{key}/error"),
                if key == TRADES {
                    "料理依頼を保護中"
                } else {
                    "実績報酬を保護中"
                },
                format!("本体の表を確認できません　{table}"),
                "",
                Control::ReadOnly,
            )?;
        }
        let mut entries = rows(self.data, f, key, Kind::Flag)?
            .into_iter()
            .map(|e| (e.id.to_ascii_lowercase(), e))
            .collect::<BTreeMap<_, _>>();
        let existing = entries.len();
        let mut added = vec![];
        let mut n = 0;
        for group in series.into_iter().flatten() {
            let present = group
                .offers
                .iter()
                .map(|o| {
                    entries
                        .get(&o.key.to_ascii_lowercase())
                        .is_some_and(|e| e.value == 1)
                })
                .collect::<Vec<_>>();
            let done = present.iter().take_while(|&&v| v).count();
            let gap = present[done..].contains(&true);
            let next = if key == TRADES {
                let control = if gap || done == present.len() {
                    Control::ReadOnly
                } else {
                    number(done as i64, present.len() as i64)
                };
                self.add(
                    SECTION,
                    "foodNpc/step",
                    "料理の依頼・達成数",
                    if gap {
                        "受領履歴の順序が不明なため保護"
                    } else {
                        "指定段階まで料理を納品し、報酬と経験値を順に受取。個別指定と併用不可"
                    },
                    present.iter().filter(|&&v| v).count(),
                    control,
                )?
                .map(|v| v.parse::<usize>())
                .transpose()?
            } else {
                None
            };
            let mut skipped = false;
            for (index, offer) in group.offers.into_iter().enumerate() {
                let old = entries.remove(&offer.key.to_ascii_lowercase());
                let id = old.as_ref().map_or(&offer.key, |e| &e.id);
                let (item, qty) = &offer.exchange.give;
                let label = self.game.assets.item(item).unwrap_or_else(|| item.clone());
                let price = if let Some((food, count)) = &offer.exchange.take {
                    let recipe = self.game.assets.item(food).unwrap_or_else(|| food.clone());
                    format!("バッグから {recipe} {count} 個を納品")
                } else {
                    format!("照合済み {} / {}", group.progress.after, offer.threshold)
                };
                let (status, control) = if present[index] {
                    ("受取済み", Control::ReadOnly)
                } else if gap {
                    ("受領順が不明なため保護", Control::ReadOnly)
                } else {
                    ("順に受取", Control::Toggle)
                };
                let manual = self.add(
                    SECTION,
                    &format!("{key}/{id}"),
                    format!("{} {}　{label} {qty} 個", group.title, offer.threshold),
                    format!("{status}　{price}　報酬ID={item}"),
                    u8::from(present[index]),
                    control,
                )?;
                if !gap && index == done {
                    self.experience
                        .next
                        .push((self.entries.len() - 1, offer.steps));
                }
                ensure!(
                    next.is_none() || manual.is_none(),
                    "料理の依頼は達成数か個別のどちらかで指定してください"
                );
                if present[index] {
                    self.experience.received += offer.steps;
                    // Upgrades can reset boss counters independently. Preserve
                    // such history, but never introduce a new contradiction.
                    ensure!(
                        group.progress.before < offer.threshold
                            || group.progress.after >= offer.threshold,
                        "受取済みの報酬に必要な{}を下回ります　{} / {}",
                        group.title,
                        group.progress.after,
                        offer.threshold
                    );
                    continue;
                }
                if !next.is_some_and(|goal| index < goal) && manual.is_none() {
                    skipped = true;
                    continue;
                }
                ensure!(
                    !gap && !skipped,
                    "{} の報酬は順番に受け取ってください",
                    group.title
                );
                if key == GOALS {
                    group
                        .progress
                        .check_opened(self.mode, group.title, offer.threshold)?;
                }
                ensure!(
                    key == TRADES || group.progress.after >= offer.threshold,
                    "{}の達成条件が不足しています　{} / {}",
                    group.title,
                    group.progress.after,
                    offer.threshold
                );
                self.experience.steps.push(offer.steps);
                self.exchanges.push(offer.exchange);
                if let Some(entry) = old {
                    self.patch.replace(entry.span, vec![1]);
                } else {
                    added.extend(encoded(&offer.key));
                    added.push(1);
                    n += 1;
                }
            }
        }
        for (_, entry) in entries {
            let pizza = known && key == TRADES && entry.id.eq_ignore_ascii_case("Pizza_1");
            if entry.value == 1 {
                if pizza {
                    self.experience.received += 1;
                } else {
                    self.experience.unknown = true;
                }
            }
            self.add(
                SECTION,
                &format!("{key}/{}", entry.id),
                format!("受領履歴・{}", entry.id),
                if pizza {
                    "追加の交換履歴。NPC経験値の確認に使用"
                } else {
                    "本体の依頼・報酬を照合できないため保護"
                },
                entry.value,
                Control::ReadOnly,
            )?;
        }
        self.append_flags(f, key, existing, n, added)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_staged_capture_increase_does_not_qualify_a_standard_claim() {
        let count = ("PalCaptureCount", "pal".to_owned());
        let loaded =
            RecordValues::from([(count.clone(), 9), (("PaldeckUnlockFlag", "pal".into()), 1)]);
        let mut staged = loaded.clone();
        staged.insert(count.clone(), 10);
        for changed in [
            RecordValues::from([(count.clone(), 9)]),
            RecordValues::new(),
        ] {
            let [_, captures, dex] =
                achievement_progress(&staged, &changed, Some(&loaded), |_| true, |_| true);
            assert_eq!(captures.opened, 9);
            assert_eq!(captures.before, if changed.is_empty() { 10 } else { 9 });
            assert_eq!(captures.after, 10);
            assert_eq!(dex.opened, 1);
            assert!(captures.check_opened(Mode::Normal, "捕獲数", 10).is_err());
            assert!(captures.check_opened(Mode::Normal, "捕獲数", 9).is_ok());
            assert!(captures.check_opened(Mode::Cheat, "捕獲数", 10).is_ok());
        }
    }

    #[test]
    fn staged_flags_are_not_used_to_reconstruct_the_opening_dex_and_boss_counts() {
        let loaded = RecordValues::from([(("PalCaptureCount", "pal".into()), 12)]);
        let mut staged = loaded.clone();
        staged.insert(("PaldeckUnlockFlag", "pal".into()), 1);
        staged.insert(("NormalBossDefeatFlag", "boss".into()), 1);
        let progress = achievement_progress(
            &staged,
            &RecordValues::new(),
            Some(&loaded),
            |_| true,
            |_| true,
        );
        assert_eq!(progress.map(|p| p.opened), [0, 0, 0]);
        assert_eq!(progress.map(|p| p.before), [1, 12, 1]);
        assert_eq!(progress.map(|p| p.after), [1, 12, 1]);
    }
}
