//! Guild membership is separate from the character handles. On this save
//! revision the first GUID after the title is the last editor, not the master.
use super::*;
use crate::save::gvas::Reader;

pub(super) struct Member {
    pub user: Guid,
    pub name: String,
    pub name_span: Range<usize>,
    pub span: Range<usize>,
    pub role: u8,
}

pub(in crate::save) struct Guild {
    pub id: Guid,
    pub title: String,
    pub title_span: Range<usize>,
    pub level_offset: usize,
    pub raw: Tag,
    pub row: Range<usize>,
    pub handles: Range<usize>,
    pub camps: HashSet<Guid>,
    pub boxes: HashSet<Guid>,
    pub level: usize,
    pub markers: HashSet<Guid>,
    pub chest: HashSet<u8>,
    pub permissions: BTreeMap<u8, HashSet<u8>>,
    pub admin: Guid,
    pub admin_offset: usize,
    pub roster: Range<usize>,
    pub(super) members: Vec<Member>,
}

fn id(r: &mut Reader<'_>) -> Result<Guid> {
    let v: Guid = r.take(16)?.try_into()?;
    ensure!(v != ZERO, "ギルドの参照が空です");
    Ok(v)
}
fn ids(r: &mut Reader<'_>) -> Result<HashSet<Guid>> {
    let mut items = HashSet::new();
    for _ in 0..r.count(2048)? {
        ensure!(items.insert(id(r)?), "ギルドの拠点情報が重複しています");
    }
    Ok(items)
}
fn codes(r: &mut Reader<'_>, allowed: Range<u8>) -> Result<HashSet<u8>> {
    let n = r.count(allowed.len())?;
    let list = r.take(n)?.iter().copied().collect::<HashSet<_>>();
    ensure!(
        list.len() == n && list.iter().all(|k| allowed.contains(k)),
        "役職・権限の形式が異なります"
    );
    Ok(list)
}

impl Guild {
    fn read(d: &[u8], key: Guid, row: Range<usize>, raw: Tag) -> Result<Self> {
        let mut r = raw.raw(d)?;
        ensure!(id(&mut r)? == key, "ギルドIDが一致しません");
        r.string()?;
        let n = r.count(100_000)?;
        let start = r.offset();
        r.take(32 * n)?;
        let handles = start..r.offset();
        r.take(5)?;
        let camps = ids(&mut r)?;
        r.take(4)?;
        let level_offset = r.offset();
        let level = r.count(2048)?;
        let boxes = ids(&mut r)?;
        ensure!(
            camps.len() == boxes.len(),
            "拠点とパルボックスの数が一致しません"
        );
        let start = r.offset();
        let title = r.string()?;
        let title_span = start..r.offset();
        r.take(16)?; // LastGuildNameModifierPlayerUId is historical.
        let mut markers = HashSet::new();
        let mut pins = HashSet::new();
        for _ in 0..r.count(2048)? {
            ensure!(pins.insert(id(&mut r)?), "ギルドピンが重複しています");
            r.take(28)?;
            markers.insert(id(&mut r)?);
        }
        let chest = codes(&mut r, 2..5)?;
        ensure!(
            r.take(4)? == [0; 4],
            "ギルドの倉庫権限に未対応の記録があります"
        );
        let admin_offset = r.offset();
        let admin = id(&mut r)?;
        let count = r.count(2048)?;
        let start = r.offset();
        let mut members = Vec::new();
        let mut seen = HashSet::new();
        for _ in 0..count {
            let from = r.offset();
            let user = id(&mut r)?;
            r.take(8)?;
            let ns = r.offset();
            let name = r.string()?;
            let name_span = ns..r.offset();
            let role = r.take(1)?[0];
            ensure!(
                seen.insert(user) && (1..=4).contains(&role) && (user == admin) == (role == 1),
                "管理者とメンバー役職が一致しません"
            );
            members.push(Member {
                user,
                name,
                name_span,
                span: from..r.offset(),
                role,
            });
        }
        let roster = start..r.offset();
        ensure!(seen.contains(&admin), "管理者のメンバー記録がありません");
        let mut permissions = BTreeMap::new();
        for _ in 0..r.count(3)? {
            let role = r.take(1)?[0];
            let list = codes(&mut r, 0..8)?;
            ensure!(
                (2..=4).contains(&role) && permissions.insert(role, list).is_none(),
                "ギルドの役職が重複しています"
            );
        }
        ensure!(
            permissions.len() == 3 && r.take(4)? == [0; 4],
            "未対応のギルド権限です"
        );
        r.done()?;
        Ok(Self {
            id: key,
            title,
            title_span,
            level_offset,
            raw,
            row,
            handles,
            camps,
            boxes,
            level,
            markers,
            chest,
            permissions,
            admin,
            admin_offset,
            roster,
            members,
        })
    }
    pub(super) fn member(&self, uid: Guid) -> Result<&Member> {
        self.members
            .iter()
            .find(|m| m.user == uid)
            .context("ギルドのメンバー記録を確認できません")
    }
    pub fn can_store(&self, role: u8) -> bool {
        role == 1 || self.chest.contains(&role)
    }
    pub fn groups(d: &[u8], world: &Fields) -> Result<Vec<Self>> {
        let (n, mut r) = world.get("GroupSaveDataMap", MAP)?.map(d)?;
        let mut groups = Vec::new();
        let mut known = HashSet::new();
        let mut users = HashSet::new();
        for _ in 0..n {
            let start = r.offset();
            let key: Guid = r.take(16)?.try_into()?;
            let mut fields = r.fields()?;
            if fields
                .get("GroupType", "EnumProperty:EPalGroupType")?
                .text(d)?
                != "EPalGroupType::Guild"
            {
                continue;
            }
            ensure!(known.insert(key), "ギルドIDが重複しています");
            let raw = fields
                .map
                .remove("RawData")
                .context("ギルドデータがありません")?;
            let row = Self::read(d, key, start..r.offset(), raw)?;
            ensure!(
                row.members.iter().all(|m| users.insert(m.user)),
                "複数のギルドに所属するプレイヤーがいます"
            );
            groups.push(row);
        }
        r.done()?;
        Ok(groups)
    }
}
