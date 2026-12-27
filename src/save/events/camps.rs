use super::*;
use std::{ops::Range, sync::Arc};

struct Rescue {
    camp: String,
    pal: String,
    label: String,
    name_bytes: Range<usize>,
    size_offset: usize,
    level: i64,
    level_bytes: Range<usize>,
}
impl Rescue {
    fn setting(&self) -> String {
        format!("rescue/{}", self.camp)
    }
    fn choice_at(&self, camp: &str) -> String {
        format!("{camp}/{}/{}", self.pal, self.level)
    }
    fn choice(&self) -> (String, String) {
        (
            self.choice_at(&self.camp),
            format!("{}　{} Lv.{}", self.camp, self.label, self.level),
        )
    }
}

impl Events<'_> {
    pub(super) fn enemy_camps(&mut self, wd: &Fields) -> Result<()> {
        let d = self.d;
        let Some(outer) =
            wd.optional("EnemyCampSaveData", "StructProperty:PalEnemyCampSaveData")?
        else {
            return Ok(());
        };
        let camps = outer.fields(d)?;
        let Some(tag) = camps.optional(
            "EnemyCampStatusMap",
            "MapProperty:NameProperty:StructProperty",
        )?
        else {
            return Ok(());
        };
        let (n, mut r) = tag.map(d)?;
        let mut available = Vec::new();
        let mut seen = HashSet::new();
        for ordinal in 1..=n {
            let key = r.string()?;
            ensure!(seen.insert(key.to_lowercase()), "野営地IDが重複しています");
            let f = r.fields()?;
            let name = f.get("RewardPalId", "NameProperty")?;
            let pal = name.text(d)?;
            let level = f.get("RewardPalLevel", "IntProperty")?;
            let cur = i32::from_le_bytes(level.value(d)?) as i64;
            let status = |id| f.get(id, "BoolProperty").map(|t| t.flag);
            let label = self.game.assets.character(&pal, None);
            let fresh = status("bIsSpawned")?
                && !status("bIsEnemyAllDead")?
                && !status("bIsClear")?
                && !status("bRewardReceived")?
                && f32::from_le_bytes(f.get("ElapsedTime", "FloatProperty")?.value(d)?) == -1.
                && f.get("ClearDate", "StructProperty:DateTime")?
                    .value::<8>(d)?
                    == [0; 8];
            let supported = fresh
                && label.is_some()
                && key != "None"
                && self
                    .game
                    .learn
                    .growth
                    .contains_key(&pal.to_ascii_lowercase())
                && (1..=80).contains(&cur);
            let desc = if supported {
                format!("{key}　種族と救出履歴を維持。Extended mode 専用")
            } else {
                format!("{key}　進行中・報酬未設定・所属不明")
            };
            let control = if supported && self.mode == Mode::Cheat {
                if f.map.len() == 10
                    && [key.as_str(), pal.as_str()].iter().all(|s| {
                        !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                    })
                {
                    available.push(Rescue {
                        camp: key.clone(),
                        pal,
                        level: cur,
                        label: label.clone().context("救出対象が不明です")?,
                        name_bytes: name.body.clone(),
                        size_offset: name.size_offset,
                        level_bytes: level.body.clone(),
                    });
                }
                numeric(1, 80, 1)
            } else {
                Control::ReadOnly
            };
            if let Some(v) = self.field(
                format!("camp/{key}"),
                format!(
                    "野営地 {ordinal}・{} のレベル",
                    label.as_deref().unwrap_or("救出対象なし")
                ),
                desc,
                cur,
                control,
            )? {
                self.out
                    .patch
                    .replace(level.body.clone(), (v as i32).to_le_bytes().to_vec());
            }
        }
        r.done()?;
        if (2..=1024).contains(&available.len()) {
            self.exchanges(&available)?;
        }
        Ok(())
    }

    // A selection exchanges two complete (species, level) records. No reward
    // can be duplicated and no cleared camp is used as a source.
    fn exchanges(&mut self, rows: &[Rescue]) -> Result<()> {
        let candidates = Arc::new(rows.iter().map(Rescue::choice).collect::<Vec<_>>());
        let mut claimed = HashSet::new();
        let delta = self.out.patch.delta;
        for a in rows {
            let field = Setting {
                category: None,
                section: "野外イベント".into(),
                key: a.setting(),
                name: format!("野営地 {}・救出パルの交換", a.camp),
                value: a.choice_at(&a.camp),
                detail: concat!(
                    "Extended mode 専用。選んだ野営地どうしで、救出するパルの種族とレベルを入れ替えます。",
                    "相手側の指定は不要です。進行・宝箱は維持。"
                )
                .into(),
                control: Control::Choice(candidates.clone()),
            };
            let selected = self.changes.get(&field.key);
            self.out.entries.push(field);
            let Some(value) = selected else {
                continue;
            };
            let index = candidates
                .iter()
                .position(|(key, _)| key == value)
                .context("交換先が変更されたか、救出済みです")?;
            let b = &rows[index];
            ensure!(
                a.camp != b.camp && (a.level != b.level || a.pal != b.pal),
                "交換するパルが同じです"
            );
            for (dst, src) in [(a, b), (b, a)] {
                ensure!(
                    claimed.insert(&dst.camp)
                        && !self.changes.contains_key(&format!("camp/{}", dst.camp)),
                    "野営地 {} の交換と他の交換またはレベル変更が重複しています",
                    dst.camp
                );
                self.out.patch.replace(
                    dst.name_bytes.clone(),
                    self.d[src.name_bytes.clone()].to_vec(),
                );
                self.out.patch.length(
                    dst.size_offset,
                    dst.name_bytes.len(),
                    src.name_bytes.len() as isize - dst.name_bytes.len() as isize,
                )?;
                self.out.patch.replace(
                    dst.level_bytes.clone(),
                    self.d[src.level_bytes.clone()].to_vec(),
                );
                self.out
                    .swapped
                    .insert(dst.setting(), src.choice_at(&dst.camp));
            }
        }
        ensure!(
            self.out.patch.delta == delta,
            "交換後の野営地データ長が一致しません"
        );
        Ok(())
    }
}
