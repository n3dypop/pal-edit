//! Keep the ordered quest rows, per-block conditions and completed quest
//! names consistent. Unsupported scripts and intermediate state stay opaque.
#[path = "display_quest.rs"]
mod display_quest;
#[path = "egg_quest.rs"]
mod egg_quest;
#[path = "fixed_quest.rs"]
pub(in crate::save) mod fixed;
pub(in crate::save) use display_quest::display_journal;
#[path = "player_joins.rs"]
mod joins;
use super::*;
pub(in crate::save) use egg_quest::egg_journal;
use std::{ops::Range, sync::Arc};
use tables::Quest;
const ORDERED: &str = "OrderedQuestArray_FullRelease";
const COMPLETED: &str = "CompletedQuestArray_FullRelease";
const ROW: &str = "StructProperty:PalOrderedQuestSaveData";
const CAN: &str = "CanCompleteFlag_";
const INTS: &str = "MapProperty:NameProperty:IntProperty";
const STRS: &str = "MapProperty:NameProperty:StrProperty";

pub(in crate::save) fn tower_in_use(d: &[u8], tower: &str) -> Result<bool> {
    let top = gvas::open(d, "/Script/Pal.PalWorldPlayerSaveGame")?;
    let player = top
        .get("SaveData", "StructProperty:PalWorldPlayerSaveData")?
        .fields(d)?;
    let journal = Journal::read(d, &player)?;
    Ok(story_bosses().any(|(main, boss)| {
        tower.eq_ignore_ascii_case(boss) && journal.done.keys.contains(&main.to_ascii_lowercase())
    }) || LINKS.iter().any(|(id, _, boss)| {
        boss.eq_ignore_ascii_case(tower)
            && (journal.done.keys.contains(&id.to_ascii_lowercase())
                || journal.active.contains_key(&id.to_ascii_lowercase()))
    }))
}

// The main boss checks include prerequisites beyond the follow-up
// conversations that unlock companion quests.
fn story_bosses() -> impl Iterator<Item = (&'static str, &'static str)> {
    [
        ("Main_RayneSyndicate", "GrassBoss"),
        ("Main_DefeatSkyIslandBoss", "SorajimaBoss"),
        ("Main_DefeatKingWhale", "KingWhaleBoss"),
        ("Main_WorldTreeAbyss", "WorldTreeMiddleBoss1"),
        ("Main_WorldTreeAbyss", "WorldTreeMiddleBoss2"),
        ("Main_WorldTreeAbyss", "WorldTreeMiddleBoss3"),
    ]
    .into_iter()
    .chain(LINKS.iter().map(|&(_, main, tower)| (main, tower)))
}

const LINKS: &[(&str, &str, &str)] = &[
    (
        "Sub_BossCapture_Lily",
        "Main_DefeatForestBoss",
        "ForestBoss",
    ),
    (
        "Sub_BossCapture_ElectricBoss",
        "Main_DefeatVolcanoBoss",
        "ElectricBoss",
    ),
    (
        "Sub_BossCapture_DesertBoss",
        "Main_DefeatDesertBoss",
        "DesertBoss",
    ),
    (
        "Sub_BossCapture_SnowBoss",
        "Main_DefeatSnowyMountainBoss",
        "SnowBoss",
    ),
    (
        "Sub_BossCapture_Saya",
        "Main_DefeatSakurajimaBoss",
        "SakurajimaBoss",
    ),
    (
        "Sub_BossCapture_VikingBoss",
        "Main_DefeatVikingBoss",
        "VikingBoss",
    ),
    (
        "Sub_BossCapture_Auri",
        "Main_TalkSkyBossAgain",
        "SorajimaBoss",
    ),
    (
        "Sub_BossCapture_WorldTreeDragon",
        "Main_DefeatWorldTreeDragon",
        "WorldTreeBoss",
    ),
];

pub(super) fn tower_link(id: &str) -> Option<(&'static str, &'static str)> {
    LINKS.iter().find(|v| v.0 == id).map(|v| (v.1, v.2))
}

struct Active {
    fields: Fields,
    block: usize,
    flags: Vec<(String, i32, Range<usize>)>,
    opaque: bool,
}
impl Active {
    fn read(d: &[u8], fields: Fields) -> Result<Self> {
        let block = get_number(d, &fields, "BlockIndex", INT, -1)? as usize;
        let mut flags = vec![];
        if let Some(tag) = fields.optional("IntegerMap", INTS)? {
            let (n, mut r) = tag.map(d)?;
            for _ in 0..n {
                let name = r.string()?;
                let start = r.offset();
                let value = i32::from_le_bytes(r.take(4)?.try_into()?);
                flags.push((name, value, start..r.offset()));
            }
            r.done()?;
        }
        flags.sort_by(|a, b| a.0.cmp(&b.0));
        let opaque = fields.map.len() != 4
            || fields
                .optional("StringMap", STRS)?
                .is_none_or(|t| d[t.body.clone()] != [0; 8])
            || flags
                .iter()
                .enumerate()
                .any(|(i, (k, v, _))| k != &format!("{CAN}{i}") || !matches!(v, 0 | 1));
        Ok(Self {
            fields,
            block,
            flags,
            opaque,
        })
    }
    fn fits(&self, q: &Quest) -> bool {
        !self.opaque
            && q.blocks
                .get(self.block)
                .is_some_and(|b| b.len() == self.flags.len())
    }
    fn reset(&self, p: &mut Patches, block: usize, count: usize) -> Result<()> {
        set_number(p, &self.fields, "BlockIndex", INT, block as i64)?;
        set_value(p, &self.fields, "IntegerMap", INTS, conditions(count))
    }
}
fn conditions(count: usize) -> Vec<u8> {
    let mut out = vec![0; 4];
    out.extend((count as u32).to_le_bytes());
    for i in (0..count).rev() {
        out.extend(string(&format!("{CAN}{i}")));
        out.extend([0; 4]);
    }
    out
}
fn initial(q: &Quest) -> Vec<u8> {
    // Name-keyed UE maps carry both the key type and the value type.
    let mut row = tag_bytes("QuestName", "NameProperty", &string(&q.id));
    row.extend(tag_bytes("BlockIndex", INT, &[0; 4]));
    for (key, ty, values) in [
        ("IntegerMap", INT, conditions(q.blocks[0].len())),
        ("StringMap", "StrProperty", vec![0; 8]),
    ] {
        row.extend(string(key));
        row.extend(string("MapProperty"));
        row.extend((values.len() as u32).to_le_bytes());
        row.extend([0; 4]);
        row.extend(string("NameProperty"));
        row.extend(string(ty));
        row.push(0);
        row.extend(values);
    }
    row.extend(string("None"));
    row
}
struct Journal<'a> {
    titles: &'a [Quest],
    outer: Option<&'a Tag>,
    inner: Option<Tag>,
    active: HashMap<String, Active>,
    done: NameList,
    toggles: Vec<(&'a str, bool)>,
    added: Vec<u8>,
    delta: isize,
    count: usize,
}
impl<'a> Journal<'a> {
    fn with_titles(mut self, quests: &'a [Quest]) -> Self {
        self.titles = quests;
        self
    }

    fn title(&self, id: &str) -> &str {
        self.titles
            .iter()
            .find(|q| q.id.eq_ignore_ascii_case(id))
            .map_or("関連する依頼", |q| q.title.as_str())
    }

    fn read(d: &[u8], f: &'a Fields) -> Result<Self> {
        let done = NameList::read(d, f, COMPLETED)?;
        let mut active = HashMap::new();
        let outer = f.optional(ORDERED, ARRAY)?;
        let mut inner = None;
        if let Some(t) = outer {
            let (n, tag) = t.reader(d).array_tag(ORDERED, ROW)?;
            let mut r = tag.reader(d);
            for _ in 0..n {
                let fields = r.fields()?;
                let id = fields
                    .get("QuestName", "NameProperty")?
                    .text(d)?
                    .to_ascii_lowercase();
                let a = Active::read(d, fields)?;
                ensure!(
                    active.insert(id, a).is_none(),
                    "受注中のクエストが重複しています"
                );
            }
            r.done()?;
            inner = Some(tag);
        }
        Ok(Self {
            outer,
            inner,
            titles: &[],
            count: active.len(),
            active,
            done,
            toggles: vec![],
            added: vec![],
            delta: 0,
        })
    }
    fn complete(mut self, d: &[u8], f: &Fields, p: &mut Patches, name: &'a str) -> Result<()> {
        let key = name.to_ascii_lowercase();
        ensure!(
            self.done.original.len() == self.done.keys.len()
                && !self.done.keys.contains(&key)
                && self.active.contains_key(&key),
            "受注と完了記録が一致しません"
        );
        let prior = p.delta;
        let mut reader = self
            .inner
            .as_ref()
            .context("受注中の依頼がありません")?
            .reader(d);
        let mut found = false;
        for _ in 0..self.count {
            let start = reader.offset();
            let row = reader.fields()?;
            if row
                .get("QuestName", "NameProperty")?
                .text(d)?
                .eq_ignore_ascii_case(name)
            {
                ensure!(!found, "受注が重複しています");
                p.replace(start..reader.offset(), vec![]);
                found = true;
            }
        }
        reader.done()?;
        ensure!(found, "対象の受注を特定できません");
        self.delta -= 1;
        self.toggles.push((name, true));
        self.write(d, f, p, prior)
    }
    fn write(self, d: &[u8], f: &Fields, p: &mut Patches, prior: isize) -> Result<()> {
        if let (Some(t), Some(tag)) = (self.outer, self.inner) {
            if !self.added.is_empty() {
                p.replace(tag.body.end..tag.body.end, self.added);
            }
            p.length(t.body.start, self.count, self.delta)?;
            let bytes = p.delta - prior;
            p.resize(&tag, bytes)?;
            p.resize(t, bytes)?;
        }
        self.done.update(d, f, COMPLETED, p, self.toggles)
    }
}

fn dialogue(d: &[u8], f: &Fields, flow: &str, write: Option<&mut Patches>) -> Result<i32> {
    let rec = f.get(
        "RecordData",
        "StructProperty:PalLoggedinPlayerSaveDataRecordData",
    )?;
    let fields = rec.fields(d)?;
    let tag = fields.get("NPCTalkCountMap", INTS)?;
    let (n, mut r) = tag.map(d)?;
    let mut found = None;
    for _ in 0..n {
        let key = r.string()?;
        let start = r.offset();
        let count = i32::from_le_bytes(r.take(4)?.try_into()?);
        if key.eq_ignore_ascii_case(flow) {
            ensure!(count >= 0 && found.is_none(), "会話の回数が不正です");
            found = Some((start, count));
        }
    }
    r.done()?;
    let old = found.map_or(0, |v| v.1);
    let Some(p) = write else { return Ok(old) };
    let next = old.checked_add(1).context("会話回数が上限です")?;
    if let Some((start, _)) = found {
        p.replace(start..start + 4, next.to_le_bytes().to_vec());
    } else {
        let mut entry = string(flow);
        entry.extend(next.to_le_bytes());
        p.length(tag.body.start + 4, n, 1)?;
        p.resize(tag, entry.len() as isize)?;
        p.resize(rec, entry.len() as isize)?;
        p.replace(tag.body.end..tag.body.end, entry);
    }
    Ok(next)
}

// The prerequisite in the parent Blueprint must also be reflected in this
// player's actual save. A claim is not a reward grant or a Pal spawn.
fn prerequisites(
    d: &[u8],
    f: &Fields,
    journal: &Journal<'_>,
    q: &Quest,
    changes: &Changes,
) -> Result<()> {
    ensure!(!q.npc.protected, "NPC の出現条件を照合できません");
    if !journal.done.keys.contains(&q.id.to_ascii_lowercase()) {
        fixed::verify_history(q, journal)?;
    }
    let parent = q.prerequisite.map(|v| v.0).or(q.npc.parent.as_deref());
    if let Some(parent) = parent {
        let key = parent.to_ascii_lowercase();
        ensure!(
            journal.done.keys.contains(&key)
                && !journal.active.contains_key(&key)
                && !changes.contains_key(&format!("completed/{parent}")),
            "{} には「{}」の完了が必要です",
            q.title,
            journal.title(parent)
        );
    }
    if let Some((_, tower)) = q.prerequisite {
        tower_proof(d, f, q, tower)?;
    }
    Ok(())
}

fn tower_proof(d: &[u8], f: &Fields, q: &Quest, tower: &str) -> Result<()> {
    let rec = f
        .get(
            "RecordData",
            "StructProperty:PalLoggedinPlayerSaveDataRecordData",
        )?
        .fields(d)?;
    let flags = recorded(d, &rec, "TowerBossDefeatFlag", true)?;
    let wins = recorded(d, &rec, "TowerBossDefeatCount", false)?;
    ensure!(
        flags.contains(&format!("boss_battle_name_{tower}").to_ascii_lowercase())
            && wins.contains(&format!("{tower}_normal").to_ascii_lowercase()),
        "{} には該当する塔の通常討伐記録が必要です",
        q.title
    );
    Ok(())
}

impl Form<'_> {
    pub(super) fn quests(
        &mut self,
        d: &[u8],
        f: &Fields,
        p: &mut Patches,
        world: &World,
        player: usize,
    ) -> Result<()> {
        let mut journal = Journal::read(d, f)?.with_titles(&self.rules.quests);
        if self.changes.keys().any(|key| {
            key.starts_with("stage/")
                || key.starts_with("active/")
                || key.starts_with("completed/")
                || key.starts_with("join/")
        }) {
            ensure!(
                journal.done.original.len() == journal.done.keys.len(),
                "完了したクエストが重複しています"
            );
        }
        let rules = self.rules;
        let mut protected = HashSet::new();
        let joined = self.joins(d, f, &journal, world, player)?;
        let present = |name: &str| {
            let id = name.to_ascii_lowercase();
            journal.active.contains_key(&id) || journal.done.keys.contains(&id)
        };
        for q in &rules.quests {
            if present(&q.id) {
                if q.id.starts_with("Sub_Zoe") {
                    protected.extend(["Main_TalkGrassBoss", "Main_RayneSyndicate"]);
                }
                if let Some(parents) = fixed::requirements(&q.id) {
                    protected.extend(parents.iter().copied());
                }
                if let Some((parent, _)) = tower_link(&q.id) {
                    protected.insert(parent);
                }
                if let Some(parent) = q.npc.parent.as_deref() {
                    protected.insert(parent);
                }
            }
            if q.successors.iter().any(|child| present(child)) {
                protected.insert(&q.id);
            }
            if q.npc.tracked() {
                let key = q.id.to_ascii_lowercase();
                let active = journal.active.get(&key);
                let done = journal.done.keys.contains(&key);
                let before = active.map(|a| a.block);
                let after = joined
                    .get(&q.id)
                    .or_else(|| self.changes.get(&format!("stage/{}", q.id)))
                    .and_then(|s| s.parse().ok())
                    .or(before);
                let valid = active.is_none_or(|a| !done && a.fits(q));
                let ready = prerequisites(d, f, &journal, q, self.changes).is_ok();
                let mut state = if valid {
                    q.npc.appearance(after, done, ready)
                } else {
                    "進行記録を確認".into()
                };
                if q.id == npc::DRAGON && valid && !q.npc.protected {
                    let position = if done { q.npc.talks.len() } else { 0 };
                    let result = npc::talk_count(
                        d,
                        f,
                        q,
                        before.unwrap_or(position),
                        after.unwrap_or(position),
                        p,
                    );
                    if before != after {
                        result?;
                    } else if result.is_err() {
                        state = "会話記録を確認".into();
                        protected.insert(&q.id);
                    }
                }
                let condition = q
                    .npc
                    .parent
                    .as_deref()
                    .or(q.prerequisite.map(|v| v.0))
                    .map(|v| format!("前提「{}」 ・ ", journal.title(v)))
                    .unwrap_or_default();
                self.input(
                    QUEST,
                    &format!("npc/{}", q.id),
                    &format!("NPC出現条件 ・ {}", q.title),
                    &format!("{condition}本体の出現・会話条件を照合。実際の出現はゲーム側で判定"),
                    state,
                    Control::ReadOnly,
                )?;
            }
        }
        // Dialogue belongs to RecordData, not the ordered array. Avoid two
        // independent resizes of the same map in a single player update.
        for q in &rules.quests {
            if let Some(flow) = q.npc.order.as_ref()
                && self
                    .changes
                    .get(&format!("stage/{}", q.id))
                    .is_some_and(|v| v == "0")
                && !journal.active.contains_key(&q.id.to_ascii_lowercase())
            {
                ensure!(
                    self.cheat() && self.changes.len() == 1,
                    "会話を伴う新規受注は Extended mode で 1 件ずつ反映してください"
                );
                dialogue(d, f, flow, Some(p))?;
            }
        }
        // Only patches made after this point belong to the ordered array.
        let prior = p.delta;
        for q in &rules.quests {
            let name = &q.id;
            let id = name.to_ascii_lowercase();
            let active = journal.active.get(&id);
            let completed = journal.done.keys.contains(&id);
            let linked = tower_link(name).is_some();
            let side = npc::side_quest(name);
            let special =
                linked || side || name == "Sub_HowSurviveWorldTree" || name == joins::ZOE_RETURN;
            if active.is_some() && completed
                || active.is_some_and(|a| !a.fits(q))
                || (special && q.blocks.is_empty())
                || q.npc.protected
                || linked && q.prerequisite.is_none()
            {
                self.input(
                    QUEST,
                    &format!("stage/{name}"),
                    &q.title,
                    "条件形式が未確認または受注・完了が重複しています",
                    "保護",
                    Control::ReadOnly,
                )?;
                continue;
            }
            if !special && active.is_none() {
                let key = format!("completed/{name}");
                if protected.contains(name.as_str())
                    || name.starts_with("Test_")
                    || name.starts_with("Hidden_")
                    || name.starts_with("Sub_Zoe")
                    || name.starts_with("Sub_TowerBoss")
                    || name.starts_with("Sub_BossRejoin")
                    || name.starts_with("Sub_PalDisplay")
                    || name.ends_with("Reward")
                    || matches!(
                        name.as_str(),
                        "Main_WorldTreeAbyss"
                            | "Main_CollectKeySpheres"
                            | "Main_DefeatWorldTreeMiddleBoss"
                    )
                    || q.npc.tracked()
                    || !q.successors.is_empty()
                    || q.blocks.is_empty()
                {
                    self.input(
                        QUEST,
                        &key,
                        &q.title,
                        "後続クエストまたは特殊な進行を保護",
                        u8::from(completed),
                        Control::ReadOnly,
                    )?;
                    continue;
                }
                let next = self.input(
                    QUEST,&key,&q.title, if completed {
                        "完了記録のみ。解除するとゲーム内で再受注・報酬の再取得が可能になる場合があります。Extended mode 専用"
                    } else {"完了記録のみ ・ 報酬なし ・ Extended mode 専用"},
                    u8::from(completed), if self.cheat() {Control::Toggle} else {Control::ReadOnly},
                )? == "1";
                if completed != next {
                    ensure!(self.cheat(), "クエストの完了記録は Extended mode 専用です");
                    if next {
                        for (main, tower) in story_bosses() {
                            if main == name {
                                tower_proof(d, f, q, tower)?;
                            }
                        }
                    }
                    journal.toggles.push((name, next));
                }
                continue;
            }
            let old = active.map_or_else(
                || {
                    if completed {
                        "done".into()
                    } else {
                        "new".into()
                    }
                },
                |a| a.block.to_string(),
            );
            let mut options = vec![];
            let available = special
                && !protected.contains(name.as_str())
                && !npc::delivery(name)
                && !joined.blocked.contains(name)
                && (name != joins::ZOE_RETURN || active.is_some());
            let blocked = if !completed && available {
                if side && active.is_none() && !self.cheat() {
                    Some("未受注のNPC依頼の追加は Extended mode 専用です".to_owned())
                } else {
                    prerequisites(d, f, &journal, q, self.changes)
                        .err()
                        .map(|e| e.to_string())
                }
            } else {
                None
            };
            let available = available && blocked.is_none();
            let can_advance = active.is_some_and(|a| a.flags.iter().all(|(_, v, _)| *v == 1));
            if let Some(current) = active
                && available
            {
                for (i, block) in q.blocks.iter().enumerate() {
                    if !self.cheat()
                        && i != current.block
                        && !(can_advance && i == current.block + 1)
                        || joined.no_space.contains(name)
                            && i == q.blocks.len() - 1
                            && i != current.block
                        || name == npc::DRAGON && i < current.block
                        || name == "Sub_BossCapture_Saya"
                            && (i > 1 || active.is_some_and(|a| a.block > 1))
                    {
                        continue;
                    }
                    let mut label =
                        format!("{} / {}　{}", i + 1, q.blocks.len(), block.join(" ・ "));
                    if q.npc.tracked() {
                        let hint = q.npc.appearance(Some(i), false, true);
                        if hint != "該当なし" {
                            label.push_str(&format!("　〔{hint}〕"));
                        }
                    }
                    options.push((i.to_string(), label));
                }
            } else if available
                && active.is_none()
                && !completed
                && (q.prerequisite.is_some() || side && npc::orderable(q))
                && journal.inner.is_some()
            {
                options.push(("new".into(), "未受注".into()));
                options.push(("0".into(), format!("受注　{}", q.blocks[0].join(" ・ "))));
            }
            let ctl = if options.len() > 1 {
                Control::Choice(Arc::new(options))
            } else {
                Control::ReadOnly
            };
            let value = if completed {
                "完了".into()
            } else if active.is_none() && matches!(ctl, Control::ReadOnly) {
                "未受注".into()
            } else {
                old.clone()
            };
            let detail = if let Some(reason) = &blocked {
                reason.as_str()
            } else if completed {
                "完了済み。報酬の二重取得防止のため再受注不可"
            } else if available && !self.cheat() && active.is_some() && !can_advance {
                "Standard mode では現在の目的をすべて達成してから次の段階へ進めます"
            } else if joined.no_space.contains(name) {
                "加入会話へ進むにはボックスに 2 枠の空きが必要です"
            } else if q.npc.join.is_some() && active.is_some() {
                "最終報告の条件と Extended mode での受取は「NPC加入」で確認できます"
            } else if !available {
                "後続の進行・納品・特殊な会話を保護。ゲーム内で進めてください"
            } else if fixed::requirements(name).is_some() {
                if active.is_none() && q.npc.order.is_some() {
                    "会話と受注を同期。Extended mode 専用・1 件ずつ反映"
                } else {
                    "段階変更で目的をリセット。受取は「クエスト報酬」で確認できます"
                }
            } else if name == npc::DRAGON {
                "進行と会話履歴を同期。第 9 段階のタマゴと設計図は「NPC報酬」で受領できます（Extended mode 専用）"
            } else if side {
                "新規受注は Extended mode 専用。NPC出現条件を照合し、最終報告はゲーム内で実行"
            } else if active.is_none() {
                "本体・前提クエスト・通常討伐を照合して受注"
            } else {
                "段階変更で目的をリセット。スキップは Extended mode 専用。報酬はゲーム内で受領"
            };
            let key = format!("stage/{name}");
            let mut next = self.input(QUEST, &key, &q.title, detail, &value, ctl)?;
            if let Some(stage) = joined.get(name) {
                let field = self.fields.last().context("段階を確認できません")?;
                field.check(stage)?;
                self.expect_value(&key, stage)?;
                next.clone_from(stage);
            }
            let changed = next != value;
            if changed {
                ensure!(
                    !self
                        .changes
                        .keys()
                        .any(|k| k.starts_with(&format!("active/{name}/"))),
                    "段階と以前の目的は同時に変更できません"
                );
                prerequisites(d, f, &journal, q, self.changes)?;
                if let Some(a) = active {
                    let i = next.parse::<usize>()?;
                    ensure!(
                        self.cheat()
                            || (i == a.block + 1 && a.flags.iter().all(|(_, v, _)| *v == 1)),
                        "Standard mode では現在の目的をすべて達成してから次の段階へ進めます"
                    );
                    a.reset(p, i, q.blocks[i].len())?;
                } else {
                    ensure!(
                        !side || self.cheat(),
                        "未受注のNPC依頼の追加は Extended mode 専用です"
                    );
                    journal.added.extend(initial(q));
                    journal.delta += 1;
                }
            }
            if let Ok(block) = next.parse::<usize>() {
                for (i, label) in q.blocks[block].iter().enumerate() {
                    let current = active.filter(|_| !changed).map(|a| &a.flags[i]);
                    let old = current.is_some_and(|(_, v, _)| *v == 1);
                    if !available
                        || name == npc::DRAGON
                        || block + 1 == q.blocks.len()
                        || name == "Sub_BossCapture_Saya" && block >= 1
                    {
                        let guidance = if q.npc.join.is_some() && block + 1 == q.blocks.len() {
                            "加入の確定と納品条件は「NPC加入」で確認できます"
                        } else if fixed::requirements(name).is_some() && block + 1 == q.blocks.len()
                        {
                            "最終報告の条件と受取は「クエスト報酬」で確認できます"
                        } else {
                            "会話・納品・報酬はゲーム内で進めてください"
                        };
                        self.input(
                            QUEST,
                            &format!("active/{name}/{CAN}{i}"),
                            label,
                            &format!("{}　{guidance}", q.title),
                            u8::from(old),
                            Control::ReadOnly,
                        )?;
                        continue;
                    }
                    let next = self.input(
                        QUEST,
                        &format!("active/{name}/{CAN}{i}"),
                        label,
                        &format!("{}　目的 {}　Extended mode 専用", q.title, i + 1),
                        u8::from(old),
                        if self.cheat() {
                            Control::Toggle
                        } else {
                            Control::ReadOnly
                        },
                    )? == "1";
                    if old != next {
                        ensure!(self.cheat(), "目的の達成状態は Extended mode 専用です");
                        prerequisites(d, f, &journal, q, self.changes)?;
                        p.replace(
                            current.context("目的を確認できません")?.2.clone(),
                            vec![u8::from(next), 0, 0, 0],
                        );
                    }
                }
            }
        }
        journal.write(d, f, p, prior)
    }
}
