//! Commands refer to the original one-based marker numbers. Deletion never
//! renumbers a later command in the same batch.
use anyhow::{Result, ensure};
use std::collections::BTreeSet;

pub const FIELD: &str = "exploration/local/pins";
pub const LIMIT: usize = 30; // worldmapUIMaxMarker in the supported revision.
#[derive(Default)]
pub struct Pins {
    pub add: Vec<[i64; 3]>,
    pub remove: BTreeSet<usize>,
}

impl Pins {
    pub fn parse(value: &str, count: usize) -> Result<Self> {
        let mut result = Self::default();
        ensure!(
            count <= LIMIT && value.len() <= 1400,
            "ピンの件数または入力長が上限を超えています"
        );
        let mut seen = BTreeSet::new();
        for entry in value.split_whitespace() {
            if let Some(id) = entry.strip_prefix('-').filter(|v| !v.contains(',')) {
                let index = id.parse::<usize>()?;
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
                    *n = raw.parse()?;
                    ensure!(
                        n.to_string() == raw,
                        "ピンの座標または種類の表記を確認してください"
                    );
                }
                let [x, y, kind] = xyz;
                ensure!(
                    parts.next().is_none()
                        && (0..=6).contains(&kind)
                        && [x, y].iter().all(|v| (-2_000_000..=2_000_000).contains(v)),
                    "ピンは X,Y,種類(0〜6) の順に入力してください"
                );
                ensure!(seen.insert([x, y]), "同じ位置にピンが重複しています");
                result.add.push(xyz);
            }
        }
        ensure!(
            count - result.remove.len() + result.add.len() <= LIMIT,
            "個人ピンは最大 {LIMIT} 件です"
        );
        Ok(result)
    }
}
