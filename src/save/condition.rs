//! The world is authoritative for each Pal. Local presets cache a parameter
//! snapshot in addition to the instance key. Always write those together.
use super::{
    Location, Pal, WORK_IDS, World,
    edit::{Patches, tag_bytes, text_value as text},
    files, food_buffs,
    gvas::{self, Fields, Guid, Tag},
    roster::{self, Layout, Parsed},
    settings::{Changes, Control, Setting, Updates},
};
use crate::gate::{Game, Mode, WORK_LABELS, cheat_only};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};

#[path = "condition_loadout.rs"]
mod loadout;
pub(super) use loadout::deploy;
#[path = "condition_recovery.rs"]
mod recovery;

const CONDITION: &str = "パルの状態";
const PROFILE: &str = "パルの個性";
const WORK: &str = "作業の許可";
const PRESET: &str = "手持ちプリセット";
const ARRAY: &str = "ArrayProperty:StructProperty";
const PARAM: &str = "StructProperty:PalIndividualCharacterSaveParameter";
const FLAG: &str = "BoolProperty";
const EMPTY: &str = "-";
const WORK_INFO: &str = "StructProperty:PalWorkSuitabilityPreferenceInfo";
const ENUM_LIST: &str = "ArrayProperty:EnumProperty";

fn replace(p: &mut Patches, t: &Tag, bytes: Vec<u8>) -> Result<()> {
    p.resize(t, bytes.len() as isize - t.body.len() as isize)?;
    p.replace(t.body.clone(), bytes);
    Ok(())
}
fn toggle(p: &mut Patches, f: &Fields, name: &str, state: bool) -> Result<()> {
    if let Some(t) = f.optional(name, FLAG)? {
        let pos = t.size_offset + 8;
        p.replace(pos..pos + 1, vec![u8::from(state)]);
    } else if state {
        p.replace(f.terminator..f.terminator, tag_bytes(name, FLAG, &[]));
    }
    Ok(())
}
fn id(key: Guid) -> String {
    format!("{:032x}", u128::from_le_bytes(key))
}
fn number(min: i64, max: i64, step: i64) -> Control {
    Control::Number { min, max, step }
}
pub(super) fn display(g: &Game, pal: &Pal, box_cap: u32) -> String {
    let place = match pal.location {
        Location::Party => "手持ちパル".to_string(),
        Location::Box => "パルボックス".into(),
        Location::Camp(i) => format!("拠点{i}"),
        _ => "その他".into(),
    };
    let species = g
        .assets
        .character(&pal.id, pal.npc.as_deref())
        .unwrap_or_else(|| pal.id.clone());
    let nickname = &pal.stats.training.nickname;
    let title = if nickname.is_empty() || *nickname == species {
        species
    } else {
        format!("{species}（{nickname}）")
    };
    let width = match pal.location {
        Location::Party => 1,
        Location::Box => box_width(box_cap),
        _ => 2,
    };
    format!("{place} {:0width$}　{title}", pal.slot)
}

pub(super) fn box_width(cap: u32) -> usize {
    cap.to_string().len().max(2)
}

pub(super) fn box_cap(w: &World, player: usize, parsed: &Parsed) -> u32 {
    parsed
        .routes
        .caps
        .get(&w.profiles[player].storage)
        .copied()
        .unwrap_or_default()
}

// Only previously registered, positive-count skins with an explicit matching
// character ID in the game's skin table can be assigned.
fn skins(
    w: &World,
    player: usize,
    g: &Game,
    updates: &Updates,
) -> Result<HashMap<String, Vec<String>>> {
    let path = w
        .files
        .as_ref()
        .context("ワールドがありません")?
        .players()
        .nth(player)
        .context("プレイヤーがありません")?;
    let d = w.setting_read(updates, path)?;
    let save = gvas::open(&d, "/Script/Pal.PalWorldPlayerSaveGame")?
        .get("SaveData", "StructProperty:PalWorldPlayerSaveData")?
        .fields(&d)?;
    ensure!(
        save.guid(&d, "PlayerUId")? == w.profiles[player].user,
        "所有者が一致しません"
    );
    let Some(t) = save.optional("SkinInventoryInfo", "StructProperty:PalSkinInventoryInfo")? else {
        return Ok(HashMap::new());
    };
    let info = t.fields(&d)?;
    let Some(list) = info.optional("InGameData", ARRAY)? else {
        return Ok(HashMap::new());
    };
    let (n, mut rows) = list
        .reader(&d)
        .struct_array("InGameData", "StructProperty:PalSkinInGameItemData")?;
    let mut owned = HashSet::new();
    for _ in 0..n {
        let slot = rows.fields()?;
        if let Some(count) = slot.optional("Num", "IntProperty")?
            && i32::from_le_bytes(count.value(&d)?) == 1
        {
            owned.insert(slot.get("SkinName", "NameProperty")?.text(&d)?);
        }
    }
    rows.done()?;
    let (names, d) = g.assets.table("DT_SkinDataTable")?;
    let u32at = |i: usize| -> Result<usize> {
        Ok(u32::from_le_bytes(
            d.get(i..i + 4)
                .context("スキン表の範囲外です")?
                .try_into()?,
        ) as usize)
    };
    let name = |i: usize| -> Result<String> {
        let s = names.get(u32at(i)?).context("スキンIDが不明です")?;
        let n = u32at(i + 4)?;
        Ok(if n == 0 {
            s.clone()
        } else {
            format!("{s}_{}", n - 1)
        })
    };
    let mut known = HashMap::<String, Vec<String>>::new();
    let mut pos = 24;
    let count = u32at(20)?;
    ensure!(count <= 10_000, "スキン表の行数が不正です");
    for _ in 0..count {
        let span = match d.get(pos + 8..pos + 11) {
            Some([128, 17, 24]) => 41,
            Some([128, 17, 88]) => 40,
            _ => anyhow::bail!("スキン形式が不明です"),
        };
        let skin = name(pos)?;
        if owned.contains(&skin)
            && name(pos + 11)? == skin
            && name(pos + 20)? == "PalCharacterClass"
        {
            known
                .entry(name(pos + 28)?.to_ascii_lowercase())
                .or_default()
                .push(skin);
        }
        pos += span;
    }
    ensure!(pos + 4 == d.len(), "スキン表の末尾が不正です");
    Ok(known)
}

struct Form<'a> {
    box_cap: u32,
    mode: Mode,
    game: &'a Game,
    food: &'a food_buffs::Menu,
    changes: &'a Changes,
    fields: Vec<Setting>,
}
impl Form<'_> {
    fn add(
        &mut self,
        section: &str,
        key: &str,
        name: &str,
        detail: &str,
        value: impl ToString,
        control: Control,
    ) -> Result<Option<String>> {
        let mut s = Setting {
            category: None,
            section: section.into(),
            key: key.into(),
            name: name.into(),
            detail: detail.into(),
            value: value.to_string(),
            control,
        };
        let mut result = None;
        if let Some(v) = self.changes.get(key) {
            s.check(v)?;
            let v = if matches!(s.control, Control::Number { .. }) {
                v.parse::<i64>()?.to_string()
            } else {
                v.clone()
            };
            if v != s.value {
                s.value = v.clone();
                result = Some(v);
            }
        }
        self.fields.push(s);
        Ok(result)
    }
    fn state(
        &mut self,
        d: &[u8],
        pal: &Pal,
        l: &Layout,
        patch: &mut Patches,
        styles: &HashMap<String, Vec<String>>,
        player_uid: Guid,
    ) -> Result<()> {
        let label = display(self.game, pal, self.box_cap);
        let f = &l.fields;
        let prefix = id(pal.instance);
        let key = |field: &str| format!("{prefix}/{field}");
        let cheat = self.mode == Mode::Cheat;
        let delta = patch.delta;
        for (field, title) in [
            ("FriendshipOtomoSec", "手持ち"),
            ("FriendshipActiveOtomoSec", "召喚"),
            ("FriendshipBasecampSec", "拠点"),
        ] {
            let Some(t) = f.optional(field, "IntProperty")? else {
                continue;
            };
            let old = i32::from_le_bytes(t.value(d)?);
            if old < 0 {
                continue;
            }
            let (title, max, detail) = (
                format!("信頼度・{title}"),
                299,
                "前回の加算から経過した秒数",
            );
            if let Some(v) = self.add(
                CONDITION,
                &key(field),
                &format!("{label}　{title}"),
                detail,
                old,
                number(0, max, 1),
            )? {
                patch.replace(t.body.clone(), v.parse::<i32>()?.to_le_bytes().to_vec());
            }
        }
        if let Some(status) = recovery::vitals(d, f)?
            && !status.dying
        {
            let old = status.hp;
            if let Some(value) = status.value {
                let max = if cheat { 1_000_000_000 } else { old };
                let detail = self.game.estimated_hp(pal).map_or_else(
                    || "1,000 で 1HP。通常は現在値まで".to_string(),
                    |hp| format!("推定最大HP {:.3}　入力は 1HP＝1,000", hp as f64 / 1000.),
                );
                if let Some(v) = self.add(
                    CONDITION,
                    &key("Hp"),
                    &format!("{label}　HP"),
                    &detail,
                    old,
                    number(1, max, 1000),
                )? {
                    patch.replace(value, v.parse::<i64>()?.to_le_bytes().to_vec());
                }
            }
            for (field, title) in [("FullStomach", "満腹度"), ("SanityValue", "SAN")] {
                let t = f.optional(field, "FloatProperty")?;
                if t.is_none() && field == "FullStomach" {
                    continue;
                }
                let old = t
                    .map(|t| t.value(d).map(f32::from_le_bytes))
                    .transpose()?
                    .unwrap_or(100.);
                if !old.is_finite() || old < 0. {
                    continue;
                }
                let (limit, detail) = if field == "SanityValue" {
                    (100, "0〜100　整数表示".to_string())
                } else {
                    let cap = self.game.growth(pal).and_then(|g| g.max_food);
                    (
                        if cheat {
                            2000
                        } else {
                            cap.map(i64::from).unwrap_or(old.floor() as i64)
                        },
                        cap.map_or_else(
                            || "上限不明。通常は現在値まで".to_string(),
                            |n| format!("種族上限 {n}　整数表示"),
                        ),
                    )
                };
                if let Some(v) = self.add(
                    CONDITION,
                    &key(field),
                    &format!("{label}　{title}"),
                    &detail,
                    if field == "FullStomach"
                        && !cheat
                        && self.game.growth(pal).and_then(|g| g.max_food).is_none()
                    {
                        old.floor() as i64
                    } else {
                        old.round() as i64
                    },
                    number(0, limit, 1),
                )? {
                    patch.field(
                        l,
                        field,
                        "FloatProperty",
                        (v.parse::<i64>()? as f32).to_le_bytes().to_vec(),
                    )?;
                }
            }
        }
        self.food_effect(d, pal, l, patch, &label, &prefix)?;
        for (field, title, help, restricted) in [
            (
                "IsRarePal",
                "希少個体",
                "変更は個体の「種族・形態」から",
                true,
            ),
            (
                "bDisableSaleInPalLost",
                "ロスト時の販売禁止",
                "販売に関する既存フラグ",
                false,
            ),
            (
                "bIsExcludedFromTeamMission",
                "遠征候補から除外",
                "遠征の選択候補に関するフラグ",
                false,
            ),
        ] {
            let current = f.flag(field)?;
            let control = if restricted {
                Control::ReadOnly
            } else {
                Control::Toggle
            };
            if let Some(v) = self.add(
                PROFILE,
                &key(field),
                &format!("{label}　{title}"),
                help,
                u8::from(current),
                control,
            )? {
                toggle(patch, f, field, v == "1")?;
            }
        }
        let styles = styles.get(&pal.id.to_ascii_lowercase());
        if let Some(v) = self.changes.get(&key("SkinName")) {
            ensure!(
                v == EMPTY || styles.is_some_and(|options| options.contains(v)),
                "{label} に設定できないスキンです。所持状況を確認してください"
            );
        }
        let owner = f
            .optional("OwnerPlayerUId", "StructProperty:Guid")?
            .map(|t| t.value::<16>(d))
            .transpose()?;
        if let Some(options) = styles
            && pal.skin.as_ref().is_none_or(|k| options.contains(k))
            && let Some(owner) = owner
            && owner == player_uid
            && f.map.get("SkinAppliedCharacterId").is_none_or(|t| {
                t.value::<16>(d)
                    .is_ok_and(|id| id == owner || id == [0; 16])
            })
        {
            let choices = std::iter::once((EMPTY.to_string(), "標準".to_owned()))
                .chain(options.iter().map(|k| (k.clone(), k.clone())))
                .collect();
            if let Some(v) = self.add(
                PROFILE,
                &key("SkinName"),
                &format!("{label}　スキン"),
                "本体の対象種と所持記録を照合",
                pal.skin.as_deref().unwrap_or(EMPTY),
                Control::Choice(Arc::new(choices)),
            )? {
                if v == EMPTY {
                    patch.clear(l, "SkinName", "NameProperty")?;
                    patch.clear(l, "SkinAppliedCharacterId", "StructProperty:Guid")?;
                } else {
                    patch.field(l, "SkinName", "NameProperty", text(&v))?;
                    patch.field(
                        l,
                        "SkinAppliedCharacterId",
                        "StructProperty:Guid",
                        owner.to_vec(),
                    )?;
                }
            }
        }
        self.work(d, pal, l, patch, &label)?;
        patch.resize_pal(l, patch.delta - delta)
    }
    fn work(
        &mut self,
        d: &[u8],
        pal: &Pal,
        l: &Layout,
        p: &mut Patches,
        label: &str,
    ) -> Result<()> {
        let Some(growth) = self.game.growth(pal) else {
            return Ok(());
        };
        let allowed = growth.base;
        let name = "WorkSuitabilityOptionInfo";
        let list = "OffWorkSuitabilityList";
        let parent = l.fields.optional(name, WORK_INFO)?;
        let fields = parent.map(|t| t.fields(d)).transpose()?;
        let tag = fields
            .as_ref()
            .map(|f| f.optional(list, ENUM_LIST))
            .transpose()?
            .flatten();
        let mut off = vec![];
        if let Some(t) = tag {
            let mut r = t.reader(d);
            for _ in 0..r.count(256)? {
                off.push(r.string()?);
            }
            r.done()?;
        }
        let current = l
            .fields
            .optional("CurrentWorkSuitability", "EnumProperty:EPalWorkSuitability")?
            .map(|t| t.text(d))
            .transpose()?;
        let mut changed = false;
        for (i, &rank) in allowed.iter().enumerate() {
            if rank == 0 {
                continue;
            }
            let field = format!("EPalWorkSuitability::{}", WORK_IDS[i]);
            let key = format!("{}/work/{}", id(pal.instance), WORK_IDS[i]);
            let on = !off.contains(&field);
            if let Some(v) = self.add(
                WORK,
                &key,
                &format!("{label}　{}", WORK_LABELS[i]),
                "種族の適性がある作業を許可。現在の作業は停止不可",
                u8::from(on),
                Control::Toggle,
            )? {
                if v == "1" {
                    off.retain(|x| x != &field);
                } else {
                    ensure!(
                        current.as_ref() != Some(&field),
                        "作業中のパルです。その作業を終えてから変更してください"
                    );
                    off.push(field);
                }
                changed = true;
            }
        }
        if !changed {
            return Ok(());
        }
        let mut bytes = (off.len() as u32).to_le_bytes().to_vec();
        for field in off {
            bytes.extend(text(&field));
        }
        if let (Some(parent), Some(fields)) = (parent, fields.as_ref()) {
            let delta = p.delta;
            if let Some(t) = tag {
                replace(p, t, bytes)?;
            } else {
                p.replace(
                    fields.terminator..fields.terminator,
                    tag_bytes(list, ENUM_LIST, &bytes),
                );
            }
            p.resize(parent, p.delta - delta)?;
        } else {
            let mut info = tag_bytes(list, ENUM_LIST, &bytes);
            info.extend(text("None"));
            p.field(l, name, WORK_INFO, info)?;
        }
        Ok(())
    }
    /// A pal's food effect, as the player's: shown for pals that have ever
    /// eaten for one and for those in the party or at a camp, where one may
    /// be given. The set must not change with the edit itself.
    fn food_effect(
        &mut self,
        d: &[u8],
        pal: &Pal,
        l: &Layout,
        patch: &mut Patches,
        label: &str,
        prefix: &str,
    ) -> Result<()> {
        let f = &l.fields;
        let (food, left) = food_buffs::current(d, f)?;
        let active = matches!(pal.location, Location::Party | Location::Camp(_));
        if !active && !food_buffs::eaten(f)? {
            return Ok(());
        }
        let cheat = self.mode == Mode::Cheat;
        let (food_key, time_key) = (format!("{prefix}/buff/food"), format!("{prefix}/buff/time"));
        let chosen = self
            .add(
                food_buffs::SECTION,
                &food_key,
                &format!("{label}　食事効果"),
                "最後に食べた料理・薬の効果。ブーストガンなどの効果は保存されません",
                &food,
                self.food.control(cheat, &food),
            )?
            .unwrap_or_else(|| food.clone());
        let timed = self.add(
            food_buffs::SECTION,
            &time_key,
            &format!("{label}　食事効果の残り時間"),
            "秒。0 で終了",
            left,
            number(0, if cheat { food_buffs::LONGEST } else { left }, 10),
        )?;
        if !self.changes.contains_key(&food_key) && !self.changes.contains_key(&time_key) {
            return Ok(());
        }
        food_buffs::time_without_food(&chosen, self.changes.get(&time_key))?;
        let seconds = if chosen == food_buffs::NONE {
            0
        } else if let Some(v) = &timed {
            v.parse()?
        } else if chosen != food {
            self.food.seconds(&chosen)
        } else {
            left
        };
        if chosen == food && seconds == left {
            return Ok(());
        }
        ensure!(
            cheat || (seconds <= left && (chosen == food || chosen == food_buffs::NONE)),
            "食事効果の追加・延長は Extended mode 専用です"
        );
        food_buffs::write(patch, f, &chosen, seconds, |p, key, ty, payload| {
            p.field(l, key, ty, payload)
        })?;
        for field in self.fields.iter_mut().rev().take(2) {
            if field.key == food_key {
                field.value = if seconds > 0 {
                    chosen.clone()
                } else {
                    food_buffs::NONE.into()
                };
            } else if field.key == time_key {
                field.value = seconds.to_string();
            }
        }
        Ok(())
    }
    fn eligible(&self, pal: &Pal) -> bool {
        pal.editable && (self.mode == Mode::Cheat || !cheat_only(pal))
    }
    fn scoped(&self, w: &World, player: usize, parsed: &Parsed, i: usize) -> bool {
        let profile = &w.profiles[player];
        let members = &parsed.routes.members;
        let pal = &parsed.pals[i];
        self.eligible(pal)
            && match pal.location {
                Location::Party | Location::Box => pal.player == Some(player),
                Location::Camp(n) => {
                    w.owned_camp_member(player, n, pal)
                        && members
                            .get(&profile.instance)
                            .zip(members.get(&pal.instance))
                            .is_some_and(|(a, b)| {
                                a.0 == b.0 && a.1 == profile.user && b.1 == parsed.layouts[i].uid
                            })
                }
                _ => false,
            }
    }
    fn world(
        &mut self,
        w: &World,
        player: usize,
        d: &[u8],
        parsed: &Parsed,
        styles: &HashMap<String, Vec<String>>,
    ) -> Result<Patches> {
        let mut p = Patches::default();
        for (i, (pal, l)) in parsed.pals.iter().zip(&parsed.layouts).enumerate() {
            if self.scoped(w, player, parsed, i) {
                self.state(d, pal, l, &mut p, styles, w.profiles[player].user)?;
            }
        }
        p.resize(&parsed.characters, p.delta)?;
        p.resize(&parsed.world, p.delta)?;
        Ok(p)
    }

    fn presets(
        &mut self,
        d: &[u8],
        level: &[u8],
        parsed: &Parsed,
        player: usize,
        uid: Guid,
    ) -> Result<Patches> {
        let mut patch = Patches::default();
        let top = gvas::open(d, "/Script/Pal.PalLocalWorldSaveGame")?;
        let root = top.get("SaveData", "StructProperty:PalLocalSaveData")?;
        let data = root.fields(d)?;
        let key = "Local_OtomoLoadoutSaveData";
        let Some(outer) = data.optional(key, ARRAY)? else {
            return Ok(patch);
        };
        let (n, inner) = outer
            .reader(d)
            .array_tag(key, "StructProperty:PalOtomoLoadoutData")?;
        let mut presets = inner.reader(d);
        let mut candidates = HashMap::new();
        let mut choices = vec![(EMPTY.to_string(), "空き枠".to_owned())];
        for (pal, layout) in parsed.pals.iter().zip(&parsed.layouts) {
            if !self.eligible(pal)
                || pal.player != Some(player)
                || !matches!(pal.location, Location::Party | Location::Box)
            {
                continue;
            }
            let key = id(pal.instance);
            choices.push((key.clone(), display(self.game, pal, self.box_cap)));
            candidates.insert(key, (pal, layout));
        }
        let options = Arc::new(choices);
        for i in 1..=n {
            let card = presets.fields()?;
            let group = format!("セット {i}");
            if let Some(t) = card.optional("PresetName", "StrProperty")? {
                let name = t.text(d)?;
                if let Some(v) = self.add(
                    PRESET,
                    &format!("preset/{i}/title"),
                    &format!("{group}　名前"),
                    "空にすると既定名に戻ります",
                    &name,
                    Control::Text(24),
                )? {
                    ensure!(
                        (v.is_empty() || !v.trim().is_empty()) && !v.contains(['<', '>']),
                        "セット名が不正です"
                    );
                    replace(&mut patch, t, text(&v))?;
                }
            }
            let parent = card.get("LoadoutPals", ARRAY)?;
            let (len, items) = parent
                .reader(d)
                .array_tag("LoadoutPals", "StructProperty:PalOtomoLoadoutElementData")?;
            ensure!(len <= 5, "手持ちプリセットの枠数が想定外です");
            let mut rows = items.reader(d);
            let start = patch.delta;
            let mut used = HashSet::new();
            let mut duplicate = false;
            let mut changed = false;
            for j in 1..=len {
                let slot = rows.fields()?;
                let key = slot
                    .get("PalInstanceID", "StructProperty:PalInstanceID")?
                    .fields(d)?;
                let instance = key.guid(d, "InstanceId")?;
                let source = id(instance);
                let active = slot.flag("ValidState")?;
                let value = if active { source.as_str() } else { EMPTY };
                let parameter = slot.get("SaveParameter", PARAM)?;
                let field = parameter.fields(d)?;
                if active {
                    let cached_id = field.get("CharacterID", "NameProperty")?.text(d)?;
                    let owner = field.guid(d, "OwnerPlayerUId")?;
                    let player_key = key.guid(d, "PlayerUId")?;
                    if owner != uid
                        || !candidates
                            .get(value)
                            .is_some_and(|(pal, l)| pal.id == cached_id && l.uid == player_key)
                    {
                        duplicate |= !used.insert(source.clone());
                        self.add(
                            PRESET,
                            &format!("preset/{i}/{j}"),
                            &format!("{group}　枠 {j}"),
                            "現在の手持ち・ボックスと照合できない登録",
                            &cached_id,
                            Control::ReadOnly,
                        )?;
                        continue;
                    }
                }
                let selected = self.add(
                    PRESET,
                    &format!("preset/{i}/{j}"),
                    &format!("{group}　枠 {j}"),
                    "同じセット内の重複不可。手持ち・ボックスから選択",
                    value,
                    Control::Choice(options.clone()),
                )?;
                let next = selected.as_deref().unwrap_or(value);
                if next != EMPTY && !used.insert(next.to_owned()) {
                    duplicate = true;
                }
                if selected.is_none() {
                    continue;
                }
                changed = true;
                toggle(&mut patch, &slot, "ValidState", next != EMPTY)?;
                if next == EMPTY {
                    continue;
                }
                let (pal, layout) = candidates
                    .get(next)
                    .context("プリセットに指定できない個体です")?;
                for (k, b) in [("PlayerUId", layout.uid), ("InstanceId", pal.instance)] {
                    patch.replace(key.get(k, "StructProperty:Guid")?.body.clone(), b.to_vec());
                }
                replace(
                    &mut patch,
                    parameter,
                    level[layout.parameter.body.clone()].to_vec(),
                )?;
            }
            rows.done()?;
            ensure!(
                !changed || !duplicate,
                "{group} で同じ個体を複数の枠に指定できません"
            );
            patch.resize(&items, patch.delta - start)?;
            patch.resize(parent, patch.delta - start)?;
        }
        presets.done()?;
        patch.resize(&inner, patch.delta)?;
        patch.resize(outer, patch.delta)?;
        patch.resize(root, patch.delta)?;
        Ok(patch)
    }
}

fn parse(w: &World, data: &[u8]) -> Result<Parsed> {
    let parsed = roster::parse(data, &w.profiles, true)?;
    ensure!(parsed.writable, "ワールドの形式を確認できません");
    Ok(parsed)
}
fn with_local(w: &World, player: usize) -> bool {
    w.is_host(player)
        && w.files
            .as_ref()
            .is_some_and(|f| f.contains(Path::new("LocalData.sav")))
}
pub(super) fn inspect(w: &World, player: usize, g: &Game, mode: Mode) -> Result<Vec<Setting>> {
    let updates = Updates::new();
    let d = w.setting_read(&updates, Path::new(files::LEVEL))?;
    let parsed = parse(w, &d)?;
    let menu = food_buffs::Menu::load(g)?;
    let mut form = Form {
        box_cap: box_cap(w, player, &parsed),
        mode,
        game: g,
        food: &menu,
        changes: &Changes::new(),
        fields: vec![],
    };
    let styles = skins(w, player, g, &updates)?;
    recovery::plan(&mut form, w, player, &d, &parsed)?;
    form.world(w, player, &d, &parsed, &styles)?;
    if with_local(w, player) {
        let local = w.setting_read(&updates, Path::new("LocalData.sav"))?;
        loadout::manage(
            &mut form,
            &local,
            &d,
            &parsed,
            player,
            w.profiles[player].user,
        )?;
        form.presets(&local, &d, &parsed, player, w.profiles[player].user)?;
    }
    Ok(form.fields)
}

pub(super) fn apply(
    w: &World,
    player: usize,
    g: &Game,
    mode: Mode,
    changes: &Changes,
    updates: &mut Updates,
) -> Result<()> {
    let path = Path::new(files::LEVEL);
    let mut d = w.setting_read(updates, path)?;
    let mut parsed = parse(w, &d)?;
    let menu = food_buffs::Menu::load(g)?;
    let mut form = Form {
        box_cap: box_cap(w, player, &parsed),
        mode,
        game: g,
        food: &menu,
        changes,
        fields: vec![],
    };
    let mut verify = Form {
        box_cap: box_cap(w, player, &parsed),
        mode,
        game: g,
        food: &menu,
        changes: &Changes::new(),
        fields: vec![],
    };
    if changes.keys().any(|key| key.starts_with("restore/")) {
        ensure!(
            changes.keys().all(|key| key.starts_with("restore/")),
            "回復は他の状態変更と分けて反映してください"
        );
        return recovery::apply(&mut form, w, player, &d, &parsed, updates);
    }
    if changes.keys().any(|key| key.starts_with("preset/manage/")) {
        ensure!(
            changes.len() == 1 && with_local(w, player),
            "手持ちプリセットの操作はホストのみ可能です。1 件ずつ反映してください"
        );
        let local = Path::new("LocalData.sav");
        let bytes = w.setting_read(updates, local)?;
        let uid = w.profiles[player].user;
        let after = loadout::manage(&mut form, &bytes, &d, &parsed, player, uid)?
            .context("手持ちプリセットを変更できません")?;
        verify.presets(&after, &d, &parsed, player, uid)?;
        return w.setting_write(updates, local, &after);
    }
    if changes.keys().any(|k| !k.starts_with("preset/")) {
        let styles = skins(w, player, g, updates)?;
        let patch = form.world(w, player, &d, &parsed, &styles)?;
        d = patch.finish(&d)?;
        parsed = parse(w, &d)?;
        verify.world(w, player, &d, &parsed, &styles)?;
        w.setting_write(updates, path, &d)?;
        if with_local(w, player) {
            let changed = changes
                .keys()
                .filter_map(|key| {
                    let (prefix, _) = key.split_once('/')?;
                    (prefix.len() == 32)
                        .then(|| u128::from_str_radix(prefix, 16).ok().map(u128::to_le_bytes))
                        .flatten()
                })
                .collect();
            super::transform::cache_refresh(w, player, updates, &changed)?;
        }
    }
    if changes.keys().any(|k| k.starts_with("preset/")) {
        ensure!(
            with_local(w, player),
            "ローカルの手持ちプリセットを確認できません"
        );
        let local = Path::new("LocalData.sav");
        let bytes = w.setting_read(updates, local)?;
        let uid = w.profiles[player].user;
        let patch = form.presets(&bytes, &d, &parsed, player, uid)?;
        let after = patch.finish(&bytes)?;
        verify.presets(&after, &d, &parsed, player, uid)?;
        w.setting_write(updates, local, &after)?;
    }
    let mut count = 0;
    ensure!(
        form.fields.len() == verify.fields.len(),
        "状態・プリセットの項目数が変わりました"
    );
    for (a, b) in form.fields.iter().zip(&verify.fields) {
        ensure!(
            a.key == b.key && a.value == b.value,
            "{} の更新結果が一致しません",
            a.name
        );
        if changes.contains_key(&a.key) {
            count += 1;
        }
    }
    ensure!(count == changes.len(), "パルの編集対象が不明です");
    Ok(())
}

impl World {
    /// Bring Pals back to full: fullness and SAN, and HP (with a revive or
    /// cure where the save records one) in cheat mode. `only` names one Pal
    /// by index; `None` takes every Pal the settings screen could restore
    /// (the player's party and box and their guild's camps). This goes
    /// through the settings screen's own plan and safety checks, so it
    /// restores nothing that screen would not. Returns the new world and
    /// how many Pals changed.
    pub fn restore_pals(
        &self,
        player: usize,
        g: &Game,
        mode: Mode,
        only: Option<usize>,
    ) -> Result<(World, usize)> {
        let fields = inspect(self, player, g, mode)?;
        let wanted = only
            .map(|i| {
                let p = self.pals.get(i).context("選択した個体がありません")?;
                ensure!(
                    matches!(
                        p.location,
                        Location::Party | Location::Box | Location::Camp(_)
                    ) && self.may_edit(player, p)
                        && self.find_pal(self.pal_key(p)) == Some(i),
                    "この個体は読み取り専用です。所属と操作権限を確認してください"
                );
                Ok::<_, anyhow::Error>(id(p.instance))
            })
            .transpose()?;
        let changes: Changes = fields
            .iter()
            .filter_map(|f| {
                let key = f.key.strip_prefix("restore/one/")?;
                if wanted.as_deref().is_some_and(|w| w != key) {
                    return None;
                }
                let Control::Choice(opts) = &f.control else {
                    return None;
                };
                opts.iter()
                    .any(|(v, _)| v == "all")
                    .then(|| (format!("condition/{}", f.key), "all".to_owned()))
            })
            .collect();
        ensure!(
            !changes.is_empty(),
            if mode == Mode::Cheat {
                "回復が必要な個体はありません"
            } else {
                "回復が必要な個体はありません（HP の回復は Extended mode のみ）"
            }
        );
        let n = changes.len();
        Ok((self.configure(player, g, mode, &changes)?, n))
    }
}

#[test]
fn storage_labels_use_the_number_of_digits_in_capacity() {
    for (cap, width) in [(99, 2), (100, 3), (999, 3), (1000, 4)] {
        assert_eq!(box_width(cap), width);
    }
}
