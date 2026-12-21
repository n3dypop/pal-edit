use super::*;

/// Contributions in thousandths of HP, in the order applied. The first
/// value is the level-scaled species without any of the following bonuses.
#[derive(Clone, Copy, Debug)]
pub struct HpBreakdown {
    pub base: i64,
    pub awakening: i64,
    pub trust: i64,
    pub talent: i64,
    pub stars: i64,
    pub souls: i64,
    pub passives: i64,
    pub total: i64,
}

impl Game {
    /// Estimate in save units (1,000 per HP). The order of single-precision
    /// multiplication and truncation matters for level, stars and Pal Souls.
    /// Recovery must not lower HP on unchanged forms.
    pub fn estimated_hp(&self, pal: &Pal) -> Option<i64> {
        self.estimated_hp_breakdown(pal).map(|hp| hp.total)
    }

    /// Difference of successive level-scaled values. The intermediate
    /// truncations for display are never fed back into the calculation.
    pub fn estimated_hp_breakdown(&self, pal: &Pal) -> Option<HpBreakdown> {
        let growth = self.growth(pal)?;
        let s = &pal.stats;
        let t = &s.training;
        let level = s.level.unwrap_or(1);
        let talent = s.iv[0].unwrap_or(0);
        let souls = t.souls[0];
        if !(1..=80).contains(&level)
            || talent > 100
            || !(1..=5).contains(&t.rank)
            || souls > 20
            || !crate::save::friendship_range().contains(&t.friendship)
            || s.passives.len() > 4
        {
            return None;
        }
        let mut pct = 0.;
        for (i, k) in s.passives.iter().enumerate() {
            if !self.learn.passives.contains(k) || s.passives[..i].contains(k) {
                return None;
            }
            pct += self.learn.hp_modifiers.get(k).copied().unwrap_or_default();
        }
        let n = |field: &str| self.settings.number(field) as f32;
        let species = growth.base_hp? as f32;
        let base = species
            * if t.awakened {
                n("AwakeningStatusMultiply")
            } else {
                1.
            };
        let trust = self.trust_rank(t.friendship).max(0) as f32 * growth.friend_hp?;
        let scaled = |value: f32| {
            ((value + n("StatusCalculate_TribePlus_HP"))
                * n("StatusCalculate_LevelMultiply_HP")
                * f32::from(level)
                + n("StatusCalculate_ConstPlus_HP"))
            .trunc()
        };
        let raw =
            scaled((base + trust) * (1. + f32::from(talent) * n("StatusCalculate_Talent_PerAdd")));
        let stars =
            (raw * (1. + f32::from(t.rank - 1) * n("StatusCalculate_GenkaiToppa_PerAdd"))).trunc();
        let boosted = (stars * (1. + f32::from(souls) * n("AddMaxHPPerHPRank"))).trunc();
        let hp = (boosted * (1. + pct * 0.01) * 1000.) as i64;
        if !(1..=1_000_000_000).contains(&hp) {
            return None;
        }
        let [initial, awake, trusted, raw, stars, boosted] = [
            scaled(species),
            scaled(base),
            scaled(base + trust),
            raw,
            stars,
            boosted,
        ]
        .map(|v| v as i64 * 1000);
        Some(HpBreakdown {
            base: initial,
            awakening: awake - initial,
            trust: trusted - awake,
            talent: raw - trusted,
            stars: stars - raw,
            souls: boosted - stars,
            passives: hp - boosted,
            total: hp,
        })
    }
}

use std::collections::BTreeMap;

const HP: &str = "StructProperty:FixedPoint64";
const HEALTH: &str = "EnumProperty:EPalStatusPhysicalHealthType";
const SICK: &str = "EnumProperty:EPalBaseCampWorkerSickType";
const SECTION: &str = "パルの回復";

// Each key has a distinct plan in the original save. Rebuild the plan from
// current bytes at apply time, so stale choices cannot target another Pal.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Recovery {
    hp: Option<i64>,
    food: Option<f32>,
    san: bool,
    revive: bool,
    cure: bool,
}
const ACTIONS: [(&str, &str); 5] = [
    ("all", "まとめて回復"),
    ("food", "満腹度"),
    ("san", "正気度"),
    ("hp", "HP"),
    ("cure", "病気を治療"),
];

impl Recovery {
    fn filter(&self, action: &str) -> Self {
        match action {
            "all" => *self,
            "hp" => Self {
                hp: self.hp,
                revive: self.revive,
                ..Self::default()
            },
            "food" => Self {
                food: self.food,
                ..Self::default()
            },
            "san" => Self {
                san: self.san,
                ..Self::default()
            },
            "cure" => Self {
                cure: self.cure,
                ..Self::default()
            },
            _ => Self::default(),
        }
    }

    fn inspect(g: &Game, mode: Mode, pal: &Pal, l: &Layout, d: &[u8]) -> Result<Self> {
        let f = &l.fields;
        let mut r = Self::default();
        if f.optional(
            "ArenaRestoreParameter",
            "StructProperty:PalArenaCharacterRestoreParameter",
        )?
        .map(|t| t.fields(d)?.flag("bValid"))
        .transpose()?
        .unwrap_or(false)
            || f.optional("SavedStatusList", ARRAY)?
                .map(|t| t.reader(d).count(4096))
                .transpose()?
                .unwrap_or(0)
                > 0
        {
            return Ok(r);
        }
        let flag = |key, ty| f.optional(key, ty)?.map(|t| t.text(d)).transpose();
        let state = flag("PhysicalHealth", HEALTH)?;
        let physical = state
            .as_deref()
            .unwrap_or("EPalStatusPhysicalHealthType::Healthful");
        let dying = physical == "EPalStatusPhysicalHealthType::Dying";
        if !dying
            && !matches!(
                physical,
                "EPalStatusPhysicalHealthType::Healthful"
                    | "EPalStatusPhysicalHealthType::MinorInjury"
                    | "EPalStatusPhysicalHealthType::Severe"
            )
        {
            return Ok(r);
        }
        let float = |key| {
            f.optional(key, "FloatProperty")?
                .map(|t| t.value(d).map(f32::from_le_bytes))
                .transpose()
        };
        let old = f
            .optional("Hp", HP)?
            .map(|tag| {
                let fields = tag.fields(d)?;
                fields
                    .optional("Value", "Int64Property")?
                    .map(|t| t.value(d).map(i64::from_le_bytes))
                    .transpose()
            })
            .transpose()?
            .flatten()
            .unwrap_or(0);
        let timer = float("PalReviveTimer")?.unwrap_or(0.);
        if old < 0
            || (old == 0) != dying
            || !timer.is_finite()
            || timer < 0.
            || (!dying && timer != 0.)
        {
            return Ok(r);
        }
        if mode == Mode::Cheat {
            if let Some(hp) = g.estimated_hp(pal)
                && hp - old > 1
            {
                r.hp = Some(hp);
                r.revive = dying;
            }
            if let Some(sick) = flag("WorkerSick", SICK)?
                && matches!(
                    sick.strip_prefix("EPalBaseCampWorkerSickType::"),
                    Some(
                        "Bulimia"
                            | "Cold"
                            | "DepressionSprain"
                            | "Fracture"
                            | "GastricUlcer"
                            | "Sprain"
                            | "Weakness"
                    )
                )
            {
                r.cure = true;
            }
        }
        if !dying {
            if let Some(food) = float("FullStomach")?
                && let Some(max) = g.growth(pal).and_then(|v| v.max_food)
                && (0.0..max as f32).contains(&food)
            {
                r.food = Some(max as f32);
            }
            r.san = float("SanityValue")?.is_some_and(|v| (0.0..100.0).contains(&v));
        } else {
            // A revive is never inferred from zero HP alone.
            r.cure = false;
        }
        Ok(r)
    }

    fn write(&self, d: &[u8], l: &Layout, p: &mut Patches) -> Result<()> {
        let start = p.delta;
        if let Some(hp) = self.hp {
            let bytes = hp.to_le_bytes();
            if let Some(tag) = l.fields.optional("Hp", HP)? {
                let fields = tag.fields(d)?;
                if let Some(h) = fields.optional("Value", "Int64Property")? {
                    p.replace(h.body.clone(), bytes.to_vec());
                } else {
                    let insert = tag_bytes("Value", "Int64Property", &bytes);
                    p.resize(tag, insert.len() as isize)?;
                    p.replace(fields.terminator..fields.terminator, insert);
                }
            } else {
                let mut body = tag_bytes("Value", "Int64Property", &bytes);
                body.extend(text("None"));
                p.field(l, "Hp", HP, body)?;
            }
            p.clear(l, "PhysicalHealth", HEALTH)?;
            p.clear(l, "PalReviveTimer", "FloatProperty")?;
        }
        if self.cure {
            p.clear(l, "WorkerSick", SICK)?;
        }
        if self.san {
            p.field(
                l,
                "SanityValue",
                "FloatProperty",
                100f32.to_le_bytes().to_vec(),
            )?;
        }
        if let Some(food) = self.food {
            p.field(
                l,
                "FullStomach",
                "FloatProperty",
                food.to_le_bytes().to_vec(),
            )?;
        }
        p.resize_pal(l, p.delta - start)
    }

    fn check(&self, d: &[u8], l: &Layout) -> Result<()> {
        let f = &l.fields;
        if let Some(hp) = self.hp {
            ensure!(
                f.get("Hp", HP)?
                    .fields(d)?
                    .get("Value", "Int64Property")?
                    .value::<8>(d)?
                    == hp.to_le_bytes()
                    && !f.map.contains_key("PhysicalHealth")
                    && !f.map.contains_key("PalReviveTimer"),
                "HPの再確認に失敗しました"
            );
        }
        ensure!(
            !self.cure || !f.map.contains_key("WorkerSick"),
            "病気の解除を確認できません"
        );
        for (k, v) in [
            ("SanityValue", self.san.then_some(100.)),
            ("FullStomach", self.food),
        ] {
            if let Some(v) = v {
                ensure!(
                    f.get(k, "FloatProperty")?.value::<4>(d)? == v.to_le_bytes(),
                    "回復値の再確認に失敗しました"
                )
            }
        }
        Ok(())
    }
}

type Plan = BTreeMap<usize, Recovery>;

fn add(
    form: &mut Form<'_>,
    key: &str,
    label: &str,
    list: &[(usize, Recovery)],
    out: &mut Plan,
) -> Result<()> {
    let empty = Recovery::default();
    let mut opts = vec![(EMPTY.to_owned(), "変更なし".to_owned())];
    for (action, name) in ACTIONS {
        let n = list
            .iter()
            .filter(|(_, r)| r.filter(action) != empty)
            .count();
        if n > 0 {
            let revive = list.iter().filter(|(_, r)| r.filter(action).revive).count();
            let label = if revive > 0 {
                format!("{name}　{n} 体（蘇生 {revive} 体）")
            } else {
                format!("{name}　{n} 体")
            };
            opts.push((action.into(), label));
        }
    }
    let detail = if form.mode == Mode::Cheat {
        "HPは推定値。蘇生は戦闘不能の記録がある個体のみ"
    } else {
        "満腹度・正気度を回復。HP・蘇生・治療は Extended mode 専用"
    };
    if let Some(v) = form.add(
        SECTION,
        key,
        label,
        detail,
        EMPTY,
        Control::Choice(Arc::new(opts)),
    )? {
        for &(i, r) in list {
            let selected = r.filter(&v);
            if selected != empty {
                ensure!(
                    out.insert(i, selected).is_none(),
                    "同じ個体が複数の回復対象に含まれています"
                );
            }
        }
    }
    Ok(())
}

pub(super) fn plan(
    form: &mut Form<'_>,
    w: &World,
    player: usize,
    d: &[u8],
    parsed: &Parsed,
) -> Result<Plan> {
    let mut scopes = BTreeMap::<Location, Vec<_>>::new();
    for (i, p) in parsed.pals.iter().enumerate() {
        if form.scoped(w, player, parsed, i) {
            let r = Recovery::inspect(form.game, form.mode, p, &parsed.layouts[i], d)?;
            if r != Recovery::default() {
                scopes.entry(p.location).or_default().push((i, r));
            }
        }
    }
    let mut out = Plan::new();
    if scopes.len() > 1 {
        let all = scopes.values().flatten().copied().collect::<Vec<_>>();
        add(
            form,
            "restore/all",
            "手持ちパル・パルボックス・同ギルドの拠点",
            &all,
            &mut out,
        )?;
    }
    for (scope, list) in &scopes {
        let (key, name) = match scope {
            Location::Party => ("party".into(), "手持ちパル".into()),
            Location::Box => ("box".into(), "パルボックス".into()),
            Location::Camp(i) => (format!("camp/{i}"), format!("拠点 {i}")),
            _ => unreachable!(),
        };
        add(
            form,
            &format!("restore/{key}"),
            &format!("{name}　一括回復"),
            list,
            &mut out,
        )?;
    }
    // Which pals are sick, hungry or acting up, with what it does (the
    // game shows a face and a short tag only).
    let sick = sickness(form.game);
    let events = worker_events(form.game);
    for (i, p) in parsed.pals.iter().enumerate() {
        if !form.scoped(w, player, parsed, i) {
            continue;
        }
        let f = &parsed.layouts[i].fields;
        let text = |key: &str, ty: &str| -> Option<String> {
            let t = f.optional(key, ty).ok()??;
            let v = t.text(d).ok()?;
            let v = v.rsplit("::").next().unwrap_or_default().to_owned();
            (!v.is_empty() && v != "None" && v != "Default").then_some(v)
        };
        let mut states: Vec<(String, String)> = vec![];
        if let Some(k) = text("WorkerSick", SICK) {
            states.push(
                sick.get(&k)
                    .cloned()
                    .unwrap_or_else(|| (k.clone(), String::new())),
            );
        }
        if let Some(k) = text("HungerType", "EnumProperty:EPalStatusHungerType") {
            states.push(match k.as_str() {
                "Hunger" => ("空腹".into(), "作業速度 −10%".into()),
                "Starvation" => ("飢餓".into(), "作業速度 −20%".into()),
                _ => (k.clone(), String::new()),
            });
        }
        if let Some(k) = text(
            "BaseCampWorkerEventType",
            "EnumProperty:EPalBaseCampWorkerEventType",
        ) {
            states.push(
                events
                    .get(&k)
                    .cloned()
                    .unwrap_or_else(|| (k.clone(), String::new())),
            );
        }
        if states.is_empty() {
            continue;
        }
        let names = states
            .iter()
            .map(|s| s.0.as_str())
            .collect::<Vec<_>>()
            .join("・");
        let detail = states
            .iter()
            .filter(|s| !s.1.is_empty())
            .map(|s| format!("{}：{}", s.0, s.1))
            .collect::<Vec<_>>()
            .join("　");
        form.add(
            "状態異常の個体",
            &format!("restore/state/{}", id(p.instance)),
            &format!("{}　{names}", display(form.game, p)),
            &detail,
            names.clone(),
            Control::ReadOnly,
        )?;
    }
    for entry in scopes.values().flatten() {
        let p = &parsed.pals[entry.0];
        add(
            form,
            &format!("restore/one/{}", id(p.instance)),
            &display(form.game, p),
            std::slice::from_ref(entry),
            &mut out,
        )?;
    }
    Ok(out)
}

pub(super) fn apply(
    form: &mut Form<'_>,
    w: &World,
    player: usize,
    d: &[u8],
    parsed: &Parsed,
    updates: &mut Updates,
) -> Result<()> {
    let actions = plan(form, w, player, d, parsed)?;
    ensure!(
        !actions.is_empty()
            && form
                .fields
                .iter()
                .filter(|s| form.changes.contains_key(&s.key))
                .count()
                == form.changes.len(),
        "回復対象を照合できません"
    );
    let mut patch = Patches::default();
    let mut changed = HashSet::new();
    for (&i, r) in &actions {
        ensure!(
            changed.insert(parsed.pals[i].instance),
            "回復対象が重複しています"
        );
        r.write(d, &parsed.layouts[i], &mut patch)?;
    }
    patch.resize(&parsed.characters, patch.delta)?;
    patch.resize(&parsed.world, patch.delta)?;
    let after = patch.finish(d)?;
    let verified = parse(w, &after)?;
    // The bars are what this changes; everything else must read back the
    // same, and the bars of Pals outside the plan too.
    ensure!(
        verified.pals.len() == parsed.pals.len()
            && verified
                .pals
                .iter()
                .zip(&parsed.pals)
                .enumerate()
                .all(|(i, (a, b))| {
                    let mut a = a.clone();
                    if actions.contains_key(&i) {
                        a.vitals = b.vitals;
                    }
                    a == *b
                }),
        "回復対象外の個体情報が変更されました"
    );
    for (&i, r) in &actions {
        r.check(&after, &verified.layouts[i])?;
    }
    w.setting_write(updates, Path::new(files::LEVEL), &after)?;
    super::super::transform::cache_refresh(w, player, updates, &changed)
}

/// Each sickness by its type: the game's name, and what it does and
/// takes to cure (DT_BaseCampWorkerSickDataTable).
fn sickness(g: &Game) -> std::collections::HashMap<String, (String, String)> {
    let texts = g.assets.texts("DT_UI_Common_Text").unwrap_or_default();
    let Ok(t) = g.assets.data_table("DT_BaseCampWorkerSickDataTable") else {
        return Default::default();
    };
    let mut out = std::collections::HashMap::new();
    for (key, row) in &t.rows {
        let n = |f: &str| row.get(f).and_then(|v| v.number()).unwrap_or(0.);
        let name = texts
            .get(&format!(
                "common_condition_name_{}",
                key.to_ascii_lowercase()
            ))
            .cloned()
            .unwrap_or_else(|| key.clone());
        let mut parts = vec![];
        for (f, label) in [
            ("WorkSpeed", "作業速度"),
            ("MoveSpeed", "移動速度"),
            ("SatietyDecrease", "満腹度の減り"),
        ] {
            let v = n(f);
            if v != 0. {
                parts.push(format!(
                    "{label} {}{}%",
                    if v > 0. { "+" } else { "−" },
                    v.abs()
                ));
            }
        }
        let rank = n("EffectiveItemRank");
        if rank > 0. {
            parts.push(format!("効く薬のランク {rank} 以上"));
        }
        let rate = n("RecoveryProbabilityPercentageInPalBox");
        if rate > 0. {
            parts.push(format!("パルボックスで自然に治る確率 {rate}%"));
        }
        out.insert(key.clone(), (name, parts.join("・")));
    }
    out
}

/// Each camp worker event by its type: the game's own label and the
/// sanity that sets it off (DT_BaseCampWorkerEventDataTable).
fn worker_events(g: &Game) -> std::collections::HashMap<String, (String, String)> {
    let Ok(t) = g.assets.data_table("DT_BaseCampWorkerEventDataTable") else {
        return Default::default();
    };
    t.rows
        .iter()
        .map(|(key, row)| {
            let name = row
                .get("Debug_DisplayName")
                .and_then(|v| v.text())
                .unwrap_or(key)
                .to_owned();
            let san = row
                .get("TriggerSanity")
                .and_then(|v| v.number())
                .unwrap_or(0.);
            let detail = if san > 0. {
                format!("正気度 {san} 以下で起きる作業イベント")
            } else {
                "作業イベント".to_owned()
            };
            (key.clone(), (name, detail))
        })
        .collect()
}
