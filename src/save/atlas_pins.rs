//! Commands refer to the original one-based marker numbers. Deletion never
//! renumbers a later command in the same batch.
use anyhow::{Result, ensure};
use std::collections::BTreeSet;

/// Number of entries in the game's custom map marker icon array.
pub const KINDS: u8 = 16;
pub const FIELD: &str = "exploration/local/pins";
pub fn limit(g: &crate::gate::Game) -> Option<usize> {
    g.settings
        .get("worldmapUIMaxMarker")
        .filter(|v| (1.0..=10_000.).contains(v) && v.fract() == 0.)
        .map(|v| v as usize)
}
pub fn input_size(limit: usize) -> usize {
    limit.saturating_mul(40)
}
#[derive(Default)]
pub struct Pins {
    pub add: Vec<[i64; 3]>,
    pub remove: BTreeSet<usize>,
}

impl Pins {
    pub fn parse(value: &str, count: usize, limit: usize) -> Result<Self> {
        let mut result = Self::default();
        ensure!(
            count <= limit && value.len() <= input_size(limit),
            "ピンの件数または入力長が上限を超えています"
        );
        let mut seen = BTreeSet::new();
        for entry in value.split_whitespace() {
            if let Some(id) = entry.strip_prefix('-').filter(|v| !v.contains(',')) {
                let index = id
                    .parse::<usize>()
                    .map_err(|_| anyhow::anyhow!("削除するピン番号を確認してください"))?;
                ensure!(
                    (1..=count).contains(&index)
                        && result.remove.insert(index)
                        && id == index.to_string(),
                    "削除するピン番号が不正または重複しています"
                );
            } else {
                let mut parts = entry.split(',');
                let mut xyz = [0i64; 3];
                for n in &mut xyz {
                    let raw = parts.next().unwrap_or_default();
                    *n = raw.parse().map_err(|_| {
                        anyhow::anyhow!("ピンの座標または種類の表記を確認してください")
                    })?;
                    ensure!(
                        n.to_string() == raw,
                        "ピンの座標または種類の表記を確認してください"
                    );
                }
                let [x, y, kind] = xyz;
                ensure!(
                    parts.next().is_none()
                        && (0..i64::from(KINDS)).contains(&kind)
                        && [x, y].iter().all(|v| (-2_000_000..=2_000_000).contains(v)),
                    "ピンは X,Y,種類(0〜15) の順に入力してください"
                );
                ensure!(seen.insert([x, y]), "同じ位置にピンが重複しています");
                result.add.push(xyz);
            }
        }
        ensure!(
            count - result.remove.len() + result.add.len() <= limit,
            "個人ピンは最大 {limit} 件です"
        );
        Ok(result)
    }
}

#[test]
fn marker_capacity_counts_removals_before_insertions() {
    let text = (1..=300)
        .map(|i| format!("{i},0,1"))
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(Pins::parse(&text, 0, 300).unwrap().add.len(), 300);
    assert!(Pins::parse("1,1,1", 300, 300).is_err());
    assert!(Pins::parse("-2 1,1,1", 300, 300).is_ok());
    assert!(Pins::parse("1,1,1", 30, 31).is_ok());
}

#[test]
fn pin_types_match_the_picker() {
    for kind in -1..=i64::from(KINDS) {
        assert_eq!(
            Pins::parse(&format!("0,0,{kind}"), 0, 10).is_ok(),
            (0..i64::from(KINDS)).contains(&kind)
        );
    }
}
