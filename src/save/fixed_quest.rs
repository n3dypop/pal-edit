//! Verified final conversations, optional delivery, successor and fixed rewards.
//! Keep this separate from the editable stages and from repeatable NPC bonuses.
use super::*;
use crate::save::{inventory, quest_xp};
use sha2::{Digest, Sha256};

struct Report {
    id: &'static str,
    block: &'static str,
    stages: usize,
    graph: &'static str,
    fingerprint: &'static str,
    xp: i64,
    requires: &'static [&'static str],
    // Quests unlocked by a later NPC spawn, not automatic successors.
    later: &'static [&'static str],
}

const REPORTS: &[Report] = &[
    Report {
        id: "Sub_HowSurviveWorldTree",
        block: "BP_SubQuestBlock_HowSurviveWorldTree_Report",
        stages: 2,
        graph: "FABP_U_Female_WorldTreePeople01",
        fingerprint: "3b3ee6dc3c54316612488e7386f9281d1892f3c41c570b1113af8c1894748b30",
        xp: 106470,
        requires: &["Main_ReachWorldTree", "Main_TalkWorldTreeNPC"],
        later: &[],
    },
    Report {
        id: "Sub_LoneWolf02",
        block: "BP_SubQuestBlock_LoneWolf02_CheckWolf",
        stages: 3,
        graph: "FABP_AmaterasuWolf_Dark_Quest_Friend_2",
        fingerprint: "82e769dca1a42661799d8a11c4a2aa58e5fa9a25a25473e1ddf8d4379b7b4eee",
        xp: 35490,
        requires: &["Sub_LoneWolf01"],
        later: &["Sub_LoneWolf03"],
    },
    Report {
        id: "Sub_RookieExpeditionTeam02",
        block: "BP_SubQuestBlock_RookieExpeditionTeam02_Talk",
        stages: 3,
        graph: "FABP_U_SurveyGirl02",
        fingerprint: "889a78812a28b9204b100defe7bd957443202e8d993bfc58d9eb5d127ea18e11",
        xp: 5575,
        requires: &["Sub_RookieExpeditionTeam01"],
        later: &["Sub_RookieExpeditionTeam03", "Sub_RookieExpeditionTeam04"],
    },
    Report {
        id: "Sub_LoneWolf01",
        block: "BP_SubQuestBlock_LoneWolf01_CheckBag",
        stages: 3,
        graph: "FABP_LomeWolf1_Bag",
        fingerprint: "44caa46051480e4f635ca3c3706e9bea0a6e0e2cf286a61acd4a8a0d2646ed21",
        xp: 25350,
        requires: &[],
        later: &["Sub_LoneWolf02", "Sub_LoneWolf03"],
    },
    Report {
        id: "Sub_LoneWolf03",
        block: "BP_SubQuestBlock_LoneWolf03_Report",
        stages: 3,
        graph: "FABP_LomeWolf3_Police",
        fingerprint: "7d7f843a20781303736336428c24dec82c04e4d85fd467d6db0d72b8ef48bcb7",
        xp: 35490,
        requires: &["Sub_LoneWolf02"],
        later: &[],
    },
    Report {
        id: "Sub_RookieExpeditionTeam01",
        block: "BP_SubQuestBlock_RookieExpeditionTeam01_Talk",
        stages: 2,
        graph: "FABP_U_SurveyGirl01",
        fingerprint: "04d2605e276a1850b9b0ea597a91ae5988402acaad475e51aeac0f04f289965f",
        xp: 330,
        requires: &[],
        later: &[
            "Sub_RookieExpeditionTeam02",
            "Sub_RookieExpeditionTeam03",
            "Sub_RookieExpeditionTeam04",
        ],
    },
    Report {
        id: "Sub_RookieExpeditionTeam03",
        block: "BP_SubQuestBlock_RookieExpeditionTeam03_Medicine",
        stages: 1,
        graph: "FABP_U_SurveyGirl03",
        fingerprint: "304ce7c53a40e5f92aab3643f4f0454d1c80c628c60c284817b55e7a4c17c1d5",
        xp: 12170,
        requires: &["Sub_RookieExpeditionTeam02"],
        later: &["Sub_RookieExpeditionTeam04"],
    },
    Report {
        id: "Sub_StrongOldMan01",
        block: "BP_SubQuestBlock_StrongOldMan01_Return",
        stages: 4,
        graph: "FABP_Quest_StrongOldMan01",
        fingerprint: "5923687e0caf7fda2c856d3bc247534f6bd574c862b1954acc9376ac1a3928f9",
        xp: 330,
        requires: &[],
        later: &[
            "Sub_StrongOldMan02",
            "Sub_StrongOldMan03",
            "Sub_StrongOldMan04",
            "Sub_StrongOldMan05",
        ],
    },
    Report {
        id: "Sub_StrongOldMan02",
        block: "BP_SubQuestBlock_StrongOldMan02_Return",
        stages: 2,
        graph: "FABP_Quest_StrongOldMan02",
        fingerprint: "d88927463f2f6fa3a10d9e22fc5a7ce4fe26a91260987d5baac9bcbc3c38a057",
        xp: 17745,
        requires: &["Sub_StrongOldMan01"],
        later: &[
            "Sub_StrongOldMan03",
            "Sub_StrongOldMan04",
            "Sub_StrongOldMan05",
        ],
    },
    Report {
        id: "Sub_StrongOldMan03",
        block: "BP_SubQuestBlock_StrongOldMan03_Return",
        stages: 2,
        graph: "FABP_Quest_StrongOldMan03",
        fingerprint: "c4356ac969d1016a397bccd8a783859d5d38e3c55f706d7bf4040a57b1d58da6",
        xp: 48165,
        requires: &["Sub_StrongOldMan02"],
        later: &["Sub_StrongOldMan04", "Sub_StrongOldMan05"],
    },
    Report {
        id: "Sub_StrongOldMan05",
        block: "BP_SubQuestBlock_StrongOldMan05_Return",
        stages: 2,
        // The game has no graph of its own for the fifth request (no
        // FABP_Quest_StrongOldMan05 in the PAK); its report is the
        // second's conversation, checked by the same fingerprint.
        graph: "FABP_Quest_StrongOldMan02",
        fingerprint: "d88927463f2f6fa3a10d9e22fc5a7ce4fe26a91260987d5baac9bcbc3c38a057",
        xp: 65910,
        requires: &["Sub_StrongOldMan03", "Sub_StrongOldMan04"],
        later: &[],
    },
];

pub(super) fn requirements(id: &str) -> Option<&'static [&'static str]> {
    REPORTS.iter().find(|r| r.id == id).map(|r| r.requires)
}

const WOLF_FIRST: &str = "Sub_LoneWolf01";
const WOLF_NEXT: &str = "Sub_LoneWolf02";
const MEDICINE: &str = "Sub_RookieExpeditionTeam03";

fn fingerprint(names: &[String], data: &[u8]) -> String {
    let mut signature = Sha256::new();
    for name in names {
        signature.update(name.as_bytes());
        signature.update([0]);
    }
    signature.update(data);
    format!("{:x}", signature.finalize())
}
fn conversation(g: &Game, graph: &str, expected: &str) -> Result<String> {
    let (names, data) = g.assets.quest_package(&format!(
        "/Game/Pal/Blueprint/FlowGraph/NPCTalkFlow/Graph/{graph}"
    ))?;
    ensure!(
        fingerprint(&names, &data) == expected,
        "会話の分岐が確認済みの本体と異なります"
    );
    npc::flow_id(&data, 1).context("会話を確認できません")
}

// Positive identification by class, ordered rewards, and graph, even when
// the last objective is a single conversation rather than a delivery.
impl Report {
    fn items(&self) -> &'static [(&'static str, u32)] {
        match self.id {
            "Sub_StrongOldMan01" => &[("Rankup_1", 1), ("Medicines", 5)],
            "Sub_StrongOldMan02" => &[("Money", 80_000)],
            "Sub_StrongOldMan03" => &[("Money", 30_000), ("Elixir_attack_02", 1)],
            "Sub_StrongOldMan05" => &[
                ("AffectionFruit_01", 1),
                ("Fruit_attack_01", 3),
                ("Rankup_Arbitrary", 1),
            ],
            "Sub_LoneWolf03" => &[
                ("AffectionFruit_01", 1),
                ("Fruit__defense_01", 3),
                ("Rankup_Arbitrary", 1),
            ],
            _ => &[],
        }
    }
    fn flow(&self, g: &Game, q: &Quest) -> Result<String> {
        let class = format!("/Game/Pal/Blueprint/Quest/SubQuest/Block/{}", self.block);
        ensure!(
            q.fixed_xp == Some(self.xp)
                && q.pair.is_none()
                && q.fixed_items
                    .iter()
                    .map(|(id, n)| (id.as_str(), *n))
                    .eq(self.items().iter().copied())
                && if self.id == WOLF_FIRST {
                    q.successors.as_slice() == [WOLF_NEXT]
                } else {
                    q.successors.is_empty()
                }
                && q.blocks.len() == self.stages
                && q.classes
                    .last()
                    .is_some_and(|last| last.as_slice() == [class]),
            "最終目的・後続・報酬が確認済みの形式と異なります"
        );
        if self.id == MEDICINE {
            let (names, data) = g.assets.quest_package(&q.classes[0][0])?;
            ensure!(
                fingerprint(&names, &data)
                    == "c797ab6e750f053f2966267615e45037134617d08a98d81b7149f9e8f7b1cd3d",
                "猛撃の秘薬 1 個の納品条件が一致しません"
            );
        }
        conversation(g, self.graph, self.fingerprint)
    }

    fn history(&self, journal: &Journal<'_>) -> Result<()> {
        for id in self.requires {
            let name = id.to_ascii_lowercase();
            ensure!(
                journal.done.keys.contains(&name) && !journal.active.contains_key(&name),
                "「{}」の完了が必要です",
                journal.title(id)
            );
        }
        for id in self.later {
            let name = id.to_ascii_lowercase();
            ensure!(
                !journal.done.keys.contains(&name) && !journal.active.contains_key(&name),
                "後続の「{}」がすでに進んでいます",
                journal.title(id)
            );
        }
        Ok(())
    }

    fn ready(
        &self,
        g: &Game,
        q: &Quest,
        d: &[u8],
        f: &Fields,
        journal: &Journal<'_>,
    ) -> Result<String> {
        let key = self.id.to_ascii_lowercase();
        ensure!(
            journal.done.original.len() == journal.done.keys.len(),
            "完了記録が重複しています"
        );
        if journal.done.keys.contains(&key) {
            ensure!(
                !journal.active.contains_key(&key),
                "受注と完了の記録が重複しています"
            );
            anyhow::bail!("受取済みです");
        }
        let active = journal.active.get(&key).context("未受注です")?;
        ensure!(active.fits(q), "受注中の目的を確認できません");
        ensure!(
            active.block + 1 == self.stages,
            "最終報告の段階まで進めてください"
        );
        ensure!(
            matches!(active.flags.as_slice(), [(_, 0, _)]),
            "最終会話の未達成を確認できません"
        );
        prerequisites(d, f, journal, q, &Changes::new())?;
        if self.id == WOLF_FIRST {
            let child = tables::quest_keys(g)?
                .into_iter()
                .find(|q| q.id == WOLF_NEXT)
                .context("後続依頼の定義がありません")?;
            ensure!(
                !child.npc.protected
                    && child.npc.parent.as_deref() == Some(self.id)
                    && child.classes.len() == 3
                    && child.classes[0].as_slice()
                        == [
                            "/Game/Pal/Blueprint/Quest/SubQuest/Block/BP_SubQuestBlock_LoneWolf02_Investigate"
                        ],
                "後続の受注条件を確認できません"
            );
        }
        let flow = self.flow(g, q)?;
        ensure!(
            dialogue(d, f, &flow, None)? < i32::MAX,
            "会話回数が上限です"
        );
        Ok(flow)
    }
}

// Only offer new orders with a verified order conversation. The second
// wolf quest is automatic. Existing migration of a missing second row
// remains guarded by its already-completed parent.
pub(in crate::save::player) fn order_dialogue(g: &Game, q: &Quest) -> Result<Option<String>> {
    if !npc::side_quest(&q.id) || q.id == WOLF_NEXT {
        return Ok(None);
    }
    let Some(r) = REPORTS.iter().find(|r| r.id == q.id) else {
        return Ok(None);
    };
    let report = r.flow(g, q)?;
    if q.id == WOLF_FIRST {
        return conversation(
            g,
            "FABP_AmaterasuWolf_Dark_Quest_Friend_1",
            "4c908929727412244212d7b4c9b9b18866ff906b895294e8caba1b98fff9bdd1",
        )
        .map(Some);
    }
    Ok(Some(report))
}

pub(super) fn verify_history(q: &Quest, journal: &Journal<'_>) -> Result<()> {
    if let Some(r) = REPORTS.iter().find(|r| r.id == q.id) {
        r.history(journal)?;
    }
    Ok(())
}

fn player_path(w: &World, player: usize) -> Result<&Path> {
    w.files
        .as_ref()
        .context("ワールドがありません")?
        .players()
        .nth(player)
        .context("受取人がいません")
}

fn player_fields(w: &World, player: usize, d: &[u8]) -> Result<(Fields, Fields)> {
    let owner = w.profiles.get(player).context("プレイヤーがいません")?;
    let profile = Profile::read(d)?;
    ensure!(
        profile.user == owner.user
            && profile.instance == owner.instance
            && profile.party == owner.party,
        "受取人または手持ちが一致しません"
    );
    let top = gvas::open(d, "/Script/Pal.PalWorldPlayerSaveGame")?;
    ensure!(
        top.integer(d, "Version")? == 100,
        "プレイヤーデータの版が異なります"
    );
    let fields = top
        .get("SaveData", "StructProperty:PalWorldPlayerSaveData")?
        .fields(d)?;
    Ok((top, fields))
}

// Preflight only against disposable updates. Re-evaluate using the
// actual pending inventory and party when applying the transaction.
fn deliver(w: &World, player: usize, g: &Game, q: &Quest, plan: &mut Updates) -> Result<()> {
    if q.id == MEDICINE {
        inventory::consume(w, player, g, "Elixir_attack_01", 1, plan)?;
    }
    if !q.fixed_items.is_empty() {
        let exchanges = q
            .fixed_items
            .iter()
            .map(|(id, n)| inventory::Exchange {
                take: None,
                give: (id.clone(), *n),
                // Currency uses the display quest's allowed money stack.
                display: id == "Money",
            })
            .collect::<Vec<_>>();
        inventory::exchange(w, player, g, &exchanges, plan)?;
    }
    quest_xp::grant(w, player, g, q.fixed_xp.context("経験値が不明です")?, plan)?;
    Ok(())
}

pub(in crate::save) fn inspect(
    w: &World,
    player: usize,
    g: &Game,
    mode: Mode,
) -> Result<Vec<Setting>> {
    let d = w.setting_read(&Updates::new(), player_path(w, player)?)?;
    let (_, fields) = player_fields(w, player, &d)?;
    let quests = tables::quest_keys(g)?;
    let journal = Journal::read(&d, &fields)?.with_titles(&quests);
    let mut rows = Vec::new();
    for r in REPORTS {
        let q = quests.iter().find(|q| q.id == r.id);
        let done = journal.done.keys.contains(&r.id.to_ascii_lowercase());
        let ready = q.context("本体の依頼が見つかりません").and_then(|q| {
            r.ready(g, q, &d, &fields, &journal)?;
            if mode == Mode::Cheat && w.copies.is_empty() {
                deliver(w, player, g, q, &mut Updates::new())?;
            }
            Ok(())
        });
        let control = if ready.is_ok() && mode == Mode::Cheat && w.copies.is_empty() {
            Control::Toggle
        } else {
            Control::ReadOnly
        };
        let mut status = match ready {
            Err(e) => e.to_string(),
            Ok(_) if !w.copies.is_empty() => {
                "複製した個体を先に保存してから、報酬を受け取ってください".into()
            }
            Ok(_) if r.id == MEDICINE => {
                "バッグの猛撃の秘薬 1 個を納品し、経験値を受け取ります".into()
            }
            Ok(_) if r.id == WOLF_FIRST => "落ちた袋を確認し、追憶の彷徨を自動受注します".into(),
            Ok(_) => "報告して経験値を受け取ります".into(),
        };
        if let Some(quest) = q
            && !quest.fixed_items.is_empty()
            && !done
        {
            for (id, qty) in &quest.fixed_items {
                status.push_str(&format!(
                    "　{} {qty} 個",
                    g.assets.item(id).as_deref().unwrap_or(id)
                ));
            }
        }
        rows.push(Setting {
            category: None,
            key: format!("claim/{}", r.id),
            section: "クエスト報酬".into(),
            name: format!(
                "{} ・ 最終報告",
                q.map_or("未確認の依頼", |q| q.title.as_str())
            ),
            detail: format!(
                "{status}　基礎経験値 {} ・ Extended mode 専用",
                q.and_then(|q| q.fixed_xp)
                    .map_or_else(|| "不明".into(), |v| v.to_string())
            ),
            value: u8::from(done).to_string(),
            control,
        });
    }
    Ok(rows)
}

pub(in crate::save) fn apply(
    w: &World,
    player: usize,
    g: &Game,
    mode: Mode,
    changes: &Changes,
    updates: &mut Updates,
) -> Result<()> {
    ensure!(
        mode == Mode::Cheat && changes.len() == 1,
        "最終報告は Extended mode で 1 件ずつ実行してください"
    );
    ensure!(
        w.copies.is_empty(),
        "複製した個体を先に保存してから、報酬を受け取ってください"
    );
    let r = REPORTS
        .iter()
        .find(|r| {
            changes
                .get(&format!("claim/{}", r.id))
                .is_some_and(|v| v == "1")
        })
        .context("指定された報告は受け取れません")?;
    let quests = tables::quest_keys(g)?;
    let q = quests
        .iter()
        .find(|q| q.id == r.id)
        .context("本体の依頼が見つかりません")?;
    let path = player_path(w, player)?;
    let d = w.setting_read(updates, path)?;
    let (top, fields) = player_fields(w, player, &d)?;
    let journal = Journal::read(&d, &fields)?.with_titles(&quests);
    let flow = r.ready(g, q, &d, &fields, &journal)?;
    let mut journal = journal;
    let child = if q.id == WOLF_FIRST {
        let child = quests
            .iter()
            .find(|q| q.id == WOLF_NEXT)
            .context("後続の定義がありません")?;
        journal.added.extend(initial(child));
        journal.delta += 1;
        Some(child)
    } else {
        None
    };
    let counts = (
        journal.active.len() - 1 + usize::from(child.is_some()),
        journal.done.keys.len() + 1,
    );
    let mut patch = Patches::default();
    let expected = dialogue(&d, &fields, &flow, Some(&mut patch))?;
    journal.complete(&d, &fields, &mut patch, &q.id)?;
    patch.resize(
        top.get("SaveData", "StructProperty:PalWorldPlayerSaveData")?,
        patch.delta,
    )?;
    let mut plan = updates.clone();
    w.setting_write(&mut plan, path, &patch.finish(&d)?)?;
    deliver(w, player, g, q, &mut plan)?;
    let after = w.setting_read(&plan, path)?;
    let (_, fields) = player_fields(w, player, &after)?;
    let journal = Journal::read(&after, &fields)?.with_titles(&quests);
    let key = r.id.to_ascii_lowercase();
    ensure!(
        (journal.active.len(), journal.done.keys.len()) == counts
            && journal.done.keys.len() == journal.done.original.len()
            && !journal.active.contains_key(&key)
            && journal.done.keys.contains(&key)
            && dialogue(&after, &fields, &flow, None)? == expected,
        "報告後の完了記録または会話履歴が一致しません"
    );
    if let Some(child) = child {
        let id = child.id.to_ascii_lowercase();
        let row = journal
            .active
            .get(&id)
            .context("後続依頼を受注できません")?;
        ensure!(
            !journal.done.keys.contains(&id)
                && row.fits(child)
                && row.block == 0
                && row.flags.iter().all(|(_, v, _)| *v == 0),
            "後続依頼の初期状態が一致しません"
        );
        prerequisites(&after, &fields, &journal, child, &Changes::new())?;
    }
    *updates = plan;
    Ok(())
}
