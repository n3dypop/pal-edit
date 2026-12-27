use super::*;
use anyhow::bail;
use std::collections::HashMap;

const VALUES: &[(&str, &str, Kind, &str)] = &[
    ("TowerBossDefeatFlag", "塔ボス討伐", Kind::Flag, ACH),
    ("TowerBossDefeatCount", "塔の勝利数", Kind::Int, ACH),
    ("NormalBossDefeatFlag", "ボス討伐", Kind::Flag, ACH),
    ("RaidBossDefeatCount", "レイド勝利数", Kind::Int, ACH),
    ("SpecificBossDefeatFlag", "特殊ボス撃破", Kind::Int, ACH),
    ("ArenaSoloClearCount", "アリーナ勝利数", Kind::Int, ACH),
    ("PalRankupCount", "濃縮回数", Kind::Int, ACH),
    ("PalCaptureCount", "捕獲数", Kind::Int, STATS),
    ("PalCaptureBonusCount", "捕獲ボーナス", Kind::Int, STATS),
    ("PalButcherCount", "解体数", Kind::Int, STATS),
    ("PaldeckUnlockFlag", "図鑑解放", Kind::Flag, STATS),
    ("RelicPossessNumMap", "所持レリック", Kind::EnumInt, STATS),
    ("NoteObtainForInstanceFlag", "手記取得", Kind::Flag, STATS),
    (
        "ItemPickupObtainForInstanceFlag",
        "拾得記録",
        Kind::Flag,
        STATS,
    ),
    ("CraftItemCount", "作成数", Kind::Int, STATS),
    ("NPCTalkCountMap", "会話回数", Kind::Int, STATS),
    ("InvokeNPCNetworkEventMap", "NPCイベント", Kind::Flag, STATS),
    ("FishingCountMap", "釣果", Kind::Int, STATS),
    ("UnlockedWorldMapFlags", "地図解放", Kind::Flag, MAP),
    (
        "FastTravelPointUnlockFlag",
        "ファストトラベル",
        Kind::Flag,
        MAP,
    ),
    ("AreaBarrierUnlockFlags", "結界解放", Kind::Flag, MAP),
];

pub(super) fn word(d: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        d.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

pub(super) fn name(names: &[String], d: &[u8], i: usize) -> Option<String> {
    let stem = names.get(word(d, i)? as usize)?;
    let index = word(d, i + 4)?;
    Some(if index == 0 {
        stem.clone()
    } else {
        format!("{stem}_{}", index - 1)
    })
}

fn regions(g: &Game) -> Option<BTreeMap<String, String>> {
    let (names, d) = g.assets.table("DT_WorldMapAreaData").ok()?;
    let mut result = BTreeMap::new();
    let n = word(&d, 10)? as usize;
    if n > 1000 || 14 + 18 * n + 4 != d.len() {
        return None;
    }
    let labels = labels(g, "DT_WorldMap_Common_Text", 20).unwrap_or_default();
    for i in (14..d.len() - 4).step_by(18) {
        if d[i + 8..i + 10] != [0, 3] {
            return None;
        }
        let key = name(&names, &d, i)?;
        let text = name(&names, &d, i + 10)?;
        result.insert(
            key.clone(),
            labels.get(&text.to_lowercase()).cloned().unwrap_or(key),
        );
    }
    (result.len() == n).then_some(result)
}

pub(super) fn read_text(data: &[u8], offset: &mut usize) -> Option<String> {
    let count = word(data, *offset)? as i32;
    *offset += 4;
    if count.unsigned_abs() > 4096 {
        return None;
    }
    let size = if count < 0 { -count * 2 } else { count } as usize;
    let bytes = data.get(*offset..*offset + size)?;
    *offset += size;
    if count < 0 {
        let raw = bytes
            .strip_suffix(&[0, 0])?
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .collect::<Vec<_>>();
        String::from_utf16(&raw).ok()
    } else {
        Some(
            std::str::from_utf8(bytes.strip_suffix(&[0])?)
                .ok()?
                .to_owned(),
        )
    }
}

pub(super) fn labels(g: &Game, stem: &str, header: usize) -> Option<BTreeMap<String, String>> {
    let (names, d) = g.assets.table(stem).ok()?;
    let mut result = BTreeMap::new();
    let mut i = header + 4;
    let n = word(&d, header)?;
    if n > 10000 {
        return None;
    }
    for _ in 0..n {
        let key = name(&names, &d, i)?;
        if d.get(i + 8..i + 15)? != [0, 3, 0, 0, 0, 0, 0] {
            return None;
        }
        i += 15;
        read_text(&d, &mut i)?;
        read_text(&d, &mut i)?;
        let title = read_text(&d, &mut i)?;
        if !title.trim().is_empty() {
            result.insert(key.to_lowercase(), title);
        }
    }
    if i + 4 != d.len() {
        return None;
    }
    crate::save::player::tables::translate(g, stem, &mut result);
    Some(result)
}

// Capture events count the first positive capture of a tribe with a
// positive index on its canonical row. Human captures use a separate
// branch. WorldTreeDragon is explicitly skipped even with a valid index.
fn capture_total<'a>(
    records: impl Iterator<Item = (&'a str, i64)>,
    index: &HashMap<String, bool>,
) -> Option<i32> {
    let mut total = 0;
    for (id, count) in records {
        if count <= 0 || matches!(id, "human" | "worldtreedragon") {
            continue;
        }
        if *index.get(id)? {
            total += 1;
        }
    }
    Some(total)
}

impl Document<'_> {
    pub(super) fn records(&mut self, f: &Fields) -> Result<()> {
        let d = self.data;
        let mut tribe_index = HashMap::new();
        let mut before = None;
        for (key, title) in [
            ("PredatorDefeatCount", "捕食者討伐数"),
            ("TribeCaptureCount", "捕獲した種類数"),
            ("NormalDungeonClearCount", "通常ダンジョン攻略数"),
            ("FixedDungeonClearCount", "固定ダンジョン攻略数"),
            ("OilrigClearCount", "オイルリグ攻略数"),
            ("CampConqueredCount", "野営地制圧数"),
            ("FoundTreasureCount", "発見した宝の数"),
            ("AwakeningCount", "覚醒回数"),
        ] {
            if let Some(t) = f.optional(key, "IntProperty")? {
                let val = i32::from_le_bytes(t.value(d)?);
                let control = if key == "TribeCaptureCount" {
                    if let Ok(table) = self.game.assets.data_table("DT_PalMonsterParameter") {
                        for (id, row) in table.rows {
                            if let Some(index) = row.get("ZukanIndex").and_then(|v| v.number()) {
                                tribe_index.insert(id.to_ascii_lowercase(), index > 0.);
                            }
                        }
                    }
                    let captures = rows(d, f, "PalCaptureCount", Kind::Int)?;
                    if !captures.is_empty() && !tribe_index.is_empty() {
                        let normalized: Vec<_> = captures
                            .iter()
                            .map(|r| (r.id.to_ascii_lowercase(), r.value))
                            .collect();
                        before = capture_total(
                            normalized
                                .iter()
                                .map(|(id, n)| (id.as_str(), i64::from(*n))),
                            &tribe_index,
                        );
                    }
                    // Unknown or missing rows must never authorize a guessed total.
                    match before {
                        Some(n) if n != val => number(n.into(), n.into()),
                        _ => Control::ReadOnly,
                    }
                } else {
                    number(0, COUNT.max(i64::from(val)))
                };
                if let Some(v) = self.add(ACH, key, title, key, val, control)? {
                    self.patch
                        .replace(t.body.clone(), v.parse::<i32>()?.to_le_bytes().to_vec());
                }
            }
        }
        self.flag(f, ACH, "bFirstFishingComplete", "初釣り達成", true)?;
        self.flag(f, ACH, "bIsGameCleared", "ゲームクリア", true)?;
        let mut values = BTreeMap::new();
        let mut original = BTreeMap::new();
        let texts = self
            .game
            .assets
            .texts("DT_UI_Common_Text")
            .unwrap_or_default();
        let bosses = self.game.assets.boss_species().unwrap_or_default();
        for &(key, label, kind, section) in VALUES {
            for r in rows(d, f, key, kind)? {
                let id = format!("{key}/{}", r.id);
                let tower = if key == "TowerBossDefeatCount" {
                    tower_win(&r.id)
                } else {
                    None
                };
                let name = match key {
                    "PalCaptureCount"
                    | "PalCaptureBonusCount"
                    | "PalButcherCount"
                    | "PaldeckUnlockFlag" => self.game.assets.character(&r.id, None),
                    "CraftItemCount" => self.game.assets.item(&r.id),
                    "NormalBossDefeatFlag" => bosses
                        .get(&r.id.to_ascii_lowercase())
                        .and_then(|id| self.game.assets.character(id, None))
                        .or_else(|| {
                            Some(format!(
                                "地点 {}",
                                values.keys().filter(|(k, _)| *k == key).count() + 1
                            ))
                        }),
                    "TowerBossDefeatFlag" => texts.get(&r.id.to_ascii_lowercase()).cloned(),
                    "TowerBossDefeatCount" => tower.map(|(boss, level)| {
                        let name = crate::save::player::tables::boss_name(&texts, boss);
                        let level = match level {
                            Difficulty::Normal => "通常",
                            Difficulty::Ultra => "覇",
                            Difficulty::Hard => "高難易度",
                        };
                        format!("{name}（{level}）")
                    }),
                    "RelicPossessNumMap" => {
                        let kind = r.id.trim_start_matches("EPalRelicType::");
                        crate::save::player::tables::RELICS
                            .iter()
                            .position(|k| *k == kind)
                            .map(|k| {
                                let skill = crate::save::player::tables::RELIC_SKILLS[k];
                                let item = crate::save::player::tables::relic_item(k);
                                match self.game.assets.item(&item) {
                                    Some(statue) => format!("{statue}（{skill}）"),
                                    None => skill.to_owned(),
                                }
                            })
                            .or_else(|| Some(kind.to_owned()))
                    }
                    _ => None,
                }
                .unwrap_or_else(|| r.id.clone());
                let protected = matches!(key, "InvokeNPCNetworkEventMap" | "NPCTalkCountMap");
                let restricted = matches!(
                    key,
                    "AreaBarrierUnlockFlags"
                        | "UnlockedWorldMapFlags"
                        | "ItemPickupObtainForInstanceFlag"
                        | "NoteObtainForInstanceFlag"
                        | "NormalBossDefeatFlag"
                        | "TowerBossDefeatFlag"
                        | "PaldeckUnlockFlag"
                );
                let unknown_tower = key == "TowerBossDefeatCount" && tower.is_none();
                // Normal and Ultra victories are used as unlock conditions.
                let standard_tower = self.mode == Mode::Normal
                    && matches!(tower, Some((_, Difficulty::Normal | Difficulty::Ultra)));
                let detail = if standard_tower {
                    "討伐済みかどうかを変えるには Extended mode が必要です".to_owned()
                } else if protected {
                    format!("{}　NPCの進行・贈り物の二重受領を防ぐため保護", r.id)
                } else if restricted {
                    format!("{}　Extended mode 専用", r.id)
                } else {
                    String::new()
                };
                let max = match key {
                    "PalCaptureBonusCount" => 12,
                    "RelicPossessNumMap" => 9999,
                    "SpecificBossDefeatFlag" => 1,
                    _ => COUNT.max(i64::from(r.value)),
                };
                let ctl = if protected || unknown_tower || standard_tower && r.value <= 0 {
                    Control::ReadOnly
                } else if standard_tower {
                    number(1, max)
                } else if kind.is_bool() {
                    Control::Toggle
                } else {
                    number(0, max)
                };
                let value = if let Some(v) = self.add(
                    section,
                    &id,
                    format!("{label}・{name}"),
                    detail,
                    r.value,
                    self.gated(restricted, ctl),
                )? {
                    let value = v.parse::<i32>()?;
                    self.patch.replace(r.span, bytes(kind, value));
                    if key == "RelicPossessNumMap"
                        && r.id == "EPalRelicType::CapturePower"
                        && let Some(mirror) = f.optional("RelicPossessNum", "IntProperty")?
                    {
                        ensure!(
                            i32::from_le_bytes(mirror.value(d)?) == r.value,
                            "所持レリックの旧記録と一致しません"
                        );
                        self.patch
                            .replace(mirror.body.clone(), value.to_le_bytes().to_vec());
                    }
                    original.insert((key, r.id.to_lowercase()), i64::from(r.value));
                    value
                } else {
                    r.value
                };
                values.insert((key, r.id.to_lowercase()), value as i64);
            }
        }
        let get = |k: &'static str, id: &str| values.get(&(k, id.to_lowercase())).copied();
        if original
            .keys()
            .any(|(key, _)| matches!(*key, "PalCaptureCount" | "PalCaptureBonusCount"))
            && let Some(tag) = f.optional("TribeCaptureCount", "IntProperty")?
        {
            let saved = i32::from_le_bytes(tag.value(d)?);
            let after = capture_total(
                values.iter().filter_map(|((k, id), n)| {
                    (*k == "PalCaptureCount").then_some((id.as_str(), *n))
                }),
                &tribe_index,
            );
            let (Some(old), Some(new)) = (before, after) else {
                bail!("捕獲した種類数を確認できません");
            };
            ensure!(
                saved == old,
                "個別の捕獲記録と捕獲した種類数が一致しません　{saved} / {old}"
            );
            if old != new {
                self.patch
                    .replace(tag.body.clone(), new.to_le_bytes().to_vec());
            }
        }
        if self.mode == Mode::Normal {
            for &(key, ref id) in original.keys() {
                if matches!(key, "PalCaptureBonusCount" | "PalCaptureCount") {
                    ensure!(
                        get("PalCaptureCount", id).unwrap_or(0)
                            >= get("PalCaptureBonusCount", id).unwrap_or(0),
                        "捕獲ボーナスが捕獲数を超えています　{id}"
                    );
                    ensure!(
                        get("PalCaptureCount", id).unwrap_or(0) > 0
                            || get("PaldeckUnlockFlag", id) != Some(1),
                        "図鑑登録済みの捕獲数は 1 以上にしてください　{id}"
                    );
                }
            }
        }
        self.tower_progress(f, &original, &values)?;
        self.rewards(f, &values, &original)?;
        self.area_flags(f)?;
        self.relics(f)
    }

    fn area_flags(&mut self, f: &Fields) -> Result<()> {
        let key = "FindAreaFlagMap";
        let labels = regions(self.game).unwrap_or_default();
        let d = self.data;
        let mut entries = rows(d, f, key, Kind::Flag)?;
        let existing = entries.len();
        let names = entries
            .iter()
            .map(|r| r.id.to_lowercase())
            .collect::<HashSet<_>>();
        let catalog = labels
            .iter()
            .map(|(k, n)| (k.to_lowercase(), n))
            .collect::<BTreeMap<_, _>>();
        for id in labels.keys() {
            if !names.contains(&id.to_lowercase()) {
                entries.push(Entry {
                    id: id.clone(),
                    value: 0,
                    span: 0..0,
                });
            }
        }
        let mut added = Vec::new();
        let mut n = 0;
        for entry in entries {
            let id = entry.id;
            let label = catalog.get(&id.to_lowercase()).copied().unwrap_or(&id);
            let Some(v) = self.add(
                MAP,
                &format!("{key}/{id}"),
                format!("エリア発見・{label}"),
                String::new(),
                entry.value,
                Control::Toggle,
            )?
            else {
                continue;
            };
            if entry.span.is_empty() {
                added.extend(encoded(&id));
                added.push(v.parse()?);
                n += 1;
            } else {
                self.patch.replace(entry.span, vec![v.parse()?]);
            }
        }
        self.append_flags(f, key, existing, n, added)
    }

    pub(super) fn append_flags(
        &mut self,
        f: &Fields,
        key: &str,
        existing: usize,
        n: usize,
        added: Vec<u8>,
    ) -> Result<()> {
        self.append_records(f, key, Kind::Flag, existing, n, added)
    }

    pub(super) fn append_records(
        &mut self,
        f: &Fields,
        key: &str,
        kind: Kind,
        existing: usize,
        n: usize,
        added: Vec<u8>,
    ) -> Result<()> {
        if n > 0 {
            ensure!(
                matches!(kind, Kind::Int | Kind::Flag),
                "記録の形式が未対応です"
            );
            if let Some(t) = f.optional(key, kind.tag())? {
                self.patch.length(t.body.start + 4, existing, n as isize)?;
                self.patch.resize(t, added.len() as isize)?;
                self.patch.replace(t.body.end..t.body.end, added);
            } else {
                let mut payload = 0u32.to_le_bytes().to_vec();
                payload.extend((n as u32).to_le_bytes());
                payload.extend(added);
                let mut data = encoded(key);
                data.extend(encoded("MapProperty"));
                data.extend((payload.len() as u32).to_le_bytes());
                data.extend([0; 4]);
                data.extend(encoded("NameProperty"));
                data.extend(encoded(if kind.is_bool() {
                    "BoolProperty"
                } else {
                    "IntProperty"
                }));
                data.push(0);
                data.extend(payload);
                self.patch.replace(f.terminator..f.terminator, data);
            }
        }
        Ok(())
    }

    fn relics(&mut self, f: &Fields) -> Result<()> {
        let d = self.data;
        let old = rows(d, f, "RelicObtainForInstanceFlag", Kind::Flag)?
            .into_iter()
            .map(|e| (e.id.clone(), e))
            .collect::<BTreeMap<_, _>>();
        if let Some(t) = f.optional(
            "RelicObtainForInstanceFlagByType",
            "ArrayProperty:StructProperty",
        )? {
            let (n, mut r) = t.reader(d).struct_array(
                "RelicObtainForInstanceFlagByType",
                "StructProperty:PalRelicObtainFlagSaveEntry",
            )?;
            for _ in 0..n {
                let el = r.fields()?;
                let kind = el.get("Type", "EnumProperty:EPalRelicType")?.text(d)?;
                let name = kind.trim_start_matches("EPalRelicType::");
                let title = crate::save::player::tables::RELICS
                    .iter()
                    .position(|s| *s == name)
                    .map(|i| {
                        let item = crate::save::player::tables::relic_item(i);
                        let label = crate::save::player::tables::RELIC_SKILLS[i];
                        self.game
                            .assets
                            .item(&item)
                            .map_or_else(|| label.to_owned(), |v| format!("{v}（{label}）"))
                    })
                    .unwrap_or_else(|| name.to_string());
                for entry in rows(d, &el, "Flags", Kind::Flag)? {
                    let detail = format!("{}　Extended mode 専用", entry.id);
                    if let Some(v) = self.add(
                        STATS,
                        &format!("relic/{kind}/{}", entry.id),
                        format!("レリック取得・{title}"),
                        detail,
                        entry.value,
                        self.gated(true, Control::Toggle),
                    )? {
                        if name == "CapturePower" && !old.is_empty() {
                            let mirror = old
                                .get(&entry.id)
                                .context("旧レリック記録を照合できません")?;
                            ensure!(entry.value == mirror.value, "旧レリック記録と一致しません");
                            self.patch.replace(mirror.span.clone(), vec![v.parse()?]);
                        }
                        self.patch.replace(entry.span, vec![v.parse()?]);
                    }
                }
            }
            r.done()?;
        }
        Ok(())
    }
}

// Cross-check tower records before committing. Do not manufacture
// previously unknown towers, or clear history used by a later mission.
pub(super) type RecordValues = BTreeMap<(&'static str, String), i64>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Difficulty {
    Normal,
    Hard,
    Ultra,
}

fn tower_win(id: &str) -> Option<(&str, Difficulty)> {
    let (stem, suffix) = id.rsplit_once('_')?;
    let difficulty = if suffix.eq_ignore_ascii_case("normal") {
        Difficulty::Normal
    } else if suffix.eq_ignore_ascii_case("hard") {
        Difficulty::Hard
    } else if suffix.eq_ignore_ascii_case("ultra") {
        Difficulty::Ultra
    } else {
        return None;
    };
    (!stem.is_empty()).then_some((stem, difficulty))
}

fn check_tower_wins(normal: i64, hard: i64, ultra: i64) -> Result<()> {
    ensure!(
        normal > 0 || (hard == 0 && ultra == 0),
        "高難易度の勝利記録には通常の塔の討伐が必要です"
    );
    Ok(())
}

impl Document<'_> {
    fn tower_progress(
        &mut self,
        f: &Fields,
        changed: &RecordValues,
        values: &RecordValues,
    ) -> Result<()> {
        const FLAG: &str = "TowerBossDefeatFlag";
        const WINS: &str = "TowerBossDefeatCount";
        let mut affected = HashSet::new();
        for (key, id) in changed.keys() {
            let stem = match *key {
                FLAG => id.strip_prefix("boss_battle_name_"),
                WINS => tower_win(id).map(|(stem, _)| stem),
                _ => continue,
            }
            .context("塔の討伐記録の形式を確認できません")?;
            affected.insert(stem);
        }
        if affected.is_empty() {
            return Ok(());
        }
        let flags = rows(self.data, f, FLAG, Kind::Flag)?;
        let wins = rows(self.data, f, WINS, Kind::Int)?;
        for stem in affected {
            let flag = (FLAG, format!("boss_battle_name_{stem}"));
            let normal = (WINS, format!("{stem}_normal"));
            let hard = (WINS, format!("{stem}_hard"));
            let ultra = (WINS, format!("{stem}_ultra"));
            let cleared = *values
                .get(&flag)
                .context("塔の討伐フラグが見つかりません")?
                != 0;
            let mut n = *values
                .get(&normal)
                .context("通常の塔の討伐記録がありません")?;
            let h = values.get(&hard).copied().unwrap_or(0);
            let u = values.get(&ultra).copied().unwrap_or(0);
            let explicit = changed.contains_key(&flag);
            if explicit && cleared != (n > 0) {
                ensure!(
                    !changed.contains_key(&normal),
                    "討伐フラグと通常の討伐回数が矛盾しています"
                );
                n = i64::from(cleared);
                let e = wins
                    .iter()
                    .find(|x| x.id.eq_ignore_ascii_case(&normal.1))
                    .context("通常の塔の参照がありません")?;
                self.patch
                    .replace(e.span.clone(), bytes(Kind::Int, n as i32));
            } else if cleared != (n > 0) {
                ensure!(
                    self.mode == Mode::Cheat,
                    "塔の討伐有無の変更は Extended mode 専用です"
                );
                let e = flags
                    .iter()
                    .find(|x| x.id.eq_ignore_ascii_case(&flag.1))
                    .context("塔の参照がありません")?;
                self.patch.replace(e.span.clone(), vec![u8::from(n > 0)]);
            }
            check_tower_wins(n, h, u)?;
            if n == 0 {
                ensure!(
                    !super::super::player::tower_in_use(self.data, stem)?,
                    "この討伐記録は進行済みのメイン・加入クエストと関連しています"
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod capture_tests {
    use super::*;

    #[test]
    fn tower_ids_share_one_case_insensitive_difficulty_parser() {
        assert_eq!(
            tower_win("KingWhaleBoss_UlTrA"),
            Some(("KingWhaleBoss", Difficulty::Ultra))
        );
        assert_eq!(
            tower_win("tower_name_hard"),
            Some(("tower_name", Difficulty::Hard))
        );
        assert_eq!(tower_win("boss_NORMAL"), Some(("boss", Difficulty::Normal)));
        assert_eq!(tower_win("tower_other"), None);
        assert_eq!(tower_win("_Ultra"), None);
    }

    #[test]
    fn neither_hard_nor_ultra_can_survive_a_normal_reset() {
        assert!(check_tower_wins(1, 0, 2).is_ok());
        assert!(check_tower_wins(1, 1, 0).is_ok());
        assert!(check_tower_wins(0, 0, 1).is_err());
        assert!(check_tower_wins(0, 1, 0).is_err());
        assert!(check_tower_wins(0, 0, 0).is_ok());
    }

    #[test]
    fn counts_first_captures_by_canonical_index_not_bonus_or_dex_flags() {
        let index = HashMap::from([
            ("a".into(), true),
            ("a_ice".into(), true),
            ("variant".into(), false),
            ("worldtreedragon".into(), true),
        ]);
        let rows = [
            ("a", 7),
            ("a_ice", 1),
            ("variant", 2),
            ("human", 1),
            ("worldtreedragon", 2),
        ];
        assert_eq!(capture_total(rows.into_iter(), &index), Some(2));
        assert_eq!(
            capture_total([("a", 0), ("a_ice", 1)].into_iter(), &index),
            Some(1)
        );
        assert_eq!(capture_total([("unknown", 1)].into_iter(), &index), None);
    }
}
