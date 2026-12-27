//! Offline guild transitions. Keep IDs stable; only a completely empty,
//! unreferenced starter guild can be retired by its sole member.
use super::{
    Location, World,
    edit::Patches,
    files,
    gvas::{self, Fields, Guid, Tag},
    settings::{Changes, Control, Setting, Updates},
};
use crate::gate::{Game, Mode};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    path::Path,
    sync::Arc,
};
#[path = "guild_members.rs"]
mod members;
pub(super) use members::Guild;
use members::Member;

const MAP: &str = "MapProperty:StructProperty:StructProperty";
const ZERO: Guid = [0; 16];
const SECTION: &str = "ギルド移行";
const GUEST: u8 = 4;
// EPalGuildPermission on this game revision. GuildItemStorage has
// independent role permissions, so keep that flag separate.
const BUILD: u16 = 1 << 4;
const BASE_PAL: u16 = 1 << 7;
const STORAGE: u16 = 1 << 8;

pub(super) fn access(d: &[u8], world: &Fields) -> Result<HashMap<(Guid, Guid), u16>> {
    let mut flags = HashMap::new();
    for group in Guild::groups(d, world)? {
        for m in &group.members {
            let mut bits = if m.role == 1 {
                0xff
            } else {
                group.permissions[&m.role]
                    .iter()
                    .fold(0, |mask, n| mask | (1u16 << n))
            };
            if group.can_store(m.role) {
                bits |= STORAGE;
            }
            flags.insert((group.id, m.user), bits);
        }
    }
    Ok(flags)
}
impl World {
    fn permission(&self, player: usize, flag: u16) -> bool {
        self.guild(player).is_ok_and(|id| {
            self.index
                .routes
                .permissions
                .get(&(id, self.profiles[player].user))
                .is_some_and(|v| v & flag != 0)
        })
    }
    pub(super) fn can_use_guild_chest(&self, player: usize) -> bool {
        self.permission(player, STORAGE)
    }
    pub(super) fn can_build(&self, player: usize) -> bool {
        self.permission(player, BUILD)
    }
    pub(super) fn can_manage_base_pals(&self, player: usize) -> bool {
        self.permission(player, BASE_PAL)
    }
    pub fn may_edit(&self, player: usize, pal: &super::Pal) -> bool {
        self.edit_block(player, pal).is_none()
    }

    /// Shared by the detail view, batch preview and transfer validation.
    pub fn edit_block(&self, player: usize, pal: &super::Pal) -> Option<&'static str> {
        if pal.on_expedition {
            return Some("遠征中です。ゲーム内で帰還させてください");
        }
        if pal.player.is_some_and(|i| i != player) {
            return Some("別のプレイヤーが所有しています");
        }
        if !pal.editable {
            return Some("個体ID、所有者またはセーブ形式を確認できません");
        }
        if let Location::Camp(n) = pal.location
            && !self.owned_camp_member(player, n, pal)
        {
            return Some("拠点パルの所属・操作権限を確認できません");
        }
        None
    }
}
pub(super) fn member_name(
    d: &[u8],
    world: &Fields,
    user: Guid,
    instance: Guid,
    name: &str,
) -> Result<(Tag, Range<usize>)> {
    for g in Guild::groups(d, world)? {
        if let Ok(m) = g.member(user) {
            ensure!(
                m.name == name
                    && d[g.handles.clone()]
                        .as_chunks::<32>()
                        .0
                        .iter()
                        .any(|c| c[..16] == user && c[16..] == instance),
                "メンバー名または個体記録が一致しません"
            );
            let range = m.name_span.clone();
            return Ok((g.raw, range));
        }
    }
    anyhow::bail!("プレイヤーのギルド記録がありません")
}

fn profile(w: &World, g: &Guild, m: &Member) -> Result<usize> {
    let i = w
        .profiles
        .iter()
        .position(|p| p.user == m.user)
        .context("Players の本人データがありません")?;
    ensure!(
        w.guild(i)? == g.id && w.players[i] == m.name,
        "本人の所属または名前が一致しません"
    );
    Ok(i)
}

fn limit(w: &World) -> Result<usize> {
    ensure!(
        w.files
            .as_ref()
            .is_some_and(|files| files.contains(Path::new("WorldOption.sav"))),
        "WorldOption.sav がないため人数の上限と再加入の待ち時間を確認できません"
    );
    let d = w.setting_read(&Updates::new(), Path::new("WorldOption.sav"))?;
    let opts = gvas::open(&d, "/Script/Pal.PalWorldOptionSaveGame")?
        .get("OptionWorldData", "StructProperty:PalOptionWorldSaveData")?
        .fields(&d)?
        .get("Settings", "StructProperty:PalOptionWorldSettings")?
        .fields(&d)?;
    ensure!(
        opts.integer(&d, "GuildRejoinCooldownMinutes")? == 0,
        "再加入の待機時間があるワールドです"
    );
    let n = opts.integer(&d, "GuildPlayerMaxNum")? as usize;
    ensure!((1..=2048).contains(&n), "ギルド人数上限が不明です");
    Ok(n)
}

fn eligibility(w: &World, from: &Guild, to: &Guild, uid: Guid, cap: usize) -> Result<()> {
    ensure!(
        from.id != to.id && to.members.len() < cap,
        "移行先が同一か人数上限です"
    );
    let player = profile(w, from, from.member(uid)?)?;
    let owner = &w.profiles[player];
    ensure!(
        w.index.routes.caps.get(&owner.party) == Some(&5)
            && w.index
                .routes
                .caps
                .get(&owner.storage)
                .is_some_and(|n| *n > 0 && *n <= 100_000),
        "手持ちとボックスの実データを確認できません"
    );
    profile(w, to, to.member(to.admin)?)?;
    if from.admin == uid {
        ensure!(
            from.members.len() == 1,
            "先にギルドマスターを交代してください"
        );
        ensure!(
            from.camps.is_empty() && from.level == 1 && from.markers.is_empty(),
            "拠点・進行・ピンのあるギルドは解散できません"
        );
    }
    ensure!(
        !from.markers.contains(&uid),
        "本人のギルドピンが残っています"
    );
    ensure!(
        to.permissions[&GUEST].is_empty() && !to.chest.contains(&GUEST),
        "移行先のゲストに権限が付与されています"
    );
    Ok(())
}

fn label(role: u8) -> &'static str {
    match role {
        1 => "マスター",
        2 => "サブマスター",
        3 => "メンバー",
        _ => "ゲスト",
    }
}

pub(super) fn inspect(w: &World, player: usize, _: &Game, mode: Mode) -> Result<Vec<Setting>> {
    let data = w.setting_read(&Updates::new(), Path::new(files::LEVEL))?;
    let root = gvas::open(&data, "/Script/Pal.PalWorldSaveGame")?;
    let fields = root
        .get("worldSaveData", "StructProperty:PalWorldSaveData")?
        .fields(&data)?;
    let groups = Guild::groups(&data, &fields)?;
    let current = w.guild(player)?;
    let source = groups
        .iter()
        .find(|g| g.id == current)
        .context("所属ギルドがありません")?;
    let uid = w.profiles[player].user;
    let this = source.member(uid)?;
    profile(w, source, this)?;
    let mut out = Vec::new();
    let mut add = |key: String,
                   name: String,
                   detail: String,
                   value: String,
                   options: Vec<(String, String)>| {
        let edit = mode == Mode::Cheat && options.len() > 1;
        out.push(Setting {
            category: None,
            section: SECTION.into(),
            key,
            name,
            detail,
            value,
            control: if edit {
                Control::Choice(Arc::new(options))
            } else {
                Control::ReadOnly
            },
        });
    };
    let audit = std::cell::OnceCell::new();
    let index = || -> Result<&GuildIndex> {
        audit
            .get_or_init(|| GuildIndex::read(&data, &fields))
            .as_ref()
            .map_err(|e| anyhow::anyhow!("{e:#}"))
    };
    let blocked = if source.admin == uid && source.members.len() > 1 {
        index()
            .and_then(|idx| {
                shared(&data, idx, source, false)?;
                character_refs(w, &data, idx, source, uid, false)
            })
            .err()
            .map(|e| format!("{e:#}"))
    } else {
        None
    };
    let mut promote = vec![("keep".into(), "変更なし".into())];
    for (i, m) in source.members.iter().enumerate() {
        let eligible = profile(w, source, m).is_ok();
        let mut roles = Vec::new();
        let can_manage = source.admin == uid && m.user != uid && eligible && blocked.is_none();
        if can_manage {
            promote.push((i.to_string(), format!("{}　#{}", m.name, i + 1)));
            if mode == Mode::Cheat {
                for k in 2..=4 {
                    roles.push((
                        k.to_string(),
                        format!(
                            "{}　権限 {}　倉庫{}",
                            label(k),
                            source.permissions[&k].len(),
                            if source.can_store(k) { "可" } else { "不可" }
                        ),
                    ));
                }
            }
        }
        let value = if roles.is_empty() {
            label(m.role).into()
        } else {
            m.role.to_string()
        };
        add(
            format!("role/{i}"),
            format!("{}　#{}", m.name, i + 1),
            format!(
                "{}　・　{} 人　・　倉庫{}{}",
                source.title,
                source.members.len(),
                if source.can_store(m.role) {
                    "可"
                } else {
                    "不可"
                },
                if !eligible {
                    "　本人データ未確認".to_string()
                } else if m.user != uid {
                    blocked
                        .as_ref()
                        .map(|r| format!("　{r}"))
                        .unwrap_or_default()
                } else {
                    String::new()
                }
            ),
            value,
            roles,
        );
    }
    if uid == source.admin {
        let available = mode == Mode::Cheat && promote.len() > 1;
        add(
            "master".into(),
            "マスター交代".into(),
            if let Some(reason) = &blocked {
                reason.clone()
            } else if promote.len() <= 1 {
                "交代できるメンバーがいません。ほかのメンバーのセーブを確認してください。".into()
            } else {
                "Extended mode 専用。新マスターと現マスターの役職を交換します。".into()
            },
            if available {
                "keep".into()
            } else {
                this.name.clone()
            },
            promote,
        );
    }
    let capacity = limit(w);
    let source_check = std::cell::OnceCell::new();
    for (i, g) in groups.iter().enumerate() {
        if g.id == current {
            continue;
        }
        let check = capacity.as_ref().map_err(|e| format!("{e}")).and_then(|n| {
            eligibility(w, source, g, uid, *n)
                .and_then(|()| {
                    let idx = index()?;
                    source_check
                        .get_or_init(|| {
                            shared(&data, idx, source, source.members.len() == 1)?;
                            let moved = character_refs(w, &data, idx, source, uid, true)?;
                            ensure!(
                                moved.contains_key(&w.profiles[player].instance),
                                "移行条件を確認できません"
                            );
                            refs_free(&data, &fields, uid)
                        })
                        .as_ref()
                        .map_err(|e| anyhow::anyhow!("{e:#}"))?;
                    shared(&data, idx, g, false)?;
                    character_refs(w, &data, idx, g, uid, false)?;
                    Ok(())
                })
                .map_err(|e| format!("{e}"))
        });
        let status=match &check{
            Err(reason)=>reason.clone(),
            Ok(()) if source.members.len()==1=>"元ギルドと空の共有倉庫を削除。拠点・共有資産・研究や遠征の進行がある場合は拒否します。".into(),
            Ok(())=>"本人と手持ち・ボックスを移行。元の共有データと拠点は残ります。".into()
        };
        let available = mode == Mode::Cheat && check.is_ok();
        add(
            format!("join/{i}"),
            format!("{}に移行　#{}", g.title, i + 1),
            format!(
                "{} 人　・　{}拠点　・　Extended mode 専用　{}",
                g.members.len(),
                g.camps.len(),
                status
            ),
            if available {
                "keep".into()
            } else {
                "移行不可".into()
            },
            if available {
                vec![
                    ("keep".into(), "変更なし".into()),
                    ("guest".into(), format!("{}をゲストとして移行", this.name)),
                ]
            } else {
                vec![]
            },
        );
    }
    Ok(out)
}

/// Never detach a worker, an expedition, a workstation or a placed object.
fn refs_free(d: &[u8], fields: &Fields, user: Guid) -> Result<()> {
    for key in [
        "BaseCampSaveData",
        "WorkSaveData",
        "MapObjectSaveData",
        "CharacterParameterStorageSaveData",
        "InLockerCharacterInstanceIDArray",
    ] {
        if let Some(t) = fields.map.get(key) {
            ensure!(
                !d[t.body.clone()].windows(16).any(|v| v == user),
                "移行元に作業・建築・パル次元ストレージの参照があります。ゲーム内で作業を解除し、建築物とパル次元ストレージの所有を確認してください"
            );
        }
    }
    Ok(())
}

/// Every check the move to `to` makes when applied, so the list offers
/// only moves that can be applied.
// Build one index per snapshot. Membership and every reverse link still
// have to agree, including characters outside the source guild.
struct CharacterRef {
    iid: Guid,
    uid: Guid,
    owner: Option<Guid>,
    player: bool,
    offset: usize,
    assigned: bool,
    name: Option<String>,
}
#[derive(Default)]
struct GuildIndex {
    characters: HashMap<Guid, Vec<CharacterRef>>,
    camps: HashMap<Guid, Vec<(Guid, Guid)>>,
    extra: HashMap<Guid, Vec<(Range<usize>, Fields)>>,
    stores: HashMap<Guid, Vec<(Range<usize>, Fields)>>,
}
impl GuildIndex {
    fn read(d: &[u8], fields: &Fields) -> Result<Self> {
        let mut idx = Self::default();
        let (n, mut r) = fields.get("CharacterSaveParameterMap", MAP)?.map(d)?;
        for _ in 0..n {
            let key = r.fields()?;
            let iid = key.guid(d, "InstanceId")?;
            let uid = key.guid(d, "PlayerUId")?;
            let value = r.fields()?;
            let mut raw = value.raw(d)?;
            let inner = raw.fields()?;
            let param = inner
                .get(
                    "SaveParameter",
                    "StructProperty:PalIndividualCharacterSaveParameter",
                )?
                .fields(d)?;
            let player = param.flag("IsPlayer")?;
            let owner = param
                .optional("OwnerPlayerUId", "StructProperty:Guid")?
                .map(|t| t.value::<16>(d))
                .transpose()?;
            let offset = raw.offset() + 4;
            let trailer = raw.take(24)?;
            raw.done()?;
            let gid: Guid = trailer[4..20].try_into()?;
            idx.characters.entry(gid).or_default().push(CharacterRef {
                iid,
                uid,
                owner,
                player,
                offset,
                assigned: super::expedition::assigned(d, &param),
                name: player
                    .then(|| param.get("NickName", "StrProperty")?.text(d))
                    .transpose()
                    .ok()
                    .flatten(),
            });
        }
        r.done()?;
        let (n, mut r) = fields.get("BaseCampSaveData", MAP)?.map(d)?;
        for _ in 0..n {
            let key = r.take(16)?;
            let f = r.fields()?;
            let mut raw = f.raw(d)?;
            ensure!(raw.take(16)? == key, "拠点IDが一致しません");
            raw.string()?;
            let tail = raw.take(201)?;
            raw.done()?;
            let gid: Guid = tail[85..101].try_into()?;
            idx.camps
                .entry(gid)
                .or_default()
                .push((key.try_into()?, tail[181..197].try_into()?));
        }
        r.done()?;
        for (key, map) in [
            ("GuildExtraSaveDataMap", &mut idx.extra),
            ("ItemContainerSaveData", &mut idx.stores),
        ] {
            let (n, mut r) = fields.get(key, MAP)?.map(d)?;
            for _ in 0..n {
                let start = r.offset();
                let id = if key == "ItemContainerSaveData" {
                    r.fields()?.guid(d, "ID")?
                } else {
                    r.take(16)?.try_into()?
                };
                let f = r.fields()?;
                map.entry(id).or_default().push((start..r.offset(), f));
            }
            r.done()?;
        }
        Ok(idx)
    }
}
fn check_camps(idx: &GuildIndex, g: &Guild) -> Result<()> {
    let mut camps = g.camps.clone();
    let mut boxes = g.boxes.clone();
    for (key, storage) in idx.camps.get(&g.id).into_iter().flatten() {
        ensure!(
            camps.remove(key.as_slice()) && boxes.remove(storage.as_slice()),
            "ギルドと拠点の接続が一致しません"
        );
    }
    ensure!(
        camps.is_empty() && boxes.is_empty(),
        "拠点の参照が不足しています"
    );
    Ok(())
}

struct Shared {
    extra: Range<usize>,
    chest: Guid,
    storage: Range<usize>,
}
fn shared(d: &[u8], idx: &GuildIndex, g: &Guild, retire: bool) -> Result<Shared> {
    check_camps(idx, g)?;
    let mut guild = None;
    for (range, f) in idx.extra.get(&g.id).into_iter().flatten() {
        ensure!(guild.is_none(), "共有データが重複しています");
        let store = f
            .get(
                "GuildItemStorage",
                "StructProperty:PalGuildItemStorageSaveData",
            )?
            .fields(d)?;
        let mut raw = store.raw(d)?;
        let cid: Guid = raw.take(16)?.try_into()?;
        let flags = raw.take(4)?;
        raw.done()?;
        ensure!(cid != ZERO, "倉庫IDがありません");
        let task = f
            .get("Expedition", "StructProperty:PalGuildExpeditionSaveData")?
            .fields(d)?;
        let mut progress = task.raw(d)?;
        let stage = progress.take(4)?;
        ensure!(
            progress.take(4)? == [0; 4],
            "遠征を完了してから変更してください"
        );
        progress.done()?;
        if retire {
            ensure!(
                stage == [0; 4]
                    && flags == [0; 4]
                    && f.map.len() == 5
                    && f.raw(d)?.done().is_ok()
                    && store.map.len() == 2
                    && task.map.len() == 2,
                "遠征または未対応の共有データが残っています"
            );
            let lab = f
                .get("Lab", "StructProperty:PalGuildLabSaveData")?
                .fields(d)?;
            let mut data = lab.raw(d)?;
            let mut known = HashSet::new();
            ensure!(lab.map.len() == 2, "未確認の研究データがあります");
            for _ in 0..data.count(10000)? {
                ensure!(known.insert(data.string()?), "研究データが重複しています");
                ensure!(
                    data.take(4)? == [0; 4],
                    "研究の進捗があるギルドは解散できません"
                );
            }
            ensure!(
                data.string()? == "None" && data.take(4)? == [0; 4],
                "研究が進行中です"
            );
            data.done()?;
        }
        guild = Some((range.clone(), cid));
    }
    let (extra, chest) = guild.context("ギルドの共有データがありません")?;
    let mut storage = None;
    for (range, f) in idx.stores.get(&chest).into_iter().flatten() {
        ensure!(
            storage.is_none()
                && f.get("BelongInfo", "StructProperty:PalItemContainerBelongInfo")?
                    .fields(d)?
                    .guid(d, "GroupId")?
                    == g.id,
            "ギルド倉庫の所属が一致しません"
        );
        if retire {
            let (n, items) = f
                .get("Slots", "ArrayProperty:StructProperty")?
                .reader(d)
                .struct_array("Slots", "StructProperty:PalItemSlotSaveData")?;
            let mut raw = f.raw(d)?;
            ensure!(
                n == 0
                    && items.done().is_ok()
                    && f.map.len() == 5
                    && f.integer(d, "SlotNum")? == 54
                    && raw.take(25)? == [0; 25]
                    && raw.done().is_ok(),
                "共有倉庫が空で標準仕様のときだけギルドを解散できます"
            );
        }
        storage = Some(range.clone());
    }
    Ok(Shared {
        extra,
        chest,
        storage: storage.context("ギルド倉庫を確認できません")?,
    })
}

fn character_refs(
    w: &World,
    d: &[u8],
    idx: &GuildIndex,
    g: &Guild,
    actor: Guid,
    moving: bool,
) -> Result<HashMap<Guid, usize>> {
    // Join the Level map, its trailing GroupId, the paired guild handle
    // and the character's verified container. NPCs with a player UID alone
    // are not evidence of ownership.
    let mut handles = HashMap::new();
    for pair in d[g.handles.clone()].as_chunks::<32>().0 {
        let uid: Guid = pair[..16].try_into()?;
        let instance: Guid = pair[16..].try_into()?;
        ensure!(
            instance != ZERO && handles.insert(instance, uid).is_none(),
            "ギルド個体の重複です"
        );
    }
    let mut members = HashSet::new();
    let mut changes = HashMap::new();
    let pals = if moving {
        ensure!(
            !idx.characters.iter().any(|(gid, rows)| *gid != g.id
                && rows
                    .iter()
                    .any(|c| c.uid == actor || c.owner == Some(actor))),
            "移行する個体が別ギルドにも登録されています"
        );
        w.pals[..w.index.normal]
            .iter()
            .map(|p| (p.instance, p))
            .collect::<HashMap<_, _>>()
    } else {
        HashMap::new()
    };
    for c in idx.characters.get(&g.id).into_iter().flatten() {
        let CharacterRef {
            iid,
            uid,
            owner,
            player,
            offset,
            ..
        } = *c;
        let mine = moving && (owner == Some(actor) || uid == actor);
        let trailer = &d[offset - 4..offset + 20];
        ensure!(
            handles.remove(&iid) == Some(uid),
            "個体の所属とギルド名簿が一致しません"
        );
        ensure!(
            !c.assigned,
            "ギルドの遠征中の個体を帰還させてから変更してください"
        );
        if player {
            let m = g.member(uid)?;
            ensure!(
                members.insert(uid) && c.name.as_ref() == Some(&m.name),
                "プレイヤー名または個体に不整合があります"
            );
        }
        if !mine {
            continue;
        }
        ensure!(
            trailer[..4] == [0; 4] && trailer[20..] == [0; 4],
            "個体の付帯データが未対応です"
        );
        if !player {
            let p = pals.get(&iid).context("移行する個体が見つかりません")?;
            ensure!(
                p.editable
                    && owner == Some(actor)
                    && (uid == ZERO || uid == actor)
                    && matches!(p.location, Location::Box | Location::Party)
                    && p.player.is_some_and(|i| w.profiles[i].user == actor),
                "拠点・作業中・未確認の個体を手持ちかボックスに戻してください"
            );
        }
        changes.insert(iid, offset);
    }
    ensure!(
        handles.is_empty() && members.len() == g.members.len(),
        "個体・メンバーの記録が不足しています"
    );
    Ok(changes)
}

fn remove_row(p: &mut Patches, d: &[u8], tag: &Tag, row: Range<usize>) -> Result<()> {
    let (n, _) = tag.map(d)?;
    p.length(tag.body.start + 4, n, -1)?;
    p.resize(tag, -(row.len() as isize))?;
    p.replace(row, vec![]);
    Ok(())
}
fn splice_group(
    p: &mut Patches,
    g: &Guild,
    handles: Vec<u8>,
    count: isize,
    people: Vec<u8>,
) -> Result<()> {
    let old = p.delta;
    p.length(
        g.handles.start - 4,
        g.handles.len() / 32,
        handles.len() as isize / 32 - (g.handles.len() / 32) as isize,
    )?;
    p.replace(g.handles.clone(), handles);
    p.length(g.roster.start - 4, g.members.len(), count)?;
    p.replace(g.roster.clone(), people);
    let growth = p.delta - old;
    p.length(g.raw.body.start, g.raw.body.len() - 4, growth)?;
    p.resize(&g.raw, growth)
}

fn relocate(
    p: &mut Patches,
    d: &[u8],
    fields: &Fields,
    source: &Guild,
    target: &Guild,
    m: &Member,
    changes: &HashMap<Guid, usize>,
) -> Result<()> {
    let mut kept = Vec::new();
    let mut joined = d[target.handles.clone()].to_vec();
    for pair in d[source.handles.clone()].as_chunks::<32>().0 {
        if let Some(&offset) = changes.get(&pair[16..]) {
            joined.extend_from_slice(pair);
            p.replace(offset..offset + 16, target.id.to_vec());
        } else {
            kept.extend_from_slice(pair);
        }
    }
    let mut roster = d[target.roster.clone()].to_vec();
    roster.extend_from_slice(&d[m.span.start..m.span.end - 1]);
    roster.push(GUEST);
    let map = fields.get("GroupSaveDataMap", MAP)?;
    splice_group(p, target, joined, 1, roster)?;
    if source.members.len() == 1 {
        ensure!(kept.is_empty(), "元のギルドに個体が残っています");
        p.resize(map, p.delta - source.row.len() as isize)?;
        p.length(map.body.start + 4, map.map(d)?.0, -1)?;
        p.replace(source.row.clone(), vec![]);
    } else {
        let mut remaining = d[source.roster.clone()].to_vec();
        remaining.drain(m.span.start - source.roster.start..m.span.end - source.roster.start);
        splice_group(p, source, kept, -1, remaining)?;
        p.resize(map, p.delta)?;
    }
    Ok(())
}

fn role(p: &mut Patches, person: &Member, new: u8) {
    p.replace(person.span.end - 1..person.span.end, vec![new]);
}

pub(super) fn apply(
    w: &World,
    player: usize,
    _: &Game,
    mode: Mode,
    changes: &Changes,
    updates: &mut Updates,
) -> Result<()> {
    ensure!(
        mode == Mode::Cheat && changes.len() == 1 && updates.is_empty(),
        "ギルド移行は Extended mode で 1 件ずつ反映してください"
    );
    let path = Path::new(files::LEVEL);
    let d = w.setting_read(updates, path)?;
    let root = gvas::open(&d, "/Script/Pal.PalWorldSaveGame")?;
    let parent = root.get("worldSaveData", "StructProperty:PalWorldSaveData")?;
    let fields = parent.fields(&d)?;
    let groups = Guild::groups(&d, &fields)?;
    let current = w.guild(player)?;
    let g = groups
        .iter()
        .find(|g| g.id == current)
        .context("所属ギルドを確認できません")?;
    let user = w.profiles[player].user;
    let actor = g.member(user)?;
    profile(w, g, actor)?;
    let (key, value) = changes.first_key_value().context("操作がありません")?;
    let moving = key.starts_with("join/");
    let retire = moving && g.members.len() == 1;
    let idx = GuildIndex::read(&d, &fields)?;
    let source = shared(&d, &idx, g, retire)?;
    let mut p = Patches::default();
    let moved = character_refs(w, &d, &idx, g, user, moving)?;
    let expected;
    let mut successor = None;
    let mut role_update = None;
    if let Some(index) = key.strip_prefix("join/") {
        let to = groups
            .get(index.parse::<usize>()?)
            .context("移行先がありません")?;
        ensure!(
            value == "guest" && moved.contains_key(&w.profiles[player].instance),
            "移行条件を確認できません"
        );
        eligibility(w, g, to, user, limit(w)?)?;
        shared(&d, &idx, to, false)?;
        character_refs(w, &d, &idx, to, user, false)?;
        refs_free(&d, &fields, user)?;
        relocate(&mut p, &d, &fields, g, to, actor, &moved)?;
        if retire {
            remove_row(
                &mut p,
                &d,
                fields.get("GuildExtraSaveDataMap", MAP)?,
                source.extra,
            )?;
            remove_row(
                &mut p,
                &d,
                fields.get("ItemContainerSaveData", MAP)?,
                source.storage,
            )?;
        }
        expected = to.id;
        role_update = Some((user, GUEST));
    } else {
        ensure!(g.admin == user, "ギルドマスターだけが変更できます");
        expected = current;
        if key == "master" {
            let new = g
                .members
                .get(value.parse::<usize>()?)
                .context("交代先を確認できません")?;
            profile(w, g, new)?;
            ensure!(new.user != user, "同じマスターです");
            p.replace(g.admin_offset..g.admin_offset + 16, new.user.to_vec());
            role(&mut p, new, 1);
            role(&mut p, actor, new.role);
            successor = Some(new.user);
        } else {
            let n = key
                .strip_prefix("role/")
                .context("未対応の操作です")?
                .parse::<usize>()?;
            let target = g.members.get(n).context("対象がありません")?;
            let new = value.parse::<u8>()?;
            ensure!(
                target.user != user && (2..=4).contains(&new) && target.role != new,
                "役職を変更できません"
            );
            profile(w, g, target)?;
            role(&mut p, target, new);
            role_update = Some((target.user, new));
        }
    }
    p.resize(parent, p.delta)?;
    let after = p.finish(&d)?;
    let fields = gvas::open(&after, "/Script/Pal.PalWorldSaveGame")?
        .get("worldSaveData", "StructProperty:PalWorldSaveData")?
        .fields(&after)?;
    let checked = Guild::groups(&after, &fields)?;
    let dest = checked
        .iter()
        .find(|v| v.id == expected)
        .context("変更先がありません")?;
    let before = groups
        .iter()
        .find(|v| v.id == expected)
        .context("移行先の元データがありません")?;
    ensure!(
        dest.admin == successor.unwrap_or(before.admin)
            && dest.members.len() == before.members.len() + usize::from(moving)
            && dest.member(user).is_ok(),
        "マスターまたは所属が一致しません"
    );
    if let Some((id, role)) = role_update {
        ensure!(dest.member(id)?.role == role, "変更後の役職が一致しません");
    }
    let idx = GuildIndex::read(&after, &fields)?;
    shared(&after, &idx, dest, false)?;
    character_refs(w, &after, &idx, dest, user, false)?;
    if retire {
        ensure!(
            !after
                .windows(16)
                .any(|id| id == current || id == source.chest),
            "元のギルドまたは倉庫への参照が残っています"
        );
    } else if moving {
        let old = checked
            .iter()
            .find(|v| v.id == current)
            .context("元のギルドがありません")?;
        ensure!(
            old.members.len() + 1 == g.members.len() && old.member(user).is_err(),
            "元のギルドの所属が一致しません"
        );
        character_refs(w, &after, &idx, old, user, false)?;
        shared(&after, &idx, old, false)?;
    }
    let parsed = super::roster::parse(&after, &w.profiles, true)?;
    let mut routes = w.index.routes.clone();
    for id in moved.keys() {
        let pair = routes.members.get_mut(id).context("元の所属が不明です")?;
        ensure!(pair.0 == current, "移行する個体の所属が一致しません");
        pair.0 = expected;
    }
    ensure!(
        parsed.writable
            && parsed.players == w.players
            && parsed.pals == w.pals[..w.index.normal]
            && parsed.bases == w.index.bases
            && routes.same_members(&parsed.routes),
        "移行対象外の個体・拠点・所有枠に差分があります"
    );
    w.setting_write(updates, path, &after)
}
