//! Compare the authored rows with the cooked data asset consumed by the
//! display NPC. The latter, including its order, drives the in-game request.
use super::super::records::{name, read_text, word};
use super::*;
use crate::save::player::{
    npc::flow_id,
    tables::{Quest, quest_keys},
};

pub(super) struct Request {
    pub id: String,
    pub species: String,
    pub rewards: Vec<(String, u32)>,
    pub steps: usize,
}
pub(super) struct Area {
    pub letter: char,
    pub quest: Quest,
    pub flow: String,
    pub requests: Vec<Request>,
}

fn requests(g: &Game) -> Option<Vec<Vec<Request>>> {
    let (names, d) = g.assets.table("DT_PalDisplayNPCData").ok()?;
    let (pool, raw) = g.assets.display_requests().ok()?;
    if !names.iter().any(|n| n == "PalDisplayRequestData_DataAsset")
        || word(&d, 10)? != 54
        || !pool.iter().any(|n| n == "PalDisplayRequestDataAsset")
        || raw.get(..10)? != [0, 3, 0, 0, 0, 0, 54, 0, 0, 0]
    {
        return None;
    }
    let mut t = 14;
    let mut i = 10;
    let mut groups = vec![];
    for (region, count) in [6, 6, 6, 6, 5, 5, 5, 7, 8].into_iter().enumerate() {
        let letter = (b'A' + region as u8) as char;
        let category = region as u8 * 5;
        let mut group = vec![];
        for stage in 1..=count {
            let id = format!("Area_{letter}1_{stage}");
            if name(&names, &d, t)? != id || name(&pool, &raw, i)? != id {
                return None;
            }
            let mask = if category == 0 {
                [128, 9, 1]
            } else {
                [0, 9, category]
            };
            if d.get(t + 8..t + 11)? != mask {
                return None;
            }
            let species = name(&names, &d, t + 11)?;
            if !g
                .assets
                .species_id(&species)?
                .eq_ignore_ascii_case(&species)
            {
                return None;
            }
            t += 19;
            let text = read_text(&d, &mut t)?;
            let steps = word(&d, t)? as usize;
            t += 4;
            i += 8;
            // Zero-valued category A is omitted. In the other eight groups
            // the category byte follows the repeated request ID.
            let header: &[u8] = if category == 0 {
                &[128, 11, 2]
            } else {
                &[0, 11]
            };
            if raw.get(i..i + header.len())? != header {
                return None;
            }
            i += header.len();
            if name(&pool, &raw, i)? != id {
                return None;
            }
            i += 8;
            if category != 0 {
                if *raw.get(i)? != category {
                    return None;
                }
                i += 1;
            }
            if name(&pool, &raw, i)? != species {
                return None;
            }
            let stacks = word(&raw, i + 8)?;
            if !(2..=3).contains(&stacks) {
                return None;
            }
            i += 12;
            let mut rewards = vec![];
            let mut labels = vec![];
            for _ in 0..stacks {
                if raw.get(i..i + 2)? != [0, 5] {
                    return None;
                }
                let item = name(&pool, &raw, i + 2)?;
                let quantity = word(&raw, i + 10)?;
                if quantity == 0 || !item.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    return None;
                }
                labels.push(format!("({item},{quantity})"));
                rewards.push((item, quantity));
                i += 14;
            }
            if text != format!("({})", labels.join(", "))
                || !(1..=2).contains(&steps)
                || word(&raw, i)? as usize != steps
            {
                return None;
            }
            i += 4;
            group.push(Request {
                id,
                species,
                rewards,
                steps,
            });
        }
        groups.push(group);
    }
    (t + 4 == d.len() && raw.get(i..)? == [0, 0, 0, 0, 193, 131, 42, 158]).then_some(groups)
}

// Validate the actual pin-to-node GUIDs. Presence in the name pool alone is
// insufficient: the initial talk only orders the quest, and the check runs
// on later talks. The first area serializes its dialogue nodes differently.
fn flow_links(names: &[String], d: &[u8], quest: &str, first: bool) -> bool {
    if d.len() != 1002 {
        return false;
    }
    let field = |i, expected: &str| name(names, d, i).as_deref() == Some(expected);
    let (success, fail, order) = if first {
        (462, 380, 502)
    } else {
        (378, 460, 418)
    };
    field(530, quest)
        && field(620, quest)
        && field(286, "PalRequest_NoRequest")
        && field(success - 12, "PalRequest_RequestSatified")
        && field(order - 12, "PalRequest_Request")
        && [
            (656, 550, "NotOrdered"),
            (690, 148, "Ordered"),
            (724, 298, "Completed"),
            (206, success, "Continue_Success"),
            (240, fail, "Continue_Failed"),
            (574, order, "Out"),
        ]
        .iter()
        .all(|&(pin, node, label)| {
            field(pin, label)
                && d[pin + 8..pin + 10] == [0, 5]
                && d[node..node + 16] != [0; 16]
                && d[pin + 10..pin + 26] == d[node..node + 16]
        })
}

pub(super) fn areas(g: &Game) -> Result<Vec<Area>> {
    let groups =
        requests(g).context("パルの提示条件と報酬を照合できません　DT_PalDisplayNPCData")?;
    let root = "/Game/Pal/Blueprint/FlowGraph/NPCTalkFlow";
    let (keys, _) = g
        .assets
        .quest_package(&format!("{root}/CustomNode/FNBP_CheckPalDisplay"))?;
    ensure!(
        [
            "TryGetSpawnedOtomo",
            "GetTribeIDNameFromCharacterID",
            "PalDisplayNPCDataTableProgress",
            "RequestPalDisplayReward_ToServer",
            "GetValidPalDisplayIndex"
        ]
        .iter()
        .all(|k| keys.iter().any(|s| s == k)),
        "提示対象と受領履歴を照合できません"
    );
    let (keys, _) = g.assets.quest_package(
        "/Game/Pal/Blueprint/Quest/SubQuest/Block/BP_SubQuestBlock_PalDisplayBase",
    )?;
    ensure!(
        [
            "PalDisplayNPCDataTableProgress",
            "IsComplete",
            "GetCurrentDisplayRequestData",
            "CallUpdateBlockDelegate_ForBP"
        ]
        .iter()
        .all(|k| keys.iter().any(|s| s == k)),
        "依頼の自動進行を照合できません"
    );
    let mut quests = quest_keys(g)?;
    let mut ids = HashSet::new();
    let mut areas = vec![];
    for (region, requests) in groups.into_iter().enumerate() {
        let letter = (b'A' + region as u8) as char;
        let quest_id = format!("Sub_PalDisplay_{letter}_01");
        let index = quests
            .iter()
            .position(|q| q.id == quest_id)
            .context("提示依頼がありません")?;
        let quest = quests.swap_remove(index);
        let class = format!(
            "/Game/Pal/Blueprint/Quest/SubQuest/Block/BP_SubQuestBlock_PalDisplay_{letter}_01"
        );
        ensure!(
            quest.classes == [vec![class.clone()]]
                && quest.blocks.len() == 1
                && quest.blocks[0].len() == 1
                && quest.successors.is_empty()
                && quest.prerequisite.is_none()
                && !quest.npc.protected,
            "提示依頼の目標が異なります"
        );
        let (names, block) = g.assets.quest_package(&class)?;
        let marker = b"BPTYPE_Normal\0";
        let start = block
            .windows(marker.len())
            .position(|b| b == marker)
            .context("目標の形式が不明です")?
            + marker.len();
        let expected = if region == 0 {
            vec![10, 3, 0, 3]
        } else {
            vec![1, 2, 8, 3, region as u8 * 5, 0, 3]
        };
        ensure!(
            block[start..].starts_with(&expected)
                && names.contains(&format!("Sub_PalDisp{letter}")),
            "目標の地域が一致しません"
        );
        let (names, data) = g
            .assets
            .quest_package(&format!("{root}/Graph/FABP_CommonPalDisplay_{letter}_01"))?;
        ensure!(
            flow_links(&names, &data, &quest_id, region == 0)
                && [
                    "FNBP_OrderQuest_C",
                    "FNBP_QuestBranch_C",
                    "FNBP_CheckPalDisplay_C",
                ]
                .iter()
                .all(|k| names.iter().any(|s| s == k)),
            "依頼人の会話を照合できません"
        );
        let flow = flow_id(&data, 1).context("依頼人の会話IDが不明です")?;
        ensure!(ids.insert(flow.clone()), "提示依頼の会話IDが重複しています");
        areas.push(Area {
            letter,
            quest,
            flow,
            requests,
        });
    }
    Ok(areas)
}
