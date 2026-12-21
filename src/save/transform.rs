//! Identity-preserving changes to owned Pals.
use super::{
    edit::{Patches, text_value},
    gvas::{self, Guid},
    roster::{self, Layout},
    settings::Updates,
    *,
};
use crate::gate::{Game, Mode};
use std::collections::HashSet;

pub(super) fn cache_refresh(
    world: &World,
    player: usize,
    updates: &mut Updates,
    changed: &HashSet<Guid>,
) -> Result<()> {
    let path = Path::new("LocalData.sav");
    if changed.is_empty() || !world.files.as_ref().is_some_and(|f| f.contains(path)) {
        return Ok(());
    }
    let uid = world.profiles.get(player).context("所有者が不明です")?.user;
    let level = world.setting_read(updates, Path::new(files::LEVEL))?;
    let parsed = roster::parse(&level, &world.profiles, true)?;
    ensure!(parsed.writable, "対応版のワールドを確認できません");
    let bytes = world.setting_read(updates, path)?;
    let synchronize = |d: &[u8]| -> Result<Vec<u8>> {
        let root = gvas::open(d, "/Script/Pal.PalLocalWorldSaveGame")?;
        let save = root.get("SaveData", "StructProperty:PalLocalSaveData")?;
        let local = save.fields(d)?;
        let key = "Local_OtomoLoadoutSaveData";
        let Some(cards) = local.optional(key, training::ARRAY)? else {
            return Ok(d.to_vec());
        };
        let (count, inner) = cards
            .reader(d)
            .array_tag(key, "StructProperty:PalOtomoLoadoutData")?;
        let mut entries = inner.reader(d);
        let mut patch = Patches::default();
        for _ in 0..count {
            let entry = entries.fields()?;
            let slots = entry.get("LoadoutPals", training::ARRAY)?;
            let (n, elements) = slots
                .reader(d)
                .array_tag("LoadoutPals", "StructProperty:PalOtomoLoadoutElementData")?;
            ensure!(n <= 5, "手持ちプリセットの枠数が想定外です");
            let mut rows = elements.reader(d);
            let mut seen = HashSet::new();
            let delta = patch.delta;
            for _ in 0..n {
                let row = rows.fields()?;
                if !row.flag("ValidState")? {
                    continue;
                }
                let handle = row
                    .get("PalInstanceID", "StructProperty:PalInstanceID")?
                    .fields(d)?;
                let instance = handle.guid(d, "InstanceId")?;
                if !changed.contains(&instance) {
                    continue;
                }
                ensure!(seen.insert(instance), "セット内の個体が重複しています");
                let index = parsed
                    .pals
                    .iter()
                    .position(|p| p.instance == instance)
                    .context("編成の個体を確認できません")?;
                let pal = &parsed.pals[index];
                let layout = &parsed.layouts[index];
                let cache = row.get(
                    "SaveParameter",
                    "StructProperty:PalIndividualCharacterSaveParameter",
                )?;
                let fields = cache.fields(d)?;
                let old_id = fields.get("CharacterID", "NameProperty")?.text(d)?;
                ensure!(
                    uid[..12] == [0; 12]
                        && uid[12..] == 1u32.to_le_bytes()
                        && pal.player == Some(player)
                        && matches!(pal.location, Location::Party | Location::Box)
                        && fields.guid(d, "OwnerPlayerUId")? == uid
                        && handle.guid(d, "PlayerUId")? == layout.uid
                        && (old_id == pal.id
                            || world.pals.iter().any(|p| p.instance == instance
                                && p.player == Some(player)
                                && p.id == old_id)),
                    "プリセットの個体・所有者とワールドが一致しません"
                );
                let current = &level[layout.parameter.body.clone()];
                if &d[cache.body.clone()] != current {
                    patch.resize(cache, current.len() as isize - cache.body.len() as isize)?;
                    patch.replace(cache.body.clone(), current.to_vec());
                }
            }
            rows.done()?;
            patch.resize(&elements, patch.delta - delta)?;
            patch.resize(slots, patch.delta - delta)?;
        }
        entries.done()?;
        patch.resize(&inner, patch.delta)?;
        patch.resize(cards, patch.delta)?;
        patch.resize(save, patch.delta)?;
        patch.finish(d)
    };
    let next = synchronize(&bytes)?;
    if next != bytes {
        ensure!(
            synchronize(&next)? == next,
            "プリセットの再照合に失敗しました"
        );
        world.setting_write(updates, path, &next)?;
    }
    Ok(())
}

const NAME: &str = "NameProperty";
const ZERO: Guid = [0; 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Base,
    Alpha,
    Lucky,
}

pub struct Change {
    pub player: usize,
    pub index: usize,
    /// Exact base character row, never a translated name.
    pub base: String,
    pub shape: Shape,
    /// Explicitly opt into replacing the moves, passives and handbook ranks.
    pub reset: bool,
}

impl Game {
    /// Regular alpha forms share a species row with the unprefixed Pal.
    /// Event, arena, quest, and tower rows do not qualify by name alone.
    pub fn transform_source(&self, p: &Pal) -> Result<(String, Shape)> {
        ensure!(
            p.editable && p.location != Location::Other,
            "この個体は読み取り専用です"
        );
        ensure!(
            p.npc.is_none() && !self.learn.is_human(&p.id),
            "NPCは種族変更の対象外です"
        );
        ensure!(p.skin.is_none(), "先にスキンを標準に戻してください");
        let raw = p.id.to_ascii_lowercase();
        let (key, form) = if let Some(k) = raw.strip_prefix("boss_") {
            ensure!(
                self.assets
                    .species_id(&p.id)
                    .is_some_and(|s| s.eq_ignore_ascii_case(k)),
                "ボスと基本種の対応が不明です"
            );
            (k, if p.rare { Shape::Lucky } else { Shape::Alpha })
        } else {
            ensure!(!p.rare, "希少フラグと種族の組み合わせが不明です");
            (raw.as_str(), Shape::Base)
        };
        ensure!(
            self.hatchable(key) && self.learn.growth.get(&raw).is_some_and(|g| g.capturable),
            "同種配合可能な基本種とそのボス・希少個体が対象です"
        );
        let row = self
            .assets
            .characters()
            .iter()
            .find(|c| !c.human && c.npc.is_none() && c.id.eq_ignore_ascii_case(key))
            .context("基本種の本体データがありません")?;
        Ok((row.id.clone(), form))
    }

    pub fn transform_bases(&self) -> Vec<&crate::assets::Character> {
        self.assets
            .characters()
            .iter()
            .filter(|c| {
                !c.human
                    && c.npc.is_none()
                    && self.hatchable(&c.id)
                    && self
                        .learn
                        .growth
                        .get(&c.id.to_ascii_lowercase())
                        .is_some_and(|g| g.capturable)
            })
            .collect()
    }

    pub fn transform_preview(
        &self,
        source: &Pal,
        current: &Stats,
        base: &str,
        shape: Shape,
        reset: bool,
    ) -> Result<Pal> {
        let (was, shape_before) = self.transform_source(source)?;
        ensure!(was != base || shape_before != shape, "現在の種族・形態です");
        ensure!(
            self.hatchable(base)
                && self
                    .assets
                    .characters()
                    .iter()
                    .any(|c| !c.human && c.npc.is_none() && c.id == base),
            "変換先の基本種を照合できません"
        );
        let id = if shape == Shape::Base {
            base
        } else {
            let alpha = format!("BOSS_{base}");
            let row = self
                .assets
                .characters()
                .iter()
                .find(|c| !c.human && c.npc.is_none() && c.id.eq_ignore_ascii_case(&alpha))
                .context("ボス形態がありません")?;
            ensure!(
                self.assets
                    .species_id(&row.id)
                    .is_some_and(|s| s.eq_ignore_ascii_case(base)),
                "ボスの種族対応を確認できません"
            );
            row.id.as_str()
        };
        let level = current.level.unwrap_or(1);
        let fresh = self.generation_preview(id, None, level, Mode::Cheat)?;
        let mut next = source.clone();
        next.id = id.to_owned();
        next.rare = shape == Shape::Lucky;
        next.stats = current.clone();
        if reset {
            next.stats.learned = fresh.stats.learned;
            next.stats.equipped = fresh.stats.equipped;
            next.stats.passives = fresh.stats.passives;
            next.stats.training.work = [0; WORK_COUNT];
        }
        if !self.can_be(&next, &next.stats.training.gender) {
            ensure!(reset, "変更先の性別条件を満たしていません");
            next.stats.training.gender = fresh.stats.training.gender;
        }
        if next.rare {
            ensure!(
                self.learn.wild.contains(&base.to_ascii_lowercase())
                    && self.learn.rare_passives.contains("Rare"),
                "希少個体の野生出現を本体で確認できません"
            );
            if !next.stats.passives.iter().any(|v| v == "Rare") {
                ensure!(
                    next.stats.passives.len() < 4,
                    "希少用のパッシブ枠を 1 つ空けてください"
                );
                next.stats.passives.push("Rare".to_owned());
            }
        }
        let s = &next.stats;
        ensure!(
            s.iv.iter().flatten().all(|&v| v <= 100)
                && super::training::friendship_range().contains(&s.training.friendship),
            "個体値・信頼度の範囲を確認してください"
        );
        for list in [&s.equipped, &s.learned, &s.passives] {
            ensure!(
                list.iter()
                    .map(|s| s.to_ascii_lowercase())
                    .collect::<HashSet<_>>()
                    .len()
                    == list.len(),
                "技またはパッシブが重複しています"
            );
        }
        let check = self.validate(&next, s, Mode::Normal)?;
        ensure!(check.issues.is_empty(), "{}", check.issues.join(" ／ "));
        Ok(next)
    }
}

fn check_fields(d: &[u8], l: &Layout, changing_species: bool) -> Result<()> {
    let f = &l.fields;
    for k in [
        "MapObjectConcreteInstanceIdAssignedToExpedition",
        "SkinAppliedCharacterId",
    ] {
        ensure!(
            f.optional(k, "StructProperty:Guid")?
                .is_none_or(|t| t.value::<16>(d).ok() == Some(ZERO)),
            "遠征またはスキンを先に解除してください"
        );
    }
    if let Some(t) = f.optional(
        "ArenaRestoreParameter",
        "StructProperty:PalArenaCharacterRestoreParameter",
    )? {
        ensure!(!t.fields(d)?.flag("bValid")?, "アリーナの復帰待ちです");
    }
    if let Some(t) = f.optional("PalReviveTimer", "FloatProperty")? {
        ensure!(f32::from_le_bytes(t.value(d)?) == 0., "蘇生待ちの個体です");
    }
    ensure!(
        !f.map.contains_key("ItemContainerId") || f.container(d, "ItemContainerId")? == ZERO,
        "運搬中のアイテム参照があるため変更できません"
    );
    if let Some(t) = f.optional("CurrentWorkSuitability", training::KIND)? {
        ensure!(
            t.text(d)? == "EPalWorkSuitability::None",
            "作業中の個体は先に作業を終了してください"
        );
    }
    if !changing_species {
        return Ok(());
    }
    if let Some(t) = f.optional(
        "WorkSuitabilityOptionInfo",
        "StructProperty:PalWorkSuitabilityPreferenceInfo",
    )? && let Some(off) = t
        .fields(d)?
        .optional("OffWorkSuitabilityList", "ArrayProperty:EnumProperty")?
    {
        ensure!(
            off.value::<4>(d).ok() == Some([0; 4]),
            "先に個体の作業許可をすべて有効にしてください"
        );
    }
    if let Some(t) = f.optional("WorkSuitabilityOverflowGrantedRankList", training::ARRAY)? {
        ensure!(
            t.reader(d).count(1024)? == 0,
            "作業適性の補填記録があります"
        );
    }
    if let Some(t) = f.optional(training::WORK, training::ARRAY)? {
        let (n, mut r) = t.reader(d).struct_array(training::WORK, training::ENTRY)?;
        for _ in 0..n {
            ensure!(
                training::work_index(d, &r.fields()?)?.is_some(),
                "未知の作業適性が含まれます"
            );
        }
        r.done()?;
    }
    if let Some(t) = f.optional("PartnerSkillLastUsedTime", "StructProperty:DateTime")? {
        ensure!(
            t.value::<8>(d)? == [0; 8],
            "パートナースキルの使用履歴があります"
        );
    }
    if let Some(t) = f.optional("PartnerSkillCoolDownTimeMax", "FloatProperty")? {
        ensure!(
            f32::from_le_bytes(t.value(d)?) == 0.,
            "パートナースキルの再使用待ちです"
        );
    }
    Ok(())
}

fn change(d: &[u8], l: &Layout, g: &Game, old: &Pal, new: &Pal) -> Result<Patches> {
    let mut patches = Patches::default();
    check_fields(
        d,
        l,
        g.transform_source(old)?.0 != g.transform_source(new)?.0,
    )?;
    patches.pal(d, l, &old.stats, &new.stats)?;
    if old.id != new.id {
        patches.field(l, "CharacterID", NAME, text_value(&new.id))?;
    }
    if old.rare != new.rare {
        if let Some(t) = l.fields.optional("IsRarePal", "BoolProperty")? {
            let offset = t.size_offset + 8;
            patches.replace(offset..offset + 1, vec![u8::from(new.rare)]);
        } else if new.rare {
            patches.field(l, "IsRarePal", "BoolProperty", vec![])?;
        }
    }
    let hp = l
        .fields
        .get("Hp", "StructProperty:FixedPoint64")?
        .fields(d)?;
    let value = hp.get("Value", "Int64Property")?;
    let before = i64::from_le_bytes(value.value(d)?);
    ensure!(before > 0, "戦闘不能の個体は先に回復してください");
    // Never grant HP or food in a transformation, only cap existing values.
    if old.id != new.id || old.stats.passives != new.stats.passives {
        let max = g.estimated_hp(new).context("変更先のHPを確認できません")?;
        if before > max {
            patches.replace(value.body.clone(), max.to_le_bytes().to_vec());
        }
    }
    if old.id != new.id
        && let Some(t) = l.fields.optional("FullStomach", "FloatProperty")?
    {
        let max = g
            .growth(new)
            .and_then(|v| v.max_food)
            .context("変更先の満腹度を確認できません")? as f32;
        let value = f32::from_le_bytes(t.value(d)?);
        ensure!(
            value.is_finite() && value >= 0. && max > 0.,
            "満腹度の値が不正です"
        );
        if value > max {
            patches.replace(t.body.clone(), max.to_le_bytes().to_vec());
        }
    }
    patches.resize_pal(l, patches.delta)?;
    Ok(patches)
}

impl World {
    /// Re-key the species only. No new character, slot, guild member or
    /// locker entry is ever created. Refuse stale ownership or active work.
    pub fn transform(
        &self,
        g: &Game,
        mode: Mode,
        edits: &BTreeMap<usize, Stats>,
        mut request: Change,
    ) -> Result<(World, usize)> {
        ensure!(
            mode == Mode::Cheat,
            "種族・形態の変更には Extended mode が必要です"
        );
        let source = self
            .pals
            .get(request.index)
            .context("個体を確認できません")?;
        let player = request.player;
        ensure!(
            if self.global_only() {
                player == 0
            } else {
                player < self.profiles.len() && self.index.writable
            },
            "ワールドと所有者を確認できません"
        );
        if !edits.is_empty() || !self.copies.is_empty() {
            let world = self.materialize(g, mode, edits)?;
            request.index = world
                .pals
                .iter()
                .position(|p| {
                    p.location == source.location
                        && p.player == source.player
                        && p.slot == source.slot
                        && p.instance == source.instance
                })
                .context("変更後の個体を特定できません")?;
            return world.transform(g, mode, &BTreeMap::new(), request);
        }
        let index = request.index;
        ensure!(
            match source.location {
                Location::Box | Location::Party | Location::Dimension =>
                    source.player == Some(player),
                Location::Camp(n) => self.owned_camp_member(player, n, source),
                Location::Global => source.player.is_none(),
                Location::Other => false,
            },
            "個体と所有者が一致しません"
        );
        let expected = g.transform_preview(
            source,
            &source.stats,
            &request.base,
            request.shape,
            request.reset,
        )?;
        let mut updates = Updates::new();
        let mut global = None;
        if matches!(source.location, Location::Global | Location::Dimension) {
            let store = self
                .storage(source.location, player)
                .filter(|s| s.range.contains(&index) && s.problem.is_none())
                .context("保管先を確認できません")?;
            let packed = if let Some(path) = &store.path {
                self.files
                    .as_ref()
                    .context("ワールドがありません")?
                    .read(path)?
            } else {
                self.index
                    .account
                    .as_ref()
                    .context("グローバル保管がありません")?
                    .read()?
            };
            let d = codec::decode(&packed)?;
            let sheet = self.sheet(
                &d,
                store.location,
                store.player,
                &packed[8..12] == b"PlM1",
                self.index.locker.as_ref(),
            )?;
            ensure!(
                sheet.pals == self.pals[store.range.clone()],
                "保管先と個体の対応が変わりました"
            );
            let layout = &sheet.layouts[index - store.range.start];
            let mut patch = change(&d, layout, g, source, &expected)?;
            patch.resize(&sheet.inner, patch.delta)?;
            patch.resize(&sheet.outer, patch.delta)?;
            let after = patch.finish(&d)?;
            let bytes = codec::encode(&packed, &d, &after)?;
            ensure!(
                codec::decode(&bytes)? == after,
                "保管先の再展開検査に失敗しました"
            );
            if let Some(path) = &store.path {
                updates.insert(path.clone(), bytes);
            } else {
                global = Some(bytes);
            }
        } else {
            let path = Path::new(files::LEVEL);
            let d = self.setting_read(&updates, path)?;
            let parsed = roster::parse(&d, &self.profiles, true)?;
            ensure!(
                parsed.writable && parsed.pals == self.pals[..self.index.normal],
                "ワールドと個体が一致しません"
            );
            let layout = &parsed.layouts[index];
            ensure!(
                parsed.routes.members.get(&source.instance)
                    == Some(&(self.guild(player)?, layout.uid)),
                "所属ギルドを照合できません"
            );
            let mut work = Patches::default();
            transfer::release_work(
                &d,
                &parsed.world.fields(&d)?,
                &mut work,
                &HashSet::from([source.instance]),
            )?;
            ensure!(work.delta == 0, "拠点で作業を割り当てられている個体です");
            let mut patch = change(&d, layout, g, source, &expected)?;
            patch.resize(&parsed.characters, patch.delta)?;
            patch.resize(&parsed.world, patch.delta)?;
            self.setting_write(&mut updates, path, &patch.finish(&d)?)?;
            cache_refresh(
                self,
                player,
                &mut updates,
                &HashSet::from([source.instance]),
            )?;
        }
        let result = self.rebuild(updates, global)?;
        // HP and food are capped to the new species when written: the read-back
        // values may be lower than before, never higher.
        let mut expected = expected;
        if let Some(back) = result.pals.get(index) {
            let (old, new) = (expected.vitals, back.vitals);
            ensure!(
                new.hp.is_some() == old.hp.is_some()
                    && new.hp <= old.hp
                    && new.stomach <= old.stomach
                    && new.sanity == old.sanity,
                "変更後のHP・満腹度が想定と異なります"
            );
            expected.vitals = new;
        }
        ensure!(
            self.index.routes.same_members(&result.index.routes)
                && self.index.locker == result.index.locker
                && self.pals.len() == result.pals.len()
                && self
                    .pals
                    .iter()
                    .enumerate()
                    .all(|(i, p)| &result.pals[i] == if i == index { &expected } else { p }),
            "再読込後の個体・保管枠・所属が一致しません"
        );
        Ok((result, index))
    }
}
