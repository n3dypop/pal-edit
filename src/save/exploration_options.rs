use super::*;
use crate::assets::datatable::Value;
use std::collections::HashMap;

// Entries here are offline game rules. Network endpoints and credentials
// stay opaque; no unknown key is accepted, even in cheat mode.
const RATES: &[(&str, &str, i64, i64)] = &[
    ("DayTimeSpeedRate", "昼の経過速度", 10, 500),
    ("NightTimeSpeedRate", "夜の経過速度", 10, 500),
    ("ExpRate", "獲得経験値", 10, 2000),
    ("PalCaptureRate", "捕獲率", 50, 200),
    ("PalSpawnNumRate", "出現数", 50, 300),
    ("PalDamageRateAttack", "パルの与ダメージ", 10, 500),
    ("PalDamageRateDefense", "パルの被ダメージ", 10, 500),
    ("PlayerDamageRateAttack", "プレイヤーの与ダメージ", 10, 500),
    ("PlayerDamageRateDefense", "プレイヤーの被ダメージ", 10, 500),
    (
        "PlayerStomachDecreaceRate",
        "プレイヤーの満腹度減少",
        10,
        500,
    ),
    (
        "PlayerStaminaDecreaceRate",
        "プレイヤーのスタミナ減少",
        10,
        500,
    ),
    ("PlayerAutoHPRegeneRate", "プレイヤーのHP自然回復", 10, 500),
    (
        "PlayerAutoHpRegeneRateInSleep",
        "プレイヤーの睡眠時回復",
        10,
        500,
    ),
    ("PalStomachDecreaceRate", "パルの満腹度減少", 10, 500),
    ("PalStaminaDecreaceRate", "パルのスタミナ減少", 10, 500),
    ("PalAutoHPRegeneRate", "パルのHP自然回復", 10, 500),
    ("PalAutoHpRegeneRateInSleep", "パルの睡眠時回復", 10, 500),
    ("BuildObjectHpRate", "建築物のHP", 50, 300),
    ("BuildObjectDamageRate", "建築物の被ダメージ", 50, 300),
    (
        "BuildObjectDeteriorationDamageRate",
        "建築物の劣化",
        0,
        1000,
    ),
    ("CollectionDropRate", "採集量", 50, 300),
    ("CollectionObjectHpRate", "採集物のHP", 50, 300),
    (
        "CollectionObjectRespawnSpeedRate",
        "採集物の復活間隔",
        50,
        300,
    ),
    ("EnemyDropItemRate", "敵のドロップ量", 50, 300),
    ("WorkSpeedRate", "作業速度", 10, 500),
    ("ItemWeightRate", "アイテム重量", 0, 500),
    ("EquipmentDurabilityDamageRate", "装備耐久度の消耗", 0, 500),
    ("ItemCorruptionMultiplier", "食料の腐敗速度", 0, 500),
    ("MonsterFarmActionSpeedRate", "牧場の生産速度", 50, 300),
    ("RespawnPenaltyTimeScale", "復活ペナルティ", 0, 500),
];

/// The game's own name of a setting, a row of DT_UI_Common_Text, where it
/// differs from `WORLDSSETTING_<field>`.
const TEXT_KEYS: &[(&str, &str)] = &[
    ("PalCaptureRate", "WORLDSSETTING_PalCaptureRateAdd"),
    (
        "BuildObjectDeteriorationDamageRate",
        "WORLDSSETTING_BuildObjectDeteriorationRate",
    ),
    (
        "EquipmentDurabilityDamageRate",
        "WORLDSETTING_EQUIPMENT_DURABILITY_DAMAGE_RATE",
    ),
    (
        "ItemCorruptionMultiplier",
        "WORLDSETTING_ItemCorruptionMultiplier",
    ),
    ("MonsterFarmActionSpeedRate", "WORLDSETTING_MonsterFarmRate"),
    ("bEnableInvaderEnemy", "WORLDSSETTING_EnableRaid"),
    ("bActiveUNKO", "WORLDSSETTING_EnablePoop"),
    ("bEnableFastTravel", "WORLDSSETTING_FastTravel"),
    (
        "bAllowGlobalPalboxExport",
        "WORLDSSETTING_GLOBAL_PALSTORAGE_EXPORT",
    ),
    (
        "bAllowGlobalPalboxImport",
        "WORLDSSETTING_GLOBAL_PALSTORAGE_IMPORT",
    ),
    ("bHardcore", "WORLDSSETTING_Hardcore_Mode"),
    ("DropItemMaxNum", "WORLDSSETTING_MaxDropItemNum_InWorld"),
    ("DropItemMaxNum_UNKO", "WORLDSSETTING_MaxDropNum_Poop"),
    ("SupplyDropSpan", "WORLDSSETTING_SUPPLY_DROP_SPAN"),
    (
        "MaxBuildingLimitNum",
        "WORLDSSETTING_MAX_BUILDING_LIMIT_NUM",
    ),
    ("PalEggDefaultHatchingTime", "WORLDSSETTING_HatchingEggTime"),
    ("autoSaveSpan", "WORLDSSETTING_AUTOSAVE_INTERVAL"),
];

/// The game's autosave choices, in seconds, with their text rows.
const AUTOSAVE: &[(i64, &str)] = &[
    (30, "WORLDSSETTING_AUTOSAVE_INTERVAL_30S"),
    (60, "WORLDSSETTING_AUTOSAVE_INTERVAL_1M"),
    (300, "WORLDSSETTING_AUTOSAVE_INTERVAL_5M"),
    (600, "WORLDSSETTING_AUTOSAVE_INTERVAL_10M"),
    (900, "WORLDSSETTING_AUTOSAVE_INTERVAL_15M"),
    (1800, "WORLDSSETTING_AUTOSAVE_INTERVAL_30M"),
];

/// The difficulty presets of DT_OptionWorldPresetTable, by the save's
/// difficulty name, and Custom, which is any hand-made mix.
const DIFFICULTIES: &[(&str, &str)] = &[
    ("Easy", "EasyPreset"),
    ("Normal", "NormalPreset"),
    ("Hard", "HardPreset"),
    ("Hardcore", "HardcorePreset"),
    ("Custom", ""),
];
/// Hardcore loses the player and Pals for good; the game fixes it when the
/// world is made, so it is offered only to a world that has it already.
const FIXED: &str = "Hardcore";
const DIFFICULTY: &str = "EPalOptionWorldDifficulty::";
const PENALTY: &str = "EPalOptionWorldDeathPenalty::";

const FLAGS: &[(&str, &str)] = &[
    ("bEnableInvaderEnemy", "拠点への襲撃"),
    ("bActiveUNKO", "排せつ物の生成"),
    ("bEnableAimAssistPad", "ゲームパッドのエイム補助"),
    ("bEnableAimAssistKeyboard", "キーボードのエイム補助"),
    ("bEnableFastTravel", "ファストトラベル"),
    (
        "bEnableFastTravelOnlyBaseCamp",
        "ファストトラベルを拠点に限定",
    ),
    ("bIsStartLocationSelectByMap", "開始地点の地図選択"),
    ("bBuildAreaLimit", "建築範囲制限"),
    ("EnablePredatorBossPal", "捕食者パルの出現"),
    ("bAllowGlobalPalboxExport", "グローバルへの出力"),
    ("bAllowGlobalPalboxImport", "グローバルからの取込"),
    ("bAllowEnhanceStat_Health", "HPの強化を許可"),
    ("bAllowEnhanceStat_Attack", "攻撃の強化を許可"),
    ("bAllowEnhanceStat_Stamina", "スタミナの強化を許可"),
    ("bAllowEnhanceStat_Weight", "所持重量の強化を許可"),
    ("bAllowEnhanceStat_WorkSpeed", "作業速度の強化を許可"),
    ("bEnableFriendlyFire", "味方へのダメージ"),
    ("bEnablePlayerToPlayerDamage", "プレイヤー間のダメージ"),
    ("bEnableNonLoginPenalty", "未ログイン時のペナルティ"),
    ("bEnableBuildingPlayerUIdDisplay", "建築者の識別子表示"),
    (
        "bInvisibleOtherGuildBaseCampAreaFX",
        "他ギルドの拠点範囲を非表示",
    ),
    (
        "bEnableDefenseOtherGuildPlayer",
        "他ギルドのプレイヤーに対する防衛",
    ),
    (
        "bCanPickupOtherGuildDeathPenaltyDrop",
        "別ギルドの死亡ドロップ回収",
    ),
    ("bExistPlayerAfterLogout", "ログアウト後のキャラクター残留"),
];

impl Document<'_> {
    pub(super) fn options(&mut self, f: &Fields) -> Result<()> {
        let d = self.data;
        let texts = self
            .game
            .assets
            .texts("DT_UI_Common_Text")
            .unwrap_or_default();
        let named = |k: &str, or: &str| -> String {
            let row = TEXT_KEYS
                .iter()
                .find(|(f, _)| *f == k)
                .map(|(_, t)| (*t).to_owned())
                .unwrap_or_else(|| format!("WORLDSSETTING_{k}"));
            texts
                .get(&row.to_ascii_lowercase())
                .map(|t| {
                    // The first line, without the game's 「※」 notes.
                    let line = t.lines().next().unwrap_or(t);
                    line.split(['※', '　'])
                        .next()
                        .unwrap_or(line)
                        .trim()
                        .to_owned()
                })
                .filter(|t| !t.is_empty() && t != "-")
                .unwrap_or_else(|| or.to_owned())
        };
        let presets: HashMap<String, Value> = self
            .game
            .assets
            .data_table("DT_OptionWorldPresetTable")
            .map(|t| t.rows.into_iter().collect())
            .unwrap_or_default();
        // The difficulty first: choosing a preset sets every value it
        // holds, and changing any of those values by hand makes it Custom.
        let schema = self.source.schema().0;
        let difficulty = f.optional("Difficulty", "EnumProperty:EPalOptionWorldDifficulty")?;
        let current = match &difficulty {
            Some(t) => t.text(d)?.strip_prefix(DIFFICULTY).map(str::to_owned),
            None => None,
        };
        let hardcore = f.flag("bHardcore")? || current.as_deref() == Some(FIXED);
        let wanted = self
            .changes
            .get(&format!("{schema}/Difficulty"))
            .filter(|v| current.as_deref() != Some(v.as_str()))
            .cloned();
        ensure!(
            !hardcore || wanted.is_none(),
            "ハードコアの難易度は変更できません"
        );
        let preset = wanted
            .as_deref()
            .and_then(|w| DIFFICULTIES.iter().find(|(k, _)| *k == w))
            .and_then(|(_, row)| presets.get(*row));
        let covered = |k: &str| {
            presets
                .values()
                .any(|r| matches!(r, Value::Fields(f) if f.iter().any(|(n, _)| &**n == k)))
        };
        // Only the fields a preset row holds; an empty one is the game's
        // default (zero, off, the first choice).
        let preset_value = |k: &str| preset.and_then(|r| r.get(k).cloned());
        let mut by_hand = false;
        // An explicit override can equal the old value and still differ
        // from the value the preset would have put there.
        let changes = self.changes;
        let override_value = |k: &str, manual: Option<String>| {
            manual.or_else(|| {
                preset_value(k).and_then(|_| changes.get(&format!("{schema}/{k}")).cloned())
            })
        };
        if let Some(t) = f.optional("bPalLost", "BoolProperty")? {
            self.add(
                WORLD,
                "bPalLost",
                "パルの永久喪失",
                "難易度のプリセットに連動します",
                u8::from(t.flag),
                Control::ReadOnly,
            )?;
            if let Some(v) = preset_value("bPalLost") {
                let flag = v == Value::Bool(true);
                if t.flag != flag {
                    let offset = t.size_offset + 8;
                    self.patch.replace(offset..offset + 1, vec![u8::from(flag)]);
                }
            }
        }
        for &(k, name, min, max) in RATES {
            let Some(t) = f.optional(k, "FloatProperty")? else {
                continue;
            };
            let x = f32::from_le_bytes(t.value(d)?);
            if !x.is_finite() {
                continue;
            }
            let val = (x * 100.).round() as i64;
            let detail = format!("100 で等倍　保存値 {x:.4} 倍");
            let manual = self.add(
                WORLD,
                k,
                format!("{}（%）", named(k, name)),
                detail,
                val,
                Control::Number { min, max, step: 10 },
            )?;
            let next = match (override_value(k, manual), preset_value(k)) {
                (Some(v), _) => {
                    by_hand |= covered(k);
                    Some(v.parse::<i64>()? as f32 / 100.)
                }
                (None, Some(p)) => Some(p.number().unwrap_or(0.) as f32),
                _ => None,
            };
            if let Some(v) = next.filter(|v| *v != x) {
                self.patch.replace(t.body.clone(), v.to_le_bytes().to_vec());
            }
        }
        for &(k, name) in FLAGS {
            let Some(t) = f.optional(k, "BoolProperty")? else {
                continue;
            };
            let manual = self.add(
                WORLD,
                k,
                named(k, name),
                k,
                u8::from(t.flag),
                Control::Toggle,
            )?;
            let next = match (override_value(k, manual), preset_value(k)) {
                (Some(v), _) => {
                    by_hand |= covered(k);
                    Some(v == "1")
                }
                (None, Some(p)) => Some(p == Value::Bool(true)),
                _ => None,
            };
            if let Some(v) = next.filter(|v| *v != t.flag) {
                let offset = t.size_offset + 8;
                self.patch.replace(offset..offset + 1, vec![u8::from(v)]);
            }
        }
        for (k, name, min, max) in [
            (
                "DropItemAliveMaxHours",
                "ドロップの残存時間（時間）",
                1,
                168,
            ),
            (
                "PalEggDefaultHatchingTime",
                "タマゴの孵化時間（時間）",
                0,
                240,
            ),
            ("autoSaveSpan", "自動保存の間隔（秒）", 30, 1800),
            ("BlockRespawnTime", "復活までの待ち時間（秒）", 0, 600),
            (
                "RespawnPenaltyDurationThreshold",
                "復活ペナルティ判定時間（秒）",
                0,
                3600,
            ),
        ] {
            let Some(t) = f.optional(k, "FloatProperty")? else {
                continue;
            };
            let x = f32::from_le_bytes(t.value(d)?);
            if !x.is_finite() {
                continue;
            }
            let now = x.round() as i64;
            // Autosave as the game offers it; a value set elsewhere stays
            // among the choices.
            let control = if k == "autoSaveSpan" {
                let mut choices: Vec<(String, String)> = AUTOSAVE
                    .iter()
                    .map(|(n, row)| {
                        let label = texts
                            .get(&row.to_ascii_lowercase())
                            .cloned()
                            .unwrap_or_else(|| format!("{n} 秒"));
                        (n.to_string(), label)
                    })
                    .collect();
                if !AUTOSAVE.iter().any(|(n, _)| *n == now) {
                    choices.push((now.to_string(), format!("{now} 秒")));
                }
                Control::Choice(choices.into())
            } else {
                number(min, max)
            };
            let detail = format!("{k}　保存値 {x}");
            let value = if k == "PalEggDefaultHatchingTime" {
                x.to_string()
            } else {
                now.to_string()
            };
            let manual = self.add(WORLD, k, named(k, name), detail, value, control)?;
            let next = match (override_value(k, manual), preset_value(k)) {
                (Some(v), _) => {
                    by_hand |= covered(k);
                    Some(v.parse::<f32>()?)
                }
                (None, Some(p)) => Some(p.number().unwrap_or(0.) as f32),
                _ => None,
            };
            if let Some(v) = next.filter(|v| *v != x) {
                self.patch.replace(t.body.clone(), v.to_le_bytes().to_vec());
            }
        }
        for (k, name, min, max) in [
            ("DropItemMaxNum", "ドロップアイテムの最大数", 0, 5000),
            ("DropItemMaxNum_UNKO", "排せつ物の最大数", 0, 1000),
            ("BaseCampWorkerMaxNum", "拠点の最大作業パル数", 1, 50),
            ("BaseCampMaxNumInGuild", "ギルドの最大拠点数", 1, 10),
            (
                "GuildRejoinCooldownMinutes",
                "ギルド再加入の待ち時間（分）",
                0,
                1440,
            ),
            ("SupplyDropSpan", "補給物資の間隔（分）", 1, 1440),
            ("MaxBuildingLimitNum", "建築物の上限", 0, 100000),
        ] {
            let Some(t) = f.optional(k, "IntProperty")? else {
                continue;
            };
            let val = i32::from_le_bytes(t.value(d)?);
            let protected = matches!(k, "BaseCampWorkerMaxNum" | "BaseCampMaxNumInGuild");
            let min = if protected {
                min.max(i64::from(val))
            } else {
                min
            };
            let control = if min > max {
                Control::ReadOnly
            } else {
                number(min, max)
            };
            let detail = if protected {
                "登録済みの拠点・作業枠を保護するため上限を下げられません"
            } else {
                k
            };
            let manual = self.add(WORLD, k, named(k, name), detail, val, control)?;
            let next = match (override_value(k, manual), preset_value(k)) {
                (Some(v), _) => {
                    by_hand |= covered(k);
                    Some(v.parse::<i32>()?)
                }
                // A preset never lowers a camp limit: slots in use stay.
                (None, Some(p)) => {
                    Some(p.number().unwrap_or(0.) as i32).filter(|v| !protected || *v >= val)
                }
                _ => None,
            };
            let Some(value) = next.filter(|v| *v != val) else {
                continue;
            };
            // Lowering a limit past an occupied slot or an existing base
            // would orphan records. Handle such reductions outside this view.
            if protected {
                ensure!(
                    value >= val,
                    "登録済みの枠を保護するため、拠点の上限を下げられません"
                );
            }
            self.patch
                .replace(t.body.clone(), value.to_le_bytes().to_vec());
        }
        let key = "DeathPenalty";
        if let Some(t) = f.optional(key, "EnumProperty:EPalOptionWorldDeathPenalty")? {
            let old = t.text(d)?;
            if let Some(id) = old.strip_prefix(PENALTY) {
                let choices: Vec<(String, String)> = [
                    ("None", "なし"),
                    ("Item", "アイテムのみ"),
                    ("ItemAndEquipment", "アイテムと装備"),
                    ("All", "アイテム・装備・手持ち"),
                ]
                .into_iter()
                .map(|(v, or)| (v.to_owned(), named(&format!("DeathPenalty_{v}"), or)))
                .collect();
                if choices.iter().any(|(v, _)| v == id) {
                    let manual = self.add(
                        WORLD,
                        key,
                        named(key, "死亡ペナルティ"),
                        key,
                        id,
                        Control::Choice(choices.into()),
                    )?;
                    let next = match (override_value(key, manual), preset_value(key)) {
                        (Some(v), _) => {
                            by_hand = true;
                            Some(v)
                        }
                        (None, Some(p)) => Some(p.text().unwrap_or("None").to_owned()),
                        _ => None,
                    };
                    if let Some(v) = next.filter(|v| v != id) {
                        self.text(t, &format!("{PENALTY}{v}"))?;
                    }
                }
            }
        }
        if let Some(t) = f.optional("DenyTechnologyList", "ArrayProperty:NameProperty")? {
            let mut r = t.reader(d);
            let mut names = vec![];
            for _ in 0..r.count(100_000)? {
                names.push(r.string()?);
            }
            r.done()?;
            self.add(
                WORLD,
                "DenyTechnologyList",
                "ワールド設定で無効のテクノロジー",
                if names.is_empty() {
                    "なし".to_owned()
                } else {
                    format!("{}　プレイヤーの技術の解放でも選べません", names.join("・"))
                },
                names.len(),
                Control::ReadOnly,
            )?;
        }
        // The difficulty row last, since the length of its text can change.
        if let (Some(t), Some(now)) = (difficulty, current)
            && DIFFICULTIES.iter().any(|(k, _)| *k == now)
        {
            let choices: Vec<(String, String)> = DIFFICULTIES
                .iter()
                .filter(|(k, row)| {
                    *k == now || (*k != FIXED && (row.is_empty() || presets.contains_key(*row)))
                })
                .map(|(k, _)| {
                    let label = texts
                        .get(&format!(
                            "worldssetting_difficulty_{}",
                            k.to_ascii_lowercase()
                        ))
                        .cloned()
                        .unwrap_or_else(|| (*k).to_owned());
                    ((*k).to_owned(), label)
                })
                .collect();
            let chosen = self.add(
                WORLD,
                "Difficulty",
                named("Difficulty", "難易度"),
                if hardcore { "ハードコアの難易度は変更できません" } else {
                    "画面にあるプリセット対象の値をまとめて設定します。個別に変更するとカスタムになります。拠点の上限は下げません。"
                },
                &now,
                if hardcore { Control::ReadOnly } else { Control::Choice(choices.into()) },
            )?;
            let by_hand = by_hand && !hardcore;
            let next = match chosen {
                Some(v) if by_hand && v != "Custom" => Some("Custom".to_owned()),
                Some(v) => Some(v),
                None if by_hand && now != "Custom" => Some("Custom".to_owned()),
                None => None,
            };
            self.difficulty = next.clone();
            if let Some(v) = next.filter(|v| *v != now) {
                self.text(t, &format!("{DIFFICULTY}{v}"))?;
            }
        }
        Ok(())
    }
}
