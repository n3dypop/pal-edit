//! First completion of the World Tree Dragon encounter. Its reward is a
//! blueprint and a dynamic egg, not a captured Pal or a plain stack item.
use super::{
    World,
    edit::Patches,
    gvas, inventory,
    player::{
        npc::DRAGON,
        quests::egg_journal,
        tables::{Quest, Rules},
    },
    roster::Profile,
    settings::{Changes, Control, Setting, Updates},
};
use crate::gate::{Game, Mode};
use anyhow::{Context, Result, ensure};
use std::path::Path;

pub(super) const EGG: &str = "PalEgg_WorldTreeDragon_01";
pub(super) const BLUEPRINT: &str = "Blueprint_Furniture_PalEgg_WorldTreeDragon";
pub(super) const HATCHLING: &str = "BOSS_WorldTreeDragon_otomo";
const PACKAGE: &str = "/Game/Pal/Blueprint/Quest/SubQuest/BP_SubQuest_BossCapture_WorldTreeDragon";
const FLOW: &str =
    "/Game/Pal/Blueprint/Quest/WorldTreeDragon/Flow/FABP_Quest_BossCapture_WorldTreeDragon_090";
const CLAIM: &str = "claim";

pub(super) fn reserved(id: &str) -> bool {
    id.eq_ignore_ascii_case(BLUEPRINT) || id.eq_ignore_ascii_case(EGG)
}

fn definition(g: &Game) -> Result<Quest> {
    let q = Rules::load(g)?
        .quests
        .into_iter()
        .find(|v| v.id == DRAGON)
        .context("本体の対象依頼を照合できません")?;
    let (names, d) = g.assets.quest_package(PACKAGE)?;
    let id = |name: &str| -> Result<[u8; 8]> {
        let key = names
            .iter()
            .position(|v| v == name)
            .context("報酬の対象IDがありません")?;
        Ok((key as u64).to_le_bytes())
    };
    // This cooked reward omits XP and points. Require exactly one item
    // and one egg containing the companion variant at level one.
    let mut tail = id("QUEST_SUB_DESC_BossCapture_WorldTreeDragon")?.to_vec();
    tail.extend([2, 2, 1, 3, 0, 0, 0, 0, 1, 0, 0, 0, 0, 3]);
    tail.extend(id(BLUEPRINT)?);
    tail.extend([1, 0, 0, 0, 1, 0, 0, 0, 0, 5, 0, 3]);
    tail.extend(id(EGG)?);
    tail.extend([128, 21, 240, 3, 0, 3]);
    tail.extend(id(HATCHLING)?);
    tail.extend([
        1, 0, 0, 0, 1, 0, 0, 0, 255, 255, 255, 255, 1, 1, 0, 0, 0, 0, 193, 131, 42, 158,
    ]);
    ensure!(
        d.ends_with(&tail),
        "本体の報酬構成、数量またはタマゴの指定が異なります"
    );
    let (names, _) = g.assets.quest_package(FLOW)?;
    ensure!(
        [
            DRAGON,
            "Sub_BossRejoin_WorldTreeDragon",
            "QUEST_CHOICE_WANT_EGG",
            "FNBP_CompleteQuest_C"
        ]
        .iter()
        .all(|k| names.iter().any(|s| s == k)),
        "最終会話の報酬・再会の分岐を照合できません"
    );
    Ok(q)
}

fn player_path(w: &World, player: usize) -> Result<&Path> {
    w.files
        .as_ref()
        .context("ワールドがありません")?
        .players()
        .nth(player)
        .context("プレイヤーがいません")
}
fn journal(
    w: &World,
    player: usize,
    d: &[u8],
    q: &Quest,
    patch: Option<&mut Patches>,
) -> Result<bool> {
    let profile = Profile::read(d)?;
    let owner = w.profiles.get(player).context("プレイヤーがいません")?;
    ensure!(
        profile.user == owner.user && profile.instance == owner.instance,
        "報酬の受取人が一致しません"
    );
    let top = gvas::open(d, "/Script/Pal.PalWorldPlayerSaveGame")?;
    let save = top.get("SaveData", "StructProperty:PalWorldPlayerSaveData")?;
    let f = save.fields(d)?;
    if let Some(p) = patch {
        egg_journal(d, &f, q, Some(p))?;
        p.resize(save, p.delta)?;
        return Ok(true);
    }
    egg_journal(d, &f, q, None)
}

fn status(w: &World, player: usize, g: &Game, updates: &mut Updates, commit: bool) -> Result<bool> {
    let q = definition(g)?;
    let path = player_path(w, player)?;
    let d = w.setting_read(updates, path)?;
    if journal(w, player, &d, &q, None)? {
        ensure!(!commit, "受領済みです");
        return Ok(true);
    }
    let loaded = if commit { w.event_storage()? } else { None };
    let roster = loaded.as_ref().unwrap_or(w);
    ensure!(
        roster.stores().iter().all(|s| s.problem.is_none()),
        "保管データの一部を読み込めず、仲間用ゼロヴァースの重複を確認できません"
    );
    ensure!(
        !roster
            .pals
            .iter()
            .any(|p| p.id.eq_ignore_ascii_case(HATCHLING)),
        "このワールドに仲間用ゼロヴァースがいます。他のプレイヤーの個体も含めて重複受領を防いでいます"
    );
    let mut patch = Patches::default();
    journal(w, player, &d, &q, Some(&mut patch))?;
    let after = patch.finish(&d)?;
    ensure!(
        journal(w, player, &after, &q, None)?,
        "完了と会話を再確認できません"
    );
    inventory::egg_delivery(w, player, g, commit, updates)?;
    if commit {
        w.setting_write(updates, path, &after)?;
    }
    Ok(false)
}

pub(super) fn inspect(w: &World, player: usize, g: &Game, mode: Mode) -> Result<Vec<Setting>> {
    let (label, detail, control) = match status(w, player, g, &mut Updates::new(), false) {
        Ok(true) => (
            "1",
            "初回の依頼は完了済み。再会はゲーム内で進めてください".to_string(),
            Control::ReadOnly,
        ),
        Ok(false) if mode == Mode::Cheat => (
            "0",
            "受領時に最終会話と完了を記録し、バッグにタマゴと設計図を追加。タマゴの形式は通常のタマゴからの推定です。孵化はゲーム内で行ってください".to_string(),
            Control::Toggle,
        ),
        Ok(false) => (
            "受領可能",
            "8 回の会話を確認済み。ゲーム内で最後の会話に進めます。推定を含むタマゴの生成は Extended mode 専用です".to_string(),
            Control::ReadOnly,
        ),
        Err(err) => ("保護", format!("{err:#}"), Control::ReadOnly),
    };
    Ok(vec![Setting {
        category: None,
        key: CLAIM.into(),
        section: "NPC報酬".into(),
        name: "星の終わり　ゼロヴァースのタマゴと設計図".into(),
        detail: format!("{detail}　報酬ID={EGG}"),
        value: label.into(),
        control,
    }])
}

pub(super) fn apply(
    w: &World,
    player: usize,
    g: &Game,
    mode: Mode,
    changes: &Changes,
    updates: &mut Updates,
) -> Result<()> {
    ensure!(
        mode == Mode::Cheat && changes.len() == 1 && changes.get(CLAIM).is_some_and(|v| v == "1"),
        "タマゴの初回受領は Extended mode 専用です"
    );
    status(w, player, g, updates, true)?;
    Ok(())
}
