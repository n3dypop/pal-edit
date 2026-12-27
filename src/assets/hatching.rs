//! Field eggs only. A species might be in several regional spawners, but
//! their relative weights say nothing about a particular saved individual.
use super::{Assets, BTreeMap, BTreeSet, Growth, Reader, Result, Table};
use anyhow::{Context, ensure};

const REGIONS: [(&str, u8); 8] = [
    ("Sakurajima", 1),
    ("desert", 1),
    ("glacier", 2),
    ("grass", 4),
    ("skyisland", 1),
    ("tenraku", 2),
    ("volcanic", 2),
    ("worldtree", 1),
];
const ELEMENTS: [&str; 9] = [
    "Normal",
    "Fire",
    "Water",
    "Leaf",
    "Electricity",
    "Ice",
    "Earth",
    "Dark",
    "Dragon",
];

/// Match the complete rank array, element/actor pairs and adjacent special
/// egg actors in the local game settings. Names must agree with item keys.
fn ranks(a: &Assets) -> Result<[u32; 5]> {
    let t = Table::package(&a.pak, "Pal/Content/Pal/Blueprint/System/BP_PalGameSetting")?;
    let mut found = None;
    for row in t
        .data
        .windows(5 * 14 + 4 + 8 + 9 * 18 + 20)
        .filter(|b| b.starts_with(&[5, 0, 0, 0, 0, 7]))
    {
        let Ok(steps) = decode(row, &t.names) else {
            continue;
        };
        ensure!(
            found.replace(steps).is_none(),
            "タマゴの設定が重複しています"
        );
    }
    found.context("タマゴの設定がありません")
}

fn decode(data: &[u8], names: &[String]) -> Result<[u32; 5]> {
    let mut r = Reader::new(data);
    r.expect(&[5, 0, 0, 0])?;
    let mut steps = [0; 5];
    let mut prev = 0;
    for level in &mut steps {
        r.expect(&[0, 7])?;
        *level = r.u32()?;
        ensure!(*level > prev && *level <= 99, "タマゴのレア度が不正です");
        prev = *level;
        for _ in 0..2 {
            let value = f32::from_bits(r.u32()?);
            ensure!(value.is_finite() && value > 0., "タマゴの倍率が不正です");
        }
    }
    r.expect(&[0, 0, 0, 0, 9, 0, 0, 0])?;
    for name in ELEMENTS {
        ensure!(
            r.name(names)? == format!("EPalElementType::{name}"),
            "タマゴの属性が不明です"
        );
        r.expect(&[0, 3])?;
        let expected = if name == "Normal" {
            "PalEgg".to_owned()
        } else {
            format!("PalEgg_{name}")
        };
        ensure!(
            r.name(names)? == expected,
            "タマゴの属性と表示が一致しません"
        );
    }
    for special in ["PalEgg_WorldTree", "PalEgg_MutationPal"] {
        r.expect(&[0, 3])?;
        ensure!(r.name(names)? == special, "特殊なタマゴの参照が不明です");
    }
    Ok(steps)
}

fn spawn(a: &Assets, region: &str, grade: u8) -> Result<BTreeSet<String>> {
    let path = format!(
        "Pal/Content/Pal/Blueprint/MapObject/Spawner/bp_palmapobjectspawner_palegg_{region}_grade_{grade:02}"
    );
    let t = Table::package(&a.pak, &path)?;
    t.require_type("Default__PalMapObjectSpawnerPalEgg")?;
    const START: &[u8] = b"BPTYPE_Normal\0";
    let offset = t
        .data
        .windows(START.len())
        .position(|v| v == START)
        .context("タマゴの抽選がありません")?
        + START.len();
    let mut r = Reader::new(&t.data[offset..]);
    let tree = region == "worldtree";
    let glacier = region == "glacier" && grade == 1;
    r.expect(if tree {
        &[6, 4, 1, 4, 1, 2, 65, 3]
    } else if glacier {
        &[6, 4, 132, 2, 65, 3, 1]
    } else {
        &[6, 4, 4, 2, 65, 3]
    })?;
    let count = r.u32()?;
    ensure!((1..=256).contains(&count), "タマゴの抽選数が不正です");
    let mut pool = BTreeSet::new();
    for _ in 0..count {
        r.expect(&[0, 5, 0, 3, 0, 3])?;
        let id = r.name(&t.names)?.to_ascii_lowercase();
        let weight = f32::from_bits(r.u32()?);
        ensure!(
            weight.is_finite() && weight >= 0.,
            "タマゴの抽選値が不正です"
        );
        if weight > 0. {
            pool.insert(id);
        }
    }
    r.expect(&180_f32.to_le_bytes())?;
    if tree {
        r.expect(&[1])?;
        ensure!((1..100).contains(&r.u32()?), "世界樹の抽選率が不明です");
    }
    if !glacier {
        r.expect(&180_f32.to_le_bytes())?;
    }
    r.expect(&[4, 0, 0, 0, 0, 0, 0, 0])?;
    Ok(pool)
}

pub(super) fn labels(
    a: &Assets,
    allowed: &BTreeSet<String>,
    growth: &BTreeMap<String, Growth>,
) -> Result<BTreeMap<String, String>> {
    let steps = ranks(a)?;
    let mut result = BTreeMap::new();
    for (region, grades) in REGIONS {
        for grade in 1..=grades {
            let Ok(pool) = spawn(a, region, grade).inspect_err(|e| {
                a.pak
                    .issue(format!("タマゴの抽選　{region} {grade}: {e:#}"))
            }) else {
                continue;
            };
            for id in pool {
                let Some(spec) = growth.get(&id) else {
                    continue;
                };
                if spec.rarity == 0 || !spec.capturable || !(1..=9).contains(&spec.elements[0]) {
                    continue;
                }
                let kind = ELEMENTS[usize::from(spec.elements[0] - 1)];
                let Some(rank) = steps.iter().position(|&s| spec.rarity <= s).map(|r| r + 1) else {
                    continue;
                };
                let item = |part: &str| {
                    let key = format!("PalEgg_{part}_{rank:02}");
                    allowed.contains(&key).then(|| a.item(&key)).flatten()
                };
                if let Some(mut name) = item(kind) {
                    if region == "worldtree"
                        && let Some(other) = item("WorldTree")
                    {
                        name.push('・');
                        name.push_str(&other);
                    }
                    result.insert(id, format!("拾ったタマゴの孵化候補　{name}"));
                }
            }
        }
    }
    Ok(result)
}
