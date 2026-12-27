//! Complete only the last, unopened WorldTreeDragon encounter. This uses
//! the ordinary quest reader and tower proof rather than patching save flags.
use super::*;

pub(in crate::save) fn egg_journal(
    d: &[u8],
    f: &Fields,
    q: &Quest,
    write: Option<&mut Patches>,
) -> Result<bool> {
    let journal = Journal::read(d, f)?;
    ensure!(
        q.id == npc::DRAGON
            && q.prerequisite == Some(("Main_DefeatWorldTreeDragon", "WorldTreeBoss"))
            && !q.npc.protected
            && q.npc.talks.len() == 9
            && q.blocks.len() == 9
            && q.blocks.iter().all(|b| b.len() == 1)
            && q.successors.is_empty(),
        "本体の依頼・前提・会話の定義が未確認です"
    );
    ensure!(
        journal.done.original.len() == journal.done.keys.len(),
        "完了したクエストが重複しています"
    );
    let key = q.id.to_ascii_lowercase();
    let current = journal.active.get(&key);
    let mut probe = Patches::default();
    if journal.done.keys.contains(&key) {
        ensure!(current.is_none(), "受注と完了が重複しています");
        npc::talk_count(d, f, q, 9, 9, &mut probe)?;
        ensure!(write.is_none(), "受領済みです");
        return Ok(true);
    }
    let active = current.context("「星の終わり」を受注していません")?;
    ensure!(active.fits(q), "依頼の段階または目的の形式が未確認です");
    let rejoin = "sub_bossrejoin_worldtreedragon";
    ensure!(
        !journal.active.contains_key(rejoin) && !journal.done.keys.contains(rejoin),
        "再会の依頼が既に記録されています"
    );
    prerequisites(d, f, &journal, q, &Changes::new())?;
    npc::talk_count(d, f, q, active.block, active.block, &mut probe)?;
    ensure!(
        active.block == 8,
        "会話 {}/9 が次の目標です。第 9 段階で受領できます",
        active.block + 1
    );
    ensure!(
        active.flags[0].1 == 0,
        "最終会話の処理が進んでいるため保護しています"
    );
    if let Some(p) = write {
        npc::talk_count(d, f, q, 8, 9, p)?;
        journal.complete(d, f, p, npc::DRAGON)?;
    }
    Ok(false)
}
