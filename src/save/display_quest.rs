//! Each display area is a single, repeating objective. A separate progress
//! map drives its current species; advancing that map never advances BlockIndex.
use super::*;

pub(in crate::save) struct DisplayJournal<'a>(Journal<'a>);

pub(in crate::save) fn display_journal<'a>(d: &[u8], f: &'a Fields) -> Result<DisplayJournal<'a>> {
    let j = Journal::read(d, f)?;
    ensure!(
        j.done.original.len() == j.done.keys.len(),
        "完了した依頼が重複しています"
    );
    Ok(DisplayJournal(j))
}

impl<'a> DisplayJournal<'a> {
    pub(in crate::save) fn ordered(
        &self,
        q: &Quest,
        done: usize,
        total: usize,
        talks: i32,
    ) -> Result<bool> {
        let key = q.id.to_ascii_lowercase();
        let active = self.0.active.get(&key);
        let completed = self.0.done.keys.contains(&key);
        ensure!(
            completed == (done == total) && (!completed || active.is_none()),
            "依頼の完了と受領記録が一致しません"
        );
        if let Some(a) = active {
            ensure!(
                a.fits(q) && a.block == 0 && a.flags[0].1 == 0,
                "受注中の目標が確認できません"
            );
        } else if !completed {
            ensure!(
                done == 0 && talks == 0,
                "未受注の依頼に会話か受領の記録があります"
            );
            ensure!(self.0.inner.is_some(), "受注一覧の保存形式が未確認です");
        }
        let ordered = active.is_some() || completed;
        ensure!(
            !ordered || talks > done as i32,
            "会話の回数と提示の記録が一致しません"
        );
        Ok(ordered)
    }

    pub(in crate::save) fn order(&mut self, q: &Quest) {
        self.0.added.extend(initial(q));
        self.0.delta += 1;
    }

    pub(in crate::save) fn complete(&mut self, q: &'a Quest) {
        self.0.toggles.push((&q.id, true));
        self.0.delta -= 1;
    }

    // Remove all finished rows together, including when another area's quest
    // is started in the same operation. Resize each enclosing array only once.
    pub(in crate::save) fn write(self, d: &[u8], f: &Fields, p: &mut Patches) -> Result<isize> {
        let j = self.0;
        if j.toggles.is_empty() && j.added.is_empty() {
            return Ok(0);
        }
        let prior = p.delta;
        if !j.toggles.is_empty() {
            let mut r = j.inner.as_ref().context("受注一覧がありません")?.reader(d);
            let mut removed = 0;
            for _ in 0..j.count {
                let start = r.offset();
                let row = r.fields()?;
                let name = row.get("QuestName", "NameProperty")?.text(d)?;
                if j.toggles
                    .iter()
                    .any(|(id, _)| id.eq_ignore_ascii_case(&name))
                {
                    p.replace(start..r.offset(), Vec::new());
                    removed += 1;
                }
            }
            r.done()?;
            ensure!(removed == j.toggles.len(), "提示済みの依頼を完了できません");
        }
        j.write(d, f, p, prior)?;
        Ok(p.delta - prior)
    }
}
