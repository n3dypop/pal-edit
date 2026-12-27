//! Read the shop linked by the human's cooked class and talk flow. The
//! selected stock and random sale individuals are not present in a Pal row.
use super::{Assets, Table, reader::Reader};
use anyhow::{Result, ensure};
use std::collections::HashMap;

#[derive(Clone)]
pub struct Product {
    pub id: String,
    pub name: String,
    pub amount: u32,
    pub cost: Option<u32>,
}
#[derive(Clone)]
pub enum Kind {
    Items { currency: Option<String> },
    Pals { min_level: u32, max_level: u32 },
}
#[derive(Clone)]
pub struct Stock {
    pub table: String,
    pub kind: Kind,
    pub products: Vec<Product>,
}
struct Merchant {
    stock: Stock,
    unique: Option<String>,
}
pub(super) struct Catalog(HashMap<String, Merchant>);

fn plain<'a>(t: &'a Table, kind: &str) -> Result<(u32, Reader<'a>)> {
    t.require_type(kind)?;
    let mut r = Reader::new(&t.data[..t.data.len() - 4]);
    r.expect(&[0, 3, 251, 255, 255, 255, 0, 0, 0, 0])?;
    let count = r.u32()?;
    ensure!((1..=10000).contains(&count), "販売データの行数が不正です");
    Ok((count, r))
}

// Both class maps use a soft object path, with some rows omitted via a zero mask.
pub(super) fn paths(t: &Table, count: u32, mut r: Reader<'_>) -> Result<HashMap<String, String>> {
    let mut out = HashMap::new();
    for _ in 0..count {
        let id = r.name(&t.names)?.to_ascii_lowercase();
        if r.take(2)? == [128, 3] {
            r.expect(&[1])?;
            continue;
        }
        ensure!(t.data[r.pos - 2..r.pos] == [0, 3], "未対応のクラス形式です");
        let path = r.name(&t.names)?;
        let class = r.name(&t.names)?;
        ensure!(
            r.u32()? == 0
                && path.starts_with("/Game/")
                && path
                    .rsplit('/')
                    .next()
                    .is_some_and(|s| class == s || class == format!("{s}_C")),
            "販売クラスの参照が不正です"
        );
        ensure!(out.insert(id, path).is_none(), "販売クラスが重複しています");
    }
    t.check_end(&r)?;
    Ok(out)
}

fn item_shops(a: &Assets) -> Result<HashMap<String, Stock>> {
    let mut stock = HashMap::new();
    let t = Table::load(&a.pak, "DT_ItemShopSettingData")?;
    let (count, mut r) = t.rows()?;
    let mut currencies = HashMap::new();
    for _ in 0..count {
        let id = r.name(&t.names)?;
        r.expect(&[0, 3])?;
        let key = r.name(&t.names)?;
        ensure!(
            currencies.insert(id, a.item(&key).unwrap_or(key)).is_none(),
            "交換通貨が重複しています"
        );
    }
    t.check_end(&r)?;
    let t = Table::load(&a.pak, "DT_ItemShopCreateData")?;
    let (count, mut r) = t.rows()?;
    for _ in 0..count {
        let table = r.name(&t.names)?;
        let currency = currencies.get(&table).cloned();
        r.expect(&[0, 3])?;
        let n = r.u32()?;
        ensure!(n <= 512, "店舗の商品数が不正です");
        let mut products = Vec::new();
        let mut valid = true;
        for _ in 0..n {
            r.expect(&[128, 11])?;
            let mask = r.take(1)?[0];
            ensure!(matches!(mask, 4 | 16 | 20), "未対応の店舗商品です");
            let id = r.name(&t.names)?;
            r.take(1)?;
            let cost = if mask & 4 == 0 { Some(r.u32()?) } else { None };
            let amount = r.u32()?;
            if mask & 16 == 0 {
                r.u32()?;
            }
            if amount == 0 || (currency.is_some() && cost.is_none()) {
                a.pak.issue(format!("{table}　交換個数か価格が不正です"));
                valid = false;
            }
            products.push(Product {
                name: a.item(&id).unwrap_or_else(|| id.clone()),
                id,
                amount,
                cost,
            });
        }
        if !valid {
            continue;
        }
        let entry = Stock {
            table: table.clone(),
            kind: Kind::Items { currency },
            products,
        };
        ensure!(
            stock.insert(table, entry).is_none(),
            "商品表が重複しています"
        );
    }
    t.check_end(&r)?;
    let t = Table::load(&a.pak, "DT_ItemShopLotteryData")?;
    let (count, mut r) = t.rows()?;
    let mut pools = HashMap::new();
    for _ in 0..count {
        let id = r.name(&t.names)?;
        r.expect(&[0, 3])?;
        let n = r.u32()?;
        ensure!(n <= 512, "店舗の抽選数が不正です");
        for _ in 0..n {
            r.expect(&[0, 5])?;
            let target = r.name(&t.names)?;
            let weight = r.u32()?;
            // Only show a fixed assortment for an unambiguous lottery.
            if n == 1
                && weight > 0
                && let Some(value) = stock.get(&target)
            {
                ensure!(
                    pools.insert(id.clone(), value.clone()).is_none(),
                    "抽選表の名前が重複しています"
                );
            }
        }
    }
    t.check_end(&r)?;
    Ok(pools)
}

fn sale_levels(min: u32, max: u32, limit: f64) -> bool {
    min > 0 && min <= max && limit.is_finite() && limit.fract() == 0. && f64::from(max) <= limit
}

fn pal_shops(a: &Assets) -> Result<HashMap<String, Stock>> {
    let mut pools = HashMap::new();
    let limit = a.balance()?.number("CharacterMaxLevel");
    let t = Table::load(&a.pak, "DT_PalShopCreateData")?;
    let (count, mut r) = plain(&t, "PalPalShopCreateDataRow")?;
    for _ in 0..count {
        let table = r.name(&t.names)?;
        r.expect(&[0, 11])?;
        let (min, max, n) = (r.u32()?, r.u32()?, r.u32()?);
        ensure!(n <= 512, "パル抽選数が不正です");
        let mut products = Vec::new();
        for _ in 0..n {
            r.expect(&[0, 3])?;
            let id = r.name(&t.names)?;
            let name = a.character(&id, None).unwrap_or_else(|| id.clone());
            products.push(Product {
                id,
                name,
                amount: 1,
                cost: None,
            });
        }
        let (min_level, max_level) = (r.u32()?, r.u32()?);
        if min == 0 || min > max || max > n {
            a.pak.issue(format!("{table}　パル抽選数が不正です"));
            continue;
        }
        if !sale_levels(min_level, max_level, limit) {
            a.pak.issue(format!(
                "{table}　販売レベルが不正です　{min_level}〜{max_level} / {limit}"
            ));
            continue;
        }
        let entry = Stock {
            table: table.clone(),
            kind: Kind::Pals {
                min_level,
                max_level,
            },
            products,
        };
        ensure!(
            pools.insert(table, entry).is_none(),
            "販売パル表が重複しています"
        );
    }
    t.check_end(&r)?;
    Ok(pools)
}

fn linked(
    a: &Assets,
    path: &str,
    pals: bool,
    pools: &HashMap<String, Stock>,
) -> Result<Option<Stock>> {
    let Some(suffix) = path.strip_prefix("/Game/Pal/Blueprint/Character/NPC/") else {
        return Ok(None);
    };
    ensure!(
        suffix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_/".contains(&b)),
        "商人のクラス名が不正です"
    );
    let t = Table::package(
        &a.pak,
        &format!("Pal/Content/Pal/Blueprint/Character/NPC/{suffix}"),
    )?;
    let marker = b"BPTYPE_Normal\0";
    let Some(pos) = t.data.windows(marker.len()).position(|w| w == marker) else {
        return Ok(None);
    };
    let data = &t.data[pos + marker.len()..];
    let mut entry = None;
    // The class defaults can include a disabled item shop on a Pal dealer.
    // Match the serialized row name and the active flow's shop kind.
    for (i, tag) in data.windows(10).take(160).enumerate() {
        if tag[..2] != [0, 3] {
            continue;
        }
        let Ok(key) = Reader::new(&data[i + 2..]).name(&t.names) else {
            continue;
        };
        if let Some(s) = pools.get(&key)
            && matches!(s.kind, Kind::Pals { .. }) == pals
        {
            ensure!(
                entry.replace(s.clone()).is_none(),
                "販売先が複数あり特定できません"
            );
        }
    }
    Ok(entry)
}

fn load(a: &Assets) -> Result<Catalog> {
    let t = Table::load(&a.pak, "DT_PalBPClass")?;
    t.require_type("PalBPClassDataRow")?;
    let (count, r) = t.rows()?;
    let classes = paths(&t, count, r)?;
    let t = Table::load(&a.pak, "DT_NPCTalkFlow")?;
    let (count, r) = plain(&t, "PalNPCTalkFlowDataTable")?;
    let flows = paths(&t, count, r)?;
    let items = item_shops(a)
        .inspect_err(|e| a.pak.issue(format!("商品表: {e:#}")))
        .unwrap_or_default();
    let creatures = pal_shops(a)
        .inspect_err(|e| a.pak.issue(format!("販売パル表: {e:#}")))
        .unwrap_or_default();
    let mut results = HashMap::new();
    for (talk, path) in flows {
        let pals = match path.rsplit('/').next().unwrap_or("") {
            "FABP_CommonPalShop" | "FABP_DarkTrader" => true,
            "FABP_CommonCaravan"
            | "FABP_ArenaShop"
            | "FABP_CommonBountyTrader"
            | "FABP_CommonItemShop"
            | "FABP_CommonItemShop_WithoutSell" => false,
            _ => continue,
        };
        let unique = a.names.unique.get(&talk);
        let id = unique.map_or(&talk, |(id, _)| id);
        let Some(path) = a.names.human_classes.get(id).and_then(|k| classes.get(k)) else {
            continue;
        };
        let pools = if pals { &creatures } else { &items };
        if let Ok(Some(stock)) =
            linked(a, path, pals, pools).inspect_err(|e| a.pak.issue(format!("商人　{id}: {e:#}")))
        {
            let merchant = Merchant {
                stock,
                unique: unique.map(|_| talk.clone()),
            };
            ensure!(
                results.insert(id.clone(), merchant).is_none(),
                "商人の種類を特定できません"
            );
        }
    }
    Ok(Catalog(results))
}
impl Assets {
    /// Return only offers supported by a matching character class and dialogue.
    pub fn shop(&self, id: &str, npc: Option<&str>) -> Result<Option<&Stock>> {
        let catalog = self
            .shops
            .get_or_init(|| load(self).map_err(|e| format!("{e:#}")))
            .as_ref()
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let Some(merchant) = catalog.0.get(&id.to_ascii_lowercase()) else {
            return Ok(None);
        };
        if let Some(value) = npc.filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("None"))
            && !merchant
                .unique
                .as_deref()
                .unwrap_or(id)
                .eq_ignore_ascii_case(value)
        {
            return Ok(None);
        }
        Ok(Some(&merchant.stock))
    }

    /// Who sells from each stock table (lower-case table name → merchant
    /// names), for the guide to name a shop by its merchant, not its ID.
    pub fn shop_sellers(&self) -> HashMap<String, Vec<String>> {
        let mut out: HashMap<String, Vec<String>> = HashMap::new();
        let Ok(catalog) = self
            .shops
            .get_or_init(|| load(self).map_err(|e| format!("{e:#}")))
        else {
            return out;
        };
        for (id, m) in &catalog.0 {
            let name = self
                .character(id, m.unique.as_deref())
                .unwrap_or_else(|| id.clone());
            let list = out.entry(m.stock.table.to_ascii_lowercase()).or_default();
            if !list.contains(&name) {
                list.push(name);
            }
        }
        for list in out.values_mut() {
            list.sort();
        }
        out
    }
}

#[cfg(test)]
#[test]
fn shop_levels_follow_the_open_game() {
    assert!(sale_levels(1, 80, 80.));
    assert!(!sale_levels(1, 81, 80.));
    assert!(sale_levels(1, 81, 81.));
    assert!(!sale_levels(0, 1, 81.));
    assert!(!sale_levels(12, 11, 81.));
}
