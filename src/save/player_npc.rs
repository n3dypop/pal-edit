//! The live NPCs are spawned by the game's quest rules. Change the journal
//! and verified dialogue records, never insert transient actors into Level.
use super::*;
use tables::Quest;

pub(in crate::save) const DRAGON: &str = "Sub_BossCapture_WorldTreeDragon";

pub(super) fn side_quest(id: &str) -> bool {
    id.starts_with("Sub_LoneWolf")
        || id.starts_with("Sub_StrongOldMan")
        || id.starts_with("Sub_RookieExpeditionTeam")
}

pub(super) fn delivery(id: &str) -> bool {
    id == "Sub_StrongOldMan04"
}

pub(super) fn orderable(q: &Quest) -> bool {
    q.npc.order.is_some()
        || q.npc.parent.is_some()
        || matches!(
            q.id.as_str(),
            "Sub_StrongOldMan01" | "Sub_RookieExpeditionTeam01"
        )
}
const FLOW: &str =
    "/Game/Pal/Blueprint/Quest/WorldTreeDragon/Flow/FABP_Quest_BossCapture_WorldTreeDragon_";
const SPAWN: &str = "/Game/Pal/Blueprint/Spawner/SpawnerRule/BP_SpawnerRule_";

// Each row names a cooked rule, not the block number. A rule is usable
// only if its serialized quest and every block reference can be resolved.
const RULES: &[(&str, &str, &str, &str)] = &[
    (
        "Sub_BossCapture_Lily",
        "ForestBoss",
        "SubQuest_BossCapture_Lily_Encounter",
        "リリィ・出会い",
    ),
    (
        "Sub_BossCapture_Lily",
        "ForestBoss",
        "SubQuest_BossCapture_Lily_BattleLily",
        "リリィ・共闘",
    ),
    (
        "Sub_BossCapture_Lily",
        "ForestBoss",
        "SubQuest_BossCapture_Lily_Enemy",
        "敵集団",
    ),
    (
        "Sub_BossCapture_ElectricBoss",
        "ElectricBoss",
        "BossCapture_ElectricBoss_Encounter",
        "アクセル",
    ),
    (
        "Sub_BossCapture_ElectricBoss",
        "ElectricBoss",
        "BossCapture_ElectricBoss_Battle",
        "共闘",
    ),
    (
        "Sub_BossCapture_DesertBoss",
        "DesertBoss",
        "DesertBoss_Investigation",
        "マーカス・調査",
    ),
    (
        "Sub_BossCapture_DesertBoss",
        "DesertBoss",
        "BossCapture_DesertBoss_Battle",
        "共闘",
    ),
    (
        "Sub_BossCapture_SnowBoss",
        "SnowBoss",
        "BossCapture_SnowBoss_Encounter",
        "ヴィクター",
    ),
    (
        "Sub_BossCapture_SnowBoss",
        "SnowBoss",
        "BossCapture_SnowBoss_BlackGriffon",
        "ゼノグリフ",
    ),
    (
        "Sub_BossCapture_Saya",
        "SakurajimaBoss",
        "BossCapture_SakurajimaBoss_Encounter",
        "サヤ",
    ),
    (
        "Sub_BossCapture_Auri",
        "SorajimaBoss",
        "BossCapture_SorajimaBoss_FirstTalk",
        "アウリ",
    ),
    (
        "Sub_BossCapture_VikingBoss",
        "VikingBoss",
        "VikingBoss_Village",
        "ビョルン・集落",
    ),
    (
        "Sub_BossCapture_VikingBoss",
        "VikingBoss",
        "Quest_VikingBoss_Capture01_Ally",
        "同行者①",
    ),
    (
        "Sub_BossCapture_VikingBoss",
        "VikingBoss",
        "Quest_VikingBoss_Capture01_Enemy",
        "討伐対象①",
    ),
    (
        "Sub_BossCapture_VikingBoss",
        "VikingBoss",
        "Quest_VikingBoss_Capture02_Ally",
        "同行者②",
    ),
    (
        "Sub_BossCapture_VikingBoss",
        "VikingBoss",
        "Quest_VikingBoss_Capture02_Enemy",
        "討伐対象②",
    ),
    (
        "Sub_BossCapture_VikingBoss",
        "VikingBoss",
        "Quest_VikingBoss_Capture03_Ally",
        "同行者③",
    ),
    (
        "Sub_BossCapture_VikingBoss",
        "VikingBoss",
        "Quest_VikingBoss_Capture03_Enemy",
        "討伐対象③",
    ),
    (
        "Sub_TowerBossRejoin_VikingBoss",
        "VikingBoss",
        "Quest_VikingBoss_Rejoin_Enemy",
        "再加入・討伐対象",
    ),
    (
        "Sub_TowerBossRejoin_Awaken_VikingBoss",
        "VikingBoss",
        "Quest_VikingBoss_RejoinAwaken_Enemy",
        "覚醒後・討伐対象",
    ),
    (
        "Main_DefeatSakurajimaBoss",
        "",
        "MainQuest_SakurajimaBoss_KillEnemy",
        "敵集団",
    ),
    (
        "Main_DefeatSnowyMountainBoss",
        "",
        "MainQuest_SnowBoss_KillEnemy",
        "敵集団",
    ),
    (
        "Main_DefeatVolcanoBoss",
        "",
        "MainQuest_VolcanoBoss_Porter001",
        "運び屋",
    ),
    ("Sub_LoneWolf02", "", "LoneWolf2_Enemy", "敵"),
    ("Sub_LoneWolf02", "", "LoneWolf2_Friend", "仲間"),
    ("Sub_LoneWolf03", "", "LoneWolf3", "依頼人"),
    ("Sub_LoneWolf03", "", "LoneWolf3_Defeat", "討伐対象"),
    (
        "Sub_RookieExpeditionTeam01",
        "",
        "RookieExpeditionTeam01",
        "討伐対象",
    ),
    (
        "Sub_RookieExpeditionTeam02",
        "",
        "RookieExpeditionTeam02_Enemy",
        "討伐対象",
    ),
    (
        "Sub_RookieExpeditionTeam02",
        "",
        "RookieExpeditionTeam02_NPC",
        "依頼人",
    ),
    (
        "Sub_RookieExpeditionTeam03",
        "",
        "RookieExpeditionTeam03",
        "依頼人",
    ),
    (
        "Sub_RookieExpeditionTeam04",
        "",
        "RookieExpeditionTeam04",
        "依頼人",
    ),
    (
        "Sub_StrongOldMan01",
        "",
        "SubQuest_StrongOldMan01",
        "依頼人",
    ),
    ("Sub_StrongOldMan01", "", "SubQuest_StrongOldMan01_02", "敵"),
    (
        "Sub_StrongOldMan02",
        "",
        "SubQuest_StrongOldMan02",
        "依頼人",
    ),
    ("Sub_StrongOldMan02", "", "SubQuest_StrongOldMan02_2", "敵"),
    ("Sub_StrongOldMan03", "", "SubQuest_StrongOldMan03", "敵"),
    (
        "Sub_StrongOldMan05",
        "",
        "SubQuest_StrongOldMan05",
        "依頼人",
    ),
    ("Sub_StrongOldMan05", "", "SubQuest_StrongOldMan05_2", "敵"),
];

#[derive(Clone, Default)]
pub(in crate::save) struct Npc {
    pub(super) order: Option<String>,
    rules: Vec<Rule>,
    pub parent: Option<String>,
    pub protected: bool,
    pub talks: Vec<String>,
    pub(super) join: Option<Join>,
}

#[derive(Clone)]
pub(super) struct Join {
    // Multi-purpose graphs can already have a positive counter on first
    // arrival. Only a single-purpose final conversation must be unused.
    pub unique_flow: Option<String>,
    pub flow: String,
    pub delivery: Option<(String, u32, String)>,
}

#[derive(Clone)]
struct Rule {
    label: &'static str,
    stages: HashSet<usize>,
    ordered: bool,
    completed: Option<bool>,
    parent: Option<String>,
}

impl Npc {
    pub fn tracked(&self) -> bool {
        self.protected || !self.rules.is_empty() || !self.talks.is_empty()
    }

    pub fn appearance(&self, stage: Option<usize>, done: bool, ready: bool) -> String {
        if self.protected {
            return "出現条件を照合できません".into();
        }
        if !ready {
            return "前提未達成".into();
        }
        if !self.talks.is_empty() {
            return if done {
                "再会話".into()
            } else if let Some(stage) = stage {
                format!("会話 {}/{}", stage + 1, self.talks.len())
            } else {
                "未受注".into()
            };
        }
        let labels = self
            .rules
            .iter()
            .filter(|r| {
                if done {
                    r.completed.unwrap_or(r.parent.is_some())
                } else if let Some(i) = stage {
                    r.stages.contains(&i) || r.ordered || r.parent.is_some()
                } else {
                    r.parent.is_some()
                }
            })
            .map(|r| crate::i18n::text(r.label))
            .collect::<Vec<_>>();
        if labels.is_empty() {
            "該当なし".into()
        } else {
            labels.join(if crate::i18n::active() { " · " } else { "・" })
        }
    }
}

fn word(d: &mut &[u8]) -> Option<u32> {
    let (bytes, rest) = d.split_first_chunk::<4>()?;
    *d = rest;
    Some(u32::from_le_bytes(*bytes))
}

fn rule(g: &Game, q: &Quest, folder: &str, stem: &str, label: &'static str) -> Option<Rule> {
    let path = if folder.is_empty() {
        format!("{SPAWN}{stem}")
    } else {
        format!("/Game/Pal/Blueprint/Quest/{folder}/NPC/Rules/BP_SpawnerRule_{stem}")
    };
    let (n, x) = g.assets.quest_package(&path).ok()?;
    let has = |s: &str| n.iter().any(|k| k == s);
    // The package FName may store the trailing numeric suffix separately.
    // The generated class name always includes it before the _C suffix.
    if !has(&format!("BP_SpawnerRule_{stem}_C"))
        || !has("BP_SpawnerRuleBase_C")
        || !has("DT_PalQuestData")
    {
        return None;
    }
    // Auri overrides Validate to also require the second main conversation.
    let custom = q.id == "Sub_BossCapture_Auri";
    if custom && !(has("Main_TalkSkyBossAgain") && has("IsQuestCompleted")) {
        return None;
    }
    let anchor = b"BPTYPE_Normal\0";
    let pos = x.windows(anchor.len()).position(|v| v == anchor)? + anchor.len();
    let mut d = x[pos..].strip_prefix(&[0, 3])?;
    let count = word(&mut d)?;
    if !(1..=16).contains(&count) {
        return None;
    }
    let mut rule = Rule {
        label,
        stages: HashSet::new(),
        ordered: false,
        completed: None,
        parent: None,
    };
    let mut indices = HashSet::new();
    let mut table = None;
    // Conditions carry a table row, state (Ordered=0, Completed=1),
    // optional class import and a spawn enum. False may be omitted.
    for _ in 0..count {
        d = d.strip_prefix(&[128, 9])?;
        let mask = d.split_off_first()?;
        d = d.strip_prefix(&[0, 5])?;
        let reference = word(&mut d)? as i32;
        if reference >= 0 || table.replace(reference).is_some_and(|v| v != reference) {
            return None;
        }
        let id = n.get(word(&mut d)? as usize)?;
        if word(&mut d)? != 0 {
            return None;
        }
        if *mask == 2 && *id == q.id {
            let import = word(&mut d)? as i32;
            if import >= 0 || !indices.insert(import) {
                return None;
            }
        } else if matches!(*mask, 4 | 12) {
            d = d.strip_prefix(&[1])?;
            if *id == q.id {
                if rule.completed.replace(*mask == 4).is_some() {
                    return None;
                }
            } else if *mask != 4 || rule.parent.replace(id.clone()).is_some() {
                return None;
            }
        } else if *id == q.id && matches!(*mask, 6 | 14) {
            rule.ordered = *mask == 6;
        } else {
            return None;
        }
        if mask & 8 == 0 {
            d = d.strip_prefix(&[1])?;
        }
    }
    if !d.starts_with(&[0; 4]) || (!custom && d.len() != 8) {
        return None;
    }
    // The rules here reference one quest and all class-specific branches
    // are positive. Resolve the entire import set, independent of order.
    let paths = n
        .iter()
        .filter(|v| v.starts_with("/Game/") && v.contains("QuestBlock_"))
        .collect::<Vec<_>>();
    if paths.len() != indices.len() || !(1..=paths.len() as i32).all(|n| indices.contains(&-n)) {
        return None;
    }
    for path in paths {
        let mut hits = q
            .classes
            .iter()
            .enumerate()
            .filter(|(_, row)| row.contains(path));
        let (stage, _) = hits.next()?;
        if hits.next().is_some() {
            return None;
        }
        rule.stages.insert(stage);
    }
    Some(rule)
}

// FGuid is four little-endian words. The flow header immediately preceding
// its node map contains the key used by RecordData.NPCTalkCountMap.
pub(in crate::save) fn flow_id(x: &[u8], root: u8) -> Option<String> {
    let header = [1, 4, 1, 3, root, 0, 0, 0];
    let mut matches = x.windows(32).enumerate().filter(|(pos, w)| {
        if w[..8] != header || w[8..24] == [0; 16] || w[24..28] != [0; 4] {
            return false;
        }
        let nodes = u32::from_le_bytes(w[28..32].try_into().unwrap()) as usize;
        (1..=4096).contains(&nodes) && pos + 40 + 20 * nodes == x.len()
    });
    let (_, w) = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    Some(
        w[8..24]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| format!("{:08X}", u32::from_le_bytes(*b)))
            .collect(),
    )
}

fn dragon(g: &Game, q: &Quest) -> Option<Vec<String>> {
    if q.classes.len() != 9 {
        return None;
    }
    let mut ids = vec![];
    for (index, classes) in q.classes.iter().enumerate() {
        let [class] = classes.as_slice() else {
            return None;
        };
        let (n, x) = g
            .assets
            .quest_package(&format!("{FLOW}{:03}", (index + 1) * 10))
            .ok()?;
        let required = if index == 8 {
            "FNBP_CompleteQuest_C"
        } else {
            "FNBP_ProgressQuest_C"
        };
        let has = |s: &str| n.iter().any(|v| v == s);
        if !(has("PalNPCTalkFlowAssetBase")
            && has(required)
            && has("FNBP_QuestBlockBranch_C")
            && has(&q.id)
            && has(class))
        {
            return None;
        }
        let id = flow_id(&x, 1)?;
        if ids.contains(&id) {
            return None;
        }
        ids.push(id);
    }
    Some(ids)
}

pub(super) fn load(g: &Game, quests: &mut [Quest]) {
    let ids = quests.iter().map(|q| q.id.clone()).collect::<HashSet<_>>();
    let wolf = quests
        .iter()
        .any(|q| q.id == "Sub_LoneWolf01" && q.successors.iter().any(|v| v == "Sub_LoneWolf02"));
    for quest in quests {
        if let Some((join, label)) = join_flow(g, quest) {
            quest.npc.join = Some(join);
            quest.npc.rules.push(Rule {
                label,
                stages: HashSet::from([quest.classes.len() - 1]),
                ordered: false,
                completed: Some(false),
                parent: None,
            });
        }
        if let Some((_, folder)) = quest.prerequisite {
            for &(boss, stem, label) in TALKABLES {
                if boss != folder {
                    continue;
                }
                if let Some(stages) = talkable(g, quest, folder, stem) {
                    quest.npc.rules.push(Rule {
                        label,
                        stages,
                        ordered: false,
                        completed: Some(false),
                        parent: None,
                    });
                } else {
                    quest.npc.protected = true;
                }
            }
        }
        if quest.id == "Sub_LoneWolf02" {
            if wolf {
                quest.npc.parent = Some("Sub_LoneWolf01".into());
            } else {
                quest.npc.protected = true;
            }
        }
        if quest.id == DRAGON {
            if let Some(ids) = dragon(g, quest) {
                quest.npc.talks = ids;
            } else {
                quest.npc.protected = true;
            }
        }
        for &(id, folder, stem, label) in RULES {
            if id != quest.id {
                continue;
            }
            let Some(entry) = rule(g, quest, folder, stem, label) else {
                quest.npc.protected = true;
                continue;
            };
            if let Some(parent) = entry.parent.as_ref()
                && (!ids.contains(parent) || quest.npc.parent.replace(parent.clone()).is_some())
            {
                quest.npc.protected = true;
            }
            quest.npc.rules.push(entry);
        }
    }
}

// A level talkable need not have a spawner. Resolve every positive class
// reference and its quest name before advertising the interaction.
const TALKABLES: &[(&str, &str, &str)] = &[
    ("ForestBoss", "BossCapture_Lily_RequestBamboo", "竹林の民"),
    ("ForestBoss", "BossCapture_Lily_PrivateLily", "リリィ・会話"),
    ("ForestBoss", "BossCapture_Lily_Lyleen", "リリクイン"),
    (
        "ElectricBoss",
        "BossCapture_ElectricBoss_Request",
        "塔の依頼人",
    ),
    (
        "ElectricBoss",
        "BossCapture_ElectricBoss_CliffThunderDragonMan",
        "ボルゼクス",
    ),
    ("SnowBoss", "BossCapture_SnowBoss_Request", "塔の依頼人"),
    (
        "VikingBoss",
        "TowerBase_BossCapture_VikingBoss",
        "塔の依頼人",
    ),
];

// A class import must name the generated class in its own package.
// Unreal uses negative, one-based indices. Never follow exports here.
fn block_import(imports: &[(String, i32)], index: i32) -> Option<&str> {
    let get = |n: i32| imports.get(usize::try_from(n.checked_neg()?.checked_sub(1)?).ok()?);
    let (class, outer) = get(index)?;
    let (path, root) = get(*outer)?;
    (*root == 0 && class.strip_suffix("_C")? == path.rsplit_once('/')?.1).then_some(path)
}

fn talkable(g: &Game, q: &Quest, folder: &str, stem: &str) -> Option<HashSet<usize>> {
    let path = format!("/Game/Pal/Blueprint/Quest/{folder}/Talk/BP_PalTalkableLevelObject_{stem}");
    let (names, data) = g.assets.quest_package(&path).ok()?;
    let id = names.iter().position(|n| n == &q.id)? as u32;
    let classes = names
        .iter()
        .filter(|n| n.starts_with("/Game/") && n.contains("QuestBlock_"))
        .collect::<Vec<_>>();
    let mut stages = HashSet::new();
    for class in &classes {
        let mut hits = q
            .classes
            .iter()
            .enumerate()
            .filter(|(_, row)| row.contains(class));
        stages.insert(hits.next()?.0);
        if hits.next().is_some() {
            return None;
        }
    }
    let imports = g.assets.quest_imports(&path).ok()?;
    let marker = b"BPTYPE_Normal\0";
    let start = data.windows(marker.len()).position(|w| w == marker)? + marker.len();
    let mut refs = HashSet::new();
    for w in data[start..]
        .windows(17)
        .filter(|w| w[..3] == [128, 13, 34])
    {
        let import = i32::from_le_bytes(w[11..15].try_into().ok()?);
        let target = block_import(&imports, import)?;
        if w[3..7] != id.to_le_bytes()
            || w[7..11] != [0; 4]
            || !classes.iter().any(|class| class.as_str() == target)
            || !refs.insert(target)
            || w[15..] != [1, 1]
        {
            return None;
        }
    }
    (!refs.is_empty() && refs.len() == classes.len()).then_some(stages)
}

fn delivery_item(g: &Game, class: &str, zoe: bool) -> Option<(String, u32, String)> {
    let (names, data) = g.assets.quest_package(class).ok()?;
    if !names.iter().any(|n| n == "CountItemNum") {
        return None;
    }
    let marker = b"BPTYPE_Normal\0";
    let start = data.windows(marker.len()).position(|w| w == marker)? + marker.len();
    let cdo = &data[start..];
    let key = if zoe {
        if !cdo.starts_with(&[0, 8, 7, 3, 0, 1, 128, 3, 1, 0, 3]) {
            return None;
        }
        19
    } else {
        if !cdo.starts_with(&[0, 4, 7, 3, 1, 3]) {
            return None;
        }
        14
    };
    let mut bytes = cdo
        .get(key..)?
        .strip_prefix(&[0, 0, 0, 0, 1, 0, 0, 0, 0, 3])?;
    let mut id = names.get(word(&mut bytes)? as usize)?.clone();
    let n = word(&mut bytes)?;
    if n != 0 {
        id.push_str(&format!("_{}", n - 1));
    }
    let count = word(&mut bytes)?;
    if !(1..=1000).contains(&count)
        || !bytes.starts_with(&[0, 3, 1, 0, 0, 0])
        || zoe && (id != "QuestItem_Zoe_1" || count != 1 || cdo.get(11..19) != cdo.get(29..37))
    {
        return None;
    }
    let label = g.assets.item(&id).unwrap_or_else(|| id.clone());
    Some((id, count, label))
}

fn join_flow(g: &Game, q: &Quest) -> Option<(Join, &'static str)> {
    let pair = q.pair.as_ref()?;
    let (flow, actor, label) = match q.id.as_str() {
        "Sub_BossCapture_Lily" => (
            "Lily_Bamboo",
            "BossCapture_Lily_FinalLily",
            "リリィ・最終報告",
        ),
        "Sub_BossCapture_ElectricBoss" => (
            "ElectricBoss_050_Join",
            "BossCapture_ElectricBoss_Final",
            "アクセルと相棒・加入会話",
        ),
        "Sub_BossCapture_DesertBoss" => ("DesertBoss_070_Join", "", "マーカス・加入会話"),
        "Sub_BossCapture_SnowBoss" => (
            "SnowBoss_Stage_007",
            "BossCapture_SnowBoss_TowerSide",
            "ヴィクター・最終報告",
        ),
        "Sub_BossCapture_Saya" => ("SakurajimaBoss_Stage_003", "", "サヤ・加入会話"),
        "Sub_BossCapture_Auri" => ("SorajimaBoss_Villager", "", "アウリ・加入会話"),
        "Sub_BossCapture_VikingBoss" => (
            "VikingBoss_Stage_012_Talkable",
            "TowerBase_BossCapture_VikingBoss_Stage_012",
            "ビョルン・加入会話",
        ),
        "Sub_Zoe03" => ("", "", "ゾーイ・納品"),
        "Sub_Zoe04" => ("", "", "ゾーイ・再加入報告"),
        "Sub_TowerBossRejoin_Lily" => ("Lily", "", "リリィ・再加入納品"),
        "Sub_TowerBossRejoin_DesertBoss"
        | "Sub_TowerBossRejoin_SnowBoss"
        | "Sub_TowerBossRejoin_SakurajimaBoss"
        | "Sub_TowerBossRejoin_SorajimaBoss" => ("Rejoin", "", "再加入・納品"),
        "Sub_TowerBossRejoin_ElectricBoss" | "Sub_TowerBossRejoin_VikingBoss" => {
            ("Rejoin", "", "再加入・最終報告")
        }
        _ => return None,
    };
    let [class] = q.classes.last()?.as_slice() else {
        return None;
    };
    let path = if flow.is_empty() {
        "/Game/Pal/Blueprint/FlowGraph/NPCTalkFlow/Graph/FABP_GrassBoss01".to_string()
    } else if flow == "Rejoin" {
        format!(
            "/Game/Pal/Blueprint/Quest/{0}/Flow/FABP_Quest_TowerBossRejoin_{0}",
            pair.npc
        )
    } else {
        format!(
            "/Game/Pal/Blueprint/Quest/{}/Flow/FABP_Quest_BossCapture_{flow}",
            pair.npc
        )
    };
    let (names, data) = g.assets.quest_package(&path).ok()?;
    for required in [
        "PalNPCTalkFlowAssetBase",
        "FNBP_GetCharacter_C",
        "FNBP_CompleteQuest_C",
        "FNBP_QuestBlockBranch_C",
        &q.id,
        class,
    ] {
        if !names.iter().any(|n| n == required) {
            return None;
        }
    }
    let guid = flow_id(&data, if flow.is_empty() { 3 } else { 1 })?;
    let isolated = pair.experience.is_some()
        && names
            .iter()
            .filter(|n| n.starts_with("/Game/") && n.contains("QuestBlock_"))
            .count()
            == 1;
    let last = q.classes.len() - 1;
    if !actor.is_empty() && !talkable(g, q, &pair.npc, actor)?.contains(&last) {
        return None;
    }
    if pair.npc == "ElectricBoss"
        && pair.experience.is_some()
        && !talkable(
            g,
            q,
            &pair.npc,
            "BossCapture_ElectricBoss_FinalThunderDragonMan",
        )?
        .contains(&last)
    {
        return None;
    }
    let delivery = if q.id == "Sub_Zoe03" || pair.experience.is_none() && q.classes.len() == 1 {
        if !names.iter().any(|n| n == "FNBP_QuestDeliveryItem_C") {
            return None;
        }
        Some(delivery_item(g, class, q.id == "Sub_Zoe03")?)
    } else {
        None
    };
    Some((
        Join {
            unique_flow: isolated.then(|| guid.clone()),
            flow: guid,
            delivery,
        },
        label,
    ))
}

// The final flow also handles loop dialogue, egg choice and rejoining.
// Never replay it or delete its record to simulate a rollback.
pub(in crate::save) fn talk_count(
    d: &[u8],
    f: &Fields,
    q: &Quest,
    from: usize,
    to: usize,
    p: &mut Patches,
) -> Result<()> {
    ensure!(
        to >= from && to <= q.npc.talks.len() && (to < q.npc.talks.len() || to - from <= 1),
        "会話の巻き戻しと最終会話の飛び越しはできません"
    );
    let rec = f.get(
        "RecordData",
        "StructProperty:PalLoggedinPlayerSaveDataRecordData",
    )?;
    let fields = rec.fields(d)?;
    let talks = fields.get("NPCTalkCountMap", "MapProperty:NameProperty:IntProperty")?;
    let (count, mut r) = talks.map(d)?;
    let mut seen = HashMap::new();
    for _ in 0..count {
        let name = r.string()?.to_ascii_uppercase();
        let n = i32::from_le_bytes(r.take(4)?.try_into()?);
        ensure!(seen.insert(name, n).is_none(), "会話記録に重複があります");
    }
    r.done()?;
    let mut add = vec![];
    for (i, id) in q.npc.talks.iter().enumerate() {
        let entry = seen.get(id).copied();
        ensure!(
            if i < from {
                entry.is_some_and(|n| n > 0)
            } else {
                entry.is_none()
            },
            "{} の段階と会話 {} の記録が一致しません",
            q.title,
            i + 1
        );
        if (from..to).contains(&i) {
            add.extend(string(id));
            add.extend(1i32.to_le_bytes());
        }
    }
    if !add.is_empty() {
        p.length(talks.body.start + 4, count, (to - from) as isize)?;
        p.resize(talks, add.len() as isize)?;
        p.resize(rec, add.len() as isize)?;
        p.replace(talks.body.end..talks.body.end, add);
    }
    Ok(())
}

#[cfg(test)]
mod import_tests {
    use super::*;
    #[test]
    fn class_must_be_in_its_declared_package() {
        let mut names = [
            ("Block_C".into(), -2),
            ("/Game/Block".into(), 0),
            ("Wrong_C".into(), -2),
        ];
        assert_eq!(block_import(&names, -1), Some("/Game/Block"));
        for index in [0, 1, -2, -3, -4, i32::MIN] {
            assert_eq!(block_import(&names, index), None);
        }
        names[1].1 = -1;
        assert_eq!(block_import(&names, -1), None);
    }
}
