//! Payment for a tower companion's last dialogue. This accepts only
//! positive static stacks in the receiving player's own bag.
use super::*;

pub(in crate::save) fn consume(
    w: &World,
    player: usize,
    g: &Game,
    id: &str,
    amount: u32,
    updates: &mut Updates,
) -> Result<()> {
    let d = w.setting_read(updates, Path::new(files::LEVEL))?;
    let inv = Inventory::read(w, player, updates, &d)?;
    let catalog = catalog::read(g)?;
    let item = catalog
        .get(&id.to_ascii_lowercase())
        .context("本体に依頼品がありません")?;
    ensure!(
        amount > 0
            && item.class == Class::Stack
            && item.enabled(Mode::Cheat)
            && !item.egg
            && matches!(item.category, 5 | 6 | 8),
        "納品に対応していないアイテムです　{id}"
    );
    let bag = inv.bags.get("bag").context("納品元のバッグがありません")?;
    let mut changes = Changes::new();
    let mut total = 0u32;
    let mut left = amount;
    for index in 0..bag.cap {
        let Some(s) = bag
            .slots
            .get(&index)
            .filter(|s| s.id.eq_ignore_ascii_case(id))
        else {
            continue;
        };
        ensure!(
            s.dynamic == ZERO
                && (1..=item.limit()).contains(&s.count)
                && inv.valid(&d, bag.target.kind, s, item),
            "{} の数量・収納形式が不正です",
            item.label
        );
        total = total
            .checked_add(s.count)
            .context("納品元の数量が不正です")?;
        let take = s.count.min(left);
        if take == 0 {
            continue;
        }
        left -= take;
        changes.insert(format!("bag/{index}/count"), (s.count - take).to_string());
    }
    ensure!(left == 0, "{} が {left} 個不足しています", item.label);
    ensure!(
        id != "QuestItem_Zoe_1" || total == 1,
        "専用の納品物が重複しています"
    );
    let (after, checks) = inv.edit(&d, &catalog, Mode::Cheat, &changes)?;
    drop(d);
    verify_and_write(w, player, updates, inv, after, checks, &catalog)
}
