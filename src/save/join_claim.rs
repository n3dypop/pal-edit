//! Atomic final dialogue, payment, completion, XP, and two new identities.
use super::*;
use crate::save::{inventory, quest_xp};

impl Review<'_> {
    fn claimable(&self, rules: &Rules, q: &Quest) -> Result<()> {
        let key = q.id.to_ascii_lowercase();
        let active = self
            .journal
            .active
            .get(&key)
            .context("加入依頼を受注していません")?;
        ensure!(
            !self.journal.done.keys.contains(&key),
            "加入報酬は受領済みです"
        );
        ensure!(
            active.fits(q)
                && active.block + 1 == q.blocks.len()
                && active.flags.len() == 1
                && q.successors.is_empty(),
            "最終会話に到達していないか、目標形式が未確認です"
        );
        let flow = q.npc.join.as_ref().context("加入会話を照合できません")?;
        ensure!(
            !q.npc.protected && (flow.delivery.is_some() || active.flags[0].1 == 0),
            "会話・納品が進行中のため保護しています"
        );
        let pair = q.pair.as_ref().context("本体の加入ペアを照合できません")?;
        let repeat = if pair.experience.is_some() {
            return_id(q).context("初回加入依頼を特定できません")?
        } else {
            q.id.clone()
        };
        let first = rules
            .quests
            .iter()
            .find(|v| {
                v.pair.as_ref().is_some_and(|p| p.experience.is_some())
                    && return_id(v).as_deref() == Some(&repeat)
            })
            .context("初回加入依頼がありません")?;
        let actual = definitions(rules, first, &repeat)?;
        ensure!(
            pair.npc == actual.npc && pair.companion == actual.companion,
            "加入報酬の組み合わせが不正です"
        );
        if q.id != first.id {
            let initial = first.id.to_ascii_lowercase();
            ensure!(
                self.journal.done.keys.contains(&initial)
                    && !self.journal.active.contains_key(&initial),
                "再加入には初回依頼の完了が必要です"
            );
            prerequisites(self.d, self.f, self.journal, first, &Changes::new())?;
        }
        if first.id == "Sub_BossCapture_Saya" {
            ensure!(
                !self
                    .journal
                    .active
                    .keys()
                    .any(|id| id.starts_with("hidden_towerbossbase_sakurajimaboss_")),
                "サヤの納品分岐がまだ進行中です"
            );
        }
        self.requirements(q, &repeat, &Changes::new(), false)?;
        let members = Members::find(self.world, self.player, pair);
        ensure!(
            members.people.is_empty() && members.pals.is_empty(),
            "NPC か相棒がすでに存在します"
        );
        ensure!(self.available >= 2, "加入先のボックスに空きが 2 枠必要です");
        Ok(())
    }
}

impl Form<'_> {
    pub(super) fn claim_row(&mut self, review: &Review<'_>, q: &Quest) -> Result<()> {
        let allowed = review.claimable(self.rules, q);
        let mut title = q.title.clone();
        let mut detail = String::from(
            "Extended mode 専用。NPC と相棒をLv.1 で生成し、会話と完了を記録。初期HP・個体値と会話回数は推定",
        );
        if let Err(reason) = &allowed {
            detail = format!("{reason}　{detail}");
        }
        if let Some((_, amount, name)) = q.npc.join.as_ref().and_then(|j| j.delivery.as_ref()) {
            detail.push_str(&format!("　納品 {name} {amount} 個（不足時は中止）"));
        }
        if let Some(pair) = &q.pair {
            title = pair.label.clone();
            if let Some(xp) = pair.experience {
                detail.push_str(&format!("　初回加入・基礎経験値 {xp}"));
            } else {
                title.push_str("（再加入）");
                detail.push_str("　再加入・基礎経験値なし");
            }
            detail.push_str(&format!(
                "　NPC ID={}　パル ID={}",
                pair.npc, pair.companion
            ));
        }
        self.input(
            SECTION,
            &format!("claim/{}", q.id),
            &format!("{title} ・ 加入を確定"),
            &detail,
            0,
            if allowed.is_ok() {
                Control::Toggle
            } else {
                Control::ReadOnly
            },
        )?;
        Ok(())
    }
}

fn pay(w: &World, player: usize, g: &Game, q: &Quest, updates: &mut Updates) -> Result<()> {
    let pair = q.pair.as_ref().context("本体の加入報酬がありません")?;
    let join = q.npc.join.as_ref().context("本体の加入会話が不明です")?;
    if let Some((item, count, _)) = &join.delivery {
        inventory::consume(w, player, g, item, *count, updates)?;
    }
    if let Some(xp) = pair.experience {
        quest_xp::grant(w, player, g, i64::from(xp), updates)?;
    }
    Ok(())
}

impl World {
    // The grant itself re-opens the player form. Run preflight only at
    // the public settings boundary to avoid recursive form generation.
    pub(in crate::save) fn check_join_reward(
        &self,
        player: usize,
        g: &Game,
        quest: &str,
    ) -> Result<()> {
        let quests = tables::quest_keys(g)?;
        let q = quests
            .iter()
            .find(|q| q.id == quest)
            .context("加入依頼がありません")?;
        pay(self, player, g, q, &mut Updates::new())
    }

    pub fn claim_pair(&self, g: &Game, player: usize, mode: Mode, quest: &str) -> Result<Self> {
        ensure!(
            mode == Mode::Cheat,
            "NPCの加入確定は Extended mode 専用です"
        );
        ensure!(
            self.copies.is_empty(),
            "複製を反映してから加入操作を行ってください"
        );
        let loaded = self.event_storage()?;
        let w = loaded.as_ref().unwrap_or(self);
        let rules = Rules::load(g)?;
        let q = rules
            .quests
            .iter()
            .find(|q| q.id == quest)
            .context("加入依頼がありません")?;
        let pair = q.pair.as_ref().context("本体の加入報酬がありません")?;
        let join = q.npc.join.as_ref().context("本体の加入会話が不明です")?;
        let owner = w.profiles.get(player).context("プレイヤーがいません")?;
        let path = w
            .files
            .as_ref()
            .context("ワールドがありません")?
            .players()
            .nth(player)
            .context("受取人がいません")?;
        let mut updates = Updates::new();
        let d = w.setting_read(&updates, path)?;
        let profile = Profile::read(&d)?;
        ensure!(
            profile.user == owner.user && profile.instance == owner.instance,
            "受取人が一致しません"
        );
        let top = gvas::open(&d, "/Script/Pal.PalWorldPlayerSaveGame")?;
        let save = top.get("SaveData", "StructProperty:PalWorldPlayerSaveData")?;
        let fields = save.fields(&d)?;
        let journal = Journal::read(&d, &fields)?.with_titles(&rules.quests);
        let available = w
            .targets(g, player)
            .into_iter()
            .find(|t| t.location == Location::Box)
            .map_or(0, |t| t.free.len());
        Review {
            d: &d,
            f: &fields,
            journal: &journal,
            world: w,
            player,
            available,
        }
        .claimable(&rules, q)?;
        let mut patch = Patches::default();
        let expected = dialogue(&d, &fields, &join.flow, Some(&mut patch))?;
        journal.complete(&d, &fields, &mut patch, &q.id)?;
        patch.resize(save, patch.delta)?;
        w.setting_write(&mut updates, path, &patch.finish(&d)?)?;
        pay(w, player, g, q, &mut updates)?;
        let paid = w.rebuild(updates, None)?;
        let next = paid.receive_pair(g, player, &pair.npc, &pair.companion)?;
        let d = next.setting_read(&Updates::new(), path)?;
        let f = gvas::open(&d, "/Script/Pal.PalWorldPlayerSaveGame")?
            .get("SaveData", "StructProperty:PalWorldPlayerSaveData")?
            .fields(&d)?;
        let check = Journal::read(&d, &f)?;
        let key = q.id.to_ascii_lowercase();
        ensure!(
            !check.active.contains_key(&key)
                && check.done.keys.contains(&key)
                && check.done.keys.len() == check.done.original.len()
                && dialogue(&d, &f, &join.flow, None)? == expected,
            "加入後の会話・受領記録が一致しません"
        );
        let ids = Members::find(&next, player, pair).unique(&next, pair)?;
        ensure!(
            ids.iter()
                .all(|&i| next.pals[i].location == Location::Box
                    && next.pals[i].player == Some(player)),
            "加入先のボックスを確認できません"
        );
        Ok(next)
    }
}
