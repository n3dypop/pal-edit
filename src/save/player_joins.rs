//! Boss quests grant a unique NPC and a particular companion together.
//! Prepare the interaction without manufacturing the two actors. Returning
//! an existing pair is a separate inventory transaction, never a new claim.
use super::*;
use crate::save::{
    Location,
    transfer::{Operation, Order},
};
use tables::Pair;
#[path = "join_claim.rs"]
mod claim;

const SECTION: &str = "NPC加入";
const ZOE: &str = "Sub_Zoe03";
pub(super) const ZOE_RETURN: &str = "Sub_Zoe04";

pub(super) struct Plan {
    stages: Changes,
    pub blocked: HashSet<String>,
    pub no_space: HashSet<String>,
}

impl Plan {
    pub fn get(&self, id: &str) -> Option<&String> {
        self.stages.get(id)
    }
}

struct Members {
    people: Vec<usize>,
    pals: Vec<usize>,
}

impl Members {
    fn find(world: &World, player: usize, pair: &Pair) -> Self {
        let mut people = vec![];
        let mut pals = vec![];
        for (i, pal) in world.pals.iter().enumerate() {
            if pal.player.is_some_and(|p| p != player) {
                continue;
            }
            if pal.id.eq_ignore_ascii_case(&pair.npc)
                || pal
                    .npc
                    .as_ref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(&pair.npc))
            {
                people.push(i);
            }
            if pal.id.eq_ignore_ascii_case(&pair.companion) {
                pals.push(i);
            }
        }
        Self { people, pals }
    }

    fn unique(&self, world: &World, pair: &Pair) -> Result<[usize; 2]> {
        let ([person], [companion]) = (self.people.as_slice(), self.pals.as_slice()) else {
            anyhow::bail!("NPC と相棒が各 1 体必要です");
        };
        let human = &world.pals[*person];
        let pal = &world.pals[*companion];
        ensure!(
            human.id.eq_ignore_ascii_case(&pair.npc)
                && human
                    .npc
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(&pair.npc))
                && pal
                    .npc
                    .as_deref()
                    .is_none_or(|n| n.eq_ignore_ascii_case("None"))
                && human.instance != pal.instance,
            "固有NPCと相棒の個体情報を確認してください"
        );
        Ok([*person, *companion])
    }

    fn archived(&self, world: &World, pair: &Pair) -> Result<[usize; 2]> {
        let ids = self.unique(world, pair)?;
        for &i in &ids {
            let p = &world.pals[i];
            ensure!(
                matches!(p.location, Location::Dimension | Location::Global) && p.editable,
                "NPC と相棒が両方とも移動可能な保管個体である必要があります"
            );
        }
        ensure!(
            world.pals[ids[0]].location == world.pals[ids[1]].location,
            "異なる保管先の個体を自動で組み合わせることはできません"
        );
        Ok(ids)
    }
}

fn return_id(q: &Quest) -> Option<String> {
    match q.id.as_str() {
        ZOE | ZOE_RETURN => Some(ZOE_RETURN.into()),
        npc::DRAGON => None,
        _ => {
            let tag = q.id.strip_prefix("Sub_BossCapture_")?;
            let suffix = match tag {
                "Saya" => "SakurajimaBoss",
                "Auri" => "SorajimaBoss",
                _ => tag,
            };
            Some(format!("Sub_TowerBossRejoin_{suffix}"))
        }
    }
}

fn definitions<'a>(rules: &'a Rules, q: &'a Quest, repeat: &str) -> Result<&'a Pair> {
    let (first, boss) = if q.id == ZOE || q.id == ZOE_RETURN {
        (
            rules
                .quests
                .iter()
                .find(|t| t.id == ZOE)
                .context("ゾーイ初回依頼が不明です")?,
            "GrassBoss",
        )
    } else {
        (q, tower_link(&q.id).context("関連する塔が不明です")?.1)
    };
    let a = first.pair.as_ref().context("本体の加入報酬が未確認です")?;
    let b = rules
        .quests
        .iter()
        .find(|t| t.id == repeat)
        .and_then(|t| t.pair.as_ref())
        .context("本体の再加入報酬が未確認です")?;
    ensure!(
        a.npc == boss
            && a.npc == b.npc
            && a.companion == b.companion
            && a.experience.is_some()
            && b.experience.is_none(),
        "初回と再加入のペアが一致しません"
    );
    ensure!(
        q.npc.join.is_some() && !q.npc.protected && !q.blocks.is_empty(),
        "加入会話・出現条件を本体と照合できません"
    );
    if q.id != ZOE && q.id != ZOE_RETURN {
        ensure!(
            q.prerequisite == tower_link(&q.id),
            "塔の後続クエストを照合できません"
        );
    }
    Ok(a)
}

fn conversation(d: &[u8], f: &Fields, q: &Quest) -> Result<()> {
    let rec = f
        .get(
            "RecordData",
            "StructProperty:PalLoggedinPlayerSaveDataRecordData",
        )?
        .fields(d)?;
    let (count, mut r) = rec.get("NPCTalkCountMap", INTS)?.map(d)?;
    let mut seen = HashSet::new();
    for _ in 0..count {
        let id = r.string()?.to_ascii_uppercase();
        let n = i32::from_le_bytes(r.take(4)?.try_into()?);
        ensure!(
            seen.insert(id) && n >= 0,
            "会話履歴に重複または負の回数があります"
        );
    }
    r.done()?;
    if let Some(id) = q.npc.join.as_ref().and_then(|j| j.unique_flow.as_ref()) {
        ensure!(
            !seen.contains(id),
            "最終会話の記録がすでにあります。ゲーム内で状態を確認してください"
        );
    }
    Ok(())
}

struct Review<'a> {
    d: &'a [u8],
    f: &'a Fields,
    journal: &'a Journal<'a>,
    world: &'a World,
    player: usize,
    available: usize,
}

impl Review<'_> {
    fn requirements(
        &self,
        q: &Quest,
        repeat: &str,
        changes: &Changes,
        complete: bool,
    ) -> Result<()> {
        let journal = self.journal;
        let done = |id: &str| journal.done.keys.contains(&id.to_ascii_lowercase());
        let active = |id: &str| journal.active.contains_key(&id.to_ascii_lowercase());
        ensure!(
            journal.done.original.len() == journal.done.keys.len(),
            "完了記録が重複しています"
        );
        ensure!(
            !active(&q.id) || !complete,
            "完了・受注記録が重複しています"
        );
        if q.id == ZOE || q.id == ZOE_RETURN {
            tower_proof(self.d, self.f, q, "GrassBoss")?;
            for key in [
                "Main_RayneSyndicate",
                "Main_TalkGrassBoss",
                "Sub_Zoe01",
                "Sub_Zoe02",
                ZOE,
            ] {
                if key == q.id {
                    break;
                }
                ensure!(
                    done(key) && !active(key) && !changes.contains_key(&format!("completed/{key}")),
                    "先に「{}」をゲーム内で完了してください",
                    journal.title(key)
                );
            }
        } else {
            prerequisites(self.d, self.f, journal, q, changes)?;
        }
        if !complete {
            conversation(self.d, self.f, q)?;
            if let Some(a) = journal.active.get(&q.id.to_ascii_lowercase()) {
                ensure!(a.fits(q), "クエストの段階・目的を確認できません");
            }
        }
        let name = repeat
            .strip_prefix("Sub_TowerBossRejoin_")
            .unwrap_or("GrassBoss");
        for follow in [
            repeat.to_string(),
            format!("Sub_TowerBossAwaken_{name}"),
            format!("Sub_TowerBossRejoin_Awaken_{name}"),
            format!("{repeat}_Awaken"),
        ] {
            if follow != q.id {
                ensure!(
                    !active(&follow),
                    "関連する覚醒・再加入依頼「{}」が進行中です",
                    journal.title(&follow)
                );
                ensure!(
                    complete || !done(&follow),
                    "後続の「{}」がすでに完了しています",
                    journal.title(&follow)
                );
            }
        }
        ensure!(
            self.world.index.writable
                && self
                    .world
                    .stores()
                    .iter()
                    .filter(|s| s.player.is_none_or(|p| p == self.player))
                    .all(|s| s.problem.is_none()),
            "ボックス・保管先の個体を照合できません"
        );
        Ok(())
    }
}

impl Form<'_> {
    pub(super) fn joins(
        &mut self,
        d: &[u8],
        f: &Fields,
        journal: &Journal<'_>,
        world: &World,
        player: usize,
    ) -> Result<Plan> {
        let changing = self.changes.keys().any(|key| {
            let mut parts = key.split('/');
            matches!(parts.next(), Some("join" | "stage" | "active"))
                && parts.next().is_some_and(|id| {
                    id == ZOE_RETURN || id.starts_with("Sub_BossCapture_") && id != npc::DRAGON
                })
        });
        let loaded = if changing {
            world.event_storage()?
        } else {
            None
        };
        let world = loaded.as_ref().unwrap_or(world);
        let available = world
            .all_targets(player)
            .into_iter()
            .find(|t| t.location == Location::Box)
            .map_or(0, |t| t.free.len());
        let review = Review {
            d,
            f,
            journal,
            world,
            player,
            available,
        };
        let mut plan = Plan {
            stages: Changes::new(),
            blocked: HashSet::new(),
            no_space: HashSet::new(),
        };
        let mut reserved = 0;
        for q in &self.rules.quests {
            if q.id.starts_with("Sub_TowerBossRejoin_")
                && !q.id.contains("Awaken")
                && journal.active.contains_key(&q.id.to_ascii_lowercase())
            {
                self.claim_row(&review, q)?;
            }
            let Some(repeat) = return_id(q) else { continue };
            let id = &q.id;
            let key = format!("join/{id}");
            let stage = format!("stage/{id}");
            let lower = id.to_ascii_lowercase();
            let done = journal.done.keys.contains(&lower);
            let active = journal.active.get(&lower);
            let last = q.blocks.len().saturating_sub(1);
            let from = active.map(|a| a.block);
            let mut detail = if done {
                "完了記録あり".to_owned()
            } else if let Some(i) = from.filter(|i| *i < q.blocks.len()) {
                format!(
                    "第{} / {}段階　{}",
                    i + 1,
                    q.blocks.len(),
                    q.blocks[i].join("・")
                )
            } else {
                format!(
                    "未受注　{}",
                    q.blocks.first().map(|b| b.join("・")).unwrap_or_default()
                )
            };
            let mut can_return = false;

            let mut ids = String::new();
            let mut title = q.title.clone();
            let mut qualified = definitions(self.rules, q, &repeat).and_then(|pair| {
                title.clone_from(&pair.label);
                ids = format!("　NPC ID={}　パル ID={}", pair.npc, pair.companion);

                let members = Members::find(world, player, pair);
                detail.push_str(&format!(
                    "　NPC {} 体・相棒 {} 体　ボックス空き {} 枠",
                    members.people.len(),
                    members.pals.len(),
                    review.available
                ));
                if let Some(xp) = q.pair.as_ref().and_then(|p| p.experience) {
                    detail.push_str(&format!("　基礎経験値 {xp}"));
                }
                if members.people.len() > 1 || members.pals.len() > 1 {
                    detail.push_str("　重複個体あり。自動選択はできません");
                }
                if done && members.people.is_empty() && members.pals.is_empty() && id != ZOE_RETURN
                {
                    detail.push_str("　NPC と相棒を未所持。再加入依頼をゲーム内で確認してください");
                }
                review.requirements(q, &repeat, self.changes, done)?;
                if done {
                    members.unique(world, pair)?;
                    detail.push_str("　加入ペア確認済み");
                    can_return = members.archived(world, pair).is_ok() && review.available >= 2;
                } else {
                    ensure!(
                        members.people.is_empty() && members.pals.is_empty(),
                        "NPC または相棒が既にいるため、重複加入を防いでいます"
                    );
                }
                Ok(())
            });
            if q.id == ZOE && qualified.is_ok() && !done && from != Some(last) {
                qualified = Err(anyhow::anyhow!(
                    "専用アイテムをゲーム内で入手し、納品段階まで進めてください"
                ));
            }
            if q.id == "Sub_BossCapture_Saya" && qualified.is_ok() && !done {
                detail.push_str("　分岐と納品はゲーム内で進めてください");
            }
            let final_now = from == Some(last);
            let direct = self.changes.get(&stage);
            let requested = self.changes.get(&key).is_some_and(|s| s == "1");
            let target = if requested {
                Some(last)
            } else {
                direct.and_then(|v| v.parse().ok()).or(from)
            };
            let editing = direct.is_some()
                || requested
                || self
                    .changes
                    .keys()
                    .any(|k| k.starts_with(&format!("active/{id}/")));
            if let Err(e) = &qualified {
                detail.push_str(&format!("　{e}"));
                plan.blocked.insert(id.clone());
                ensure!(!editing, "{}　{e}", q.title);
            } else if !done {
                if final_now {
                    ensure!(!editing, "加入会話の段階から巻き戻せません");
                    plan.blocked.insert(id.clone());
                    detail.push_str("　最終会話待ち。Extended mode では加入を確定できます");
                } else if active.is_some() && id != "Sub_BossCapture_Saya" {
                    let objective = q.blocks[last].join("・");
                    detail.push_str(&format!(
                        "　最終目的は「{objective}」。段階スキップと加入の確定は Extended mode 専用"
                    ));
                }
                if !final_now && active.is_some() {
                    if review.available < 2 {
                        plan.no_space.insert(id.clone());
                        detail.push_str("　加入会話へ進むにはボックスに 2 枠の空きが必要です");
                    }
                    if target == Some(last) {
                        reserved += 2;
                    }
                }
            }
            let can_skip = self.cheat()
                || active.is_some_and(|a| {
                    a.block + 1 == last && a.flags.iter().all(|(_, v, _)| *v == 1)
                });
            if !can_skip && active.is_some() && !final_now {
                detail.push_str(
                    "　Standard mode では現在の目的をすべて達成してから次の段階へ進めます",
                );
            }
            let ready = qualified.is_ok()
                && can_skip
                && review.available >= 2
                && !done
                && active.is_some()
                && !final_now
                && id != "Sub_BossCapture_Saya";
            if requested {
                ensure!(
                    ready && direct.is_none(),
                    "加入準備と段階指定を同時に行うことはできません"
                );
                plan.stages.insert(id.clone(), last.to_string());
            }
            if id == ZOE_RETURN {
                title.push_str("（再加入）");
            }
            let label = if ready {
                format!("{title} ・ 加入会話へ")
            } else {
                title.clone()
            };

            // The map reads the companion identifier from the metadata tail.
            detail.push_str(&ids);
            self.input(
                SECTION,
                &key,
                &label,
                &detail,
                u8::from(target == Some(last) && active.is_some()),
                if ready {
                    Control::Toggle
                } else {
                    Control::ReadOnly
                },
            )?;
            if active.is_some() && target == Some(last) {
                self.claim_row(&review, q)?;
            }
            if done && id != ZOE_RETURN {
                let action = "同じ保管先にあるNPC・相棒の各 1 体を空き 2 枠に移動。報酬・完了記録は変更しません。";
                self.input(
                    SECTION,
                    &format!("return/{id}"),
                    &format!("{title} ・ ボックスに戻す"),
                    &format!("{action}{detail}"),
                    0,
                    if can_return {
                        Control::Toggle
                    } else {
                        Control::ReadOnly
                    },
                )?;
            }
        }
        if changing {
            ensure!(
                reserved <= available,
                "加入会話に進める組数に対し、ボックスの空きが不足しています（必要 {reserved} 枠）"
            );
        }
        Ok(plan)
    }
}

impl World {
    /// Return a verified reward pair as a single move. No reward, quest bit
    /// or existing identity is created by this action.
    pub fn return_pair(
        &self,
        g: &Game,
        player: usize,
        mode: Mode,
        quest: &str,
    ) -> Result<(Self, Option<usize>)> {
        let key = format!("return/{quest}");
        let loaded = self.event_storage()?;
        let source = loaded.as_ref().unwrap_or(self);
        let form = crate::save::player::inspect(source, player, g)?;
        ensure!(
            form.iter()
                .any(|s| s.key == key && matches!(s.control, Control::Toggle)),
            "完了記録と保管中の固有NPC・相棒を照合できないか、ボックスが満杯です"
        );
        let rules = Rules::load(g)?;
        let pair = rules
            .quests
            .iter()
            .find(|q| q.id == quest)
            .and_then(|q| q.pair.as_ref())
            .context("加入ペアがありません")?;
        let selected = Members::find(source, player, pair)
            .archived(source, pair)?
            .to_vec();
        source.transfer(
            g,
            mode,
            &Default::default(),
            Order {
                player,
                selected,
                operation: Operation::Move,
                destination: Location::Box,
                first: 0,
            },
        )
    }
}
