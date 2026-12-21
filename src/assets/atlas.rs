//! The map artwork and its coordinate system belong to the same installed build.
use super::{Assets, Table, portraits, reader::Reader};
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use std::collections::HashMap;

const LOCATIONS: &str = "DT_PalQuestLocationData";
const DRAGON: &str =
    "/Game/Pal/Blueprint/Quest/WorldTreeDragon/Data/DT_BossCapture_WorldTreeDragon_Locations";
type Points = HashMap<String, [f64; 3]>;

pub(crate) struct Geography {
    locations: Points,
    dragon: Points,
}

fn rows(t: &Table) -> Result<(u32, Reader<'_>)> {
    let mut r = Reader::new(&t.data);
    r.expect(&[0, 3, 251, 255, 255, 255, 0, 0, 0, 0])?;
    let n = r.u32()?;
    ensure!(n <= 10000, "位置情報の件数が不正です");
    Ok((n, r))
}

fn vector(r: &mut Reader<'_>) -> Result<[f64; 3]> {
    let mut a = [0.; 3];
    for v in &mut a {
        *v = f64::from_bits(r.u64()?);
        ensure!(v.is_finite() && v.abs() <= 2_000_000., "座標が範囲外です");
    }
    Ok(a)
}

fn locations((names, data): (Vec<String>, Vec<u8>)) -> Result<Points> {
    let t = Table { names, data };
    ensure!(
        t.names
            .iter()
            .any(|v| v == "PalQuestFixedObjectiveLocationSettingData"),
        "目標地点の形式が不明です"
    );
    let (n, mut r) = rows(&t)?;
    let mut points = HashMap::new();
    for _ in 0..n {
        let key = r.name(&t.names)?.to_ascii_lowercase();
        let xyz = match r.take(2)? {
            [0, 5] => {
                let xyz = vector(&mut r)?;
                r.take(4)?;
                xyz
            }
            [128, 5] => {
                r.expect(&[2])?;
                vector(&mut r)?
            }
            _ => anyhow::bail!("目標地点の形式が不明です"),
        };
        ensure!(points.insert(key, xyz).is_none(), "目標IDが重複しています");
    }
    t.check_end(&r)?;
    Ok(points)
}

impl Geography {
    pub(crate) fn load(a: &Assets) -> Self {
        Self {
            locations: a.table(LOCATIONS).and_then(locations).unwrap_or_default(),
            dragon: a
                .quest_package(DRAGON)
                .and_then(locations)
                .unwrap_or_default(),
        }
    }

    /// Match an ordered array of cooked data-table handles in the block CDO.
    /// Never infer a destination from the block name or a sorted name pool.
    pub(crate) fn objectives(&self, a: &Assets, path: &str) -> Result<Vec<[f64; 3]>> {
        let (names, data) = a.quest_package(path)?;
        let main = names.iter().any(|s| s == LOCATIONS);
        let dragon = names.iter().any(|s| s == DRAGON);
        ensure!(main != dragon, "固定地点の表を特定できません");
        let points = if main { &self.locations } else { &self.dragon };
        let mark = b"BPTYPE_Normal\0";
        let start = data
            .windows(mark.len())
            .position(|w| w == mark)
            .context("目的定義がありません")?
            + mark.len();
        let body = &data[start..];
        let mut group = None;
        for (pos, w) in body.windows(6).enumerate() {
            if !(1..=64).contains(&w[0]) || w[1..] != [0, 0, 0, 0, 5] {
                continue;
            }
            let mut reader = Reader::new(&body[pos + 4..]);
            let entries = (0..w[0])
                .map(|_| -> Result<_> {
                    reader.expect(&[0, 5])?;
                    ensure!((reader.u32()? as i32) < 0, "位置テーブルの参照が不明です");
                    let id = reader.name(&names)?;
                    points
                        .get(&id.to_ascii_lowercase())
                        .copied()
                        .context("固定地点がありません")
                })
                .collect::<Result<Vec<_>>>();
            if let Ok(xyz) = entries {
                ensure!(
                    group.replace(xyz).is_none(),
                    "位置テーブルの参照が複数あります"
                );
            }
        }
        group.context("固定地点の参照を確認できません")
    }
}

pub(crate) struct Sheet {
    pub tree: bool,
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub path: String,
}

impl Assets {
    pub(crate) fn sheets(&self) -> Result<Vec<Sheet>> {
        let t = Table::load(&self.pak, "DT_WorldMapUIData")?;
        let (n, mut r) = rows(&t)?;
        ensure!(n == 2, "対応外の地図構成です");
        let mut sheets = Vec::new();
        for (key, mask, texture) in [
            ("MainMap", [0, 1], "T_WorldMap"),
            ("Tree", [64, 0], "T_TreeMap"),
        ] {
            ensure!(r.name(&t.names)? == key, "地図IDを確認できません");
            r.expect(&[128, 19])?;
            r.expect(&mask)?;
            for _ in 0..2 {
                ensure!(
                    f64::from_bits(r.u64()?) == 8192.,
                    "地図サイズを確認できません"
                );
            }
            r.take(32)?;
            let min = vector(&mut r)?;
            let max = vector(&mut r)?;
            ensure!(
                max[0] > min[0] && max[1] > min[1] && max[0] - min[0] == max[1] - min[1],
                "地図範囲が不正です"
            );
            r.expect(&[0, 0, 0, 0, 1, 0, 0, 0])?;
            r.name(&t.names)?;
            r.expect(&[128, 9, 12])?;
            let package = r.name(&t.names)?;
            ensure!(
                r.name(&t.names)? == texture
                    && package == format!("/Game/Pal/Texture/UI/Map/{texture}"),
                "地図の画像が一致しません"
            );
            r.expect(&[0; 4])?;
            r.take(if key == "MainMap" { 60 } else { 44 })?;
            sheets.push(Sheet {
                tree: key == "Tree",
                min,
                max,
                path: format!("Pal/Content/Pal/Texture/UI/Map/{texture}"),
            });
        }
        t.check_end(&r)?;
        Ok(sheets)
    }

    pub(crate) fn bosses(&self) -> Result<HashMap<String, Vec<[f64; 3]>>> {
        let mut result = HashMap::<_, Vec<_>>::new();
        for (key, _, xyz) in self.boss_rows()? {
            result.entry(key).or_default().push(xyz);
        }
        Ok(result)
    }

    /// The pal each boss spawner calls, by the spawner's defeat key.
    pub(crate) fn boss_species(&self) -> Result<HashMap<String, String>> {
        Ok(self
            .boss_rows()?
            .into_iter()
            .filter_map(|(key, species, _)| Some((key, species?)))
            .collect())
    }

    #[allow(clippy::type_complexity)]
    fn boss_rows(&self) -> Result<Vec<(String, Option<String>, [f64; 3])>> {
        let t = Table::load(&self.pak, "DT_BossSpawnerLoactionData")?;
        let (n, mut r) = rows(&t)?;
        let mut result = Vec::new();
        for _ in 0..n {
            r.name(&t.names)?;
            let creature = match r.take(2)? {
                [0, 9] => true,
                [128, 9] => {
                    r.expect(&[2])?;
                    false
                }
                _ => anyhow::bail!("ボス地点が未対応です"),
            };
            let key = r.name(&t.names)?.to_ascii_lowercase();
            let species = if creature {
                Some(r.name(&t.names)?)
            } else {
                None
            };
            let xyz = vector(&mut r)?;
            r.take(4)?;
            result.push((key, species, xyz));
        }
        t.check_end(&r)?;
        Ok(result)
    }

    pub(crate) fn icon_paths(&self, table: &str) -> Result<HashMap<String, String>> {
        portraits::icon_table(&self.pak, table)
    }
    /// A game texture as it is (a map sheet, a technology icon), kept with
    /// the other art after the first time.
    pub(crate) fn art(&self, path: &str) -> Result<RgbaImage> {
        let key = format!(
            "raw-{}",
            super::art_cache::file_key(&path.to_ascii_lowercase())
        );
        let mut error = None;
        let made = self
            .art
            .image(&key, || match portraits::texture(&self.pak, path) {
                Ok(raw) => Some(raw),
                Err(e) => {
                    error = Some(e);
                    None
                }
            });
        made.ok_or_else(|| error.unwrap_or_else(|| anyhow::anyhow!("画像がありません")))
    }
    /// A small UI texture, such as an item icon, prepared as the faces are
    /// and kept with the other art.
    /// A game texture as stored, before any processing, for checks.
    #[doc(hidden)]
    pub fn texture_for_qa(&self, path: &str) -> Result<RgbaImage> {
        portraits::texture(&self.pak, path).or_else(|e| {
            let (w, h, grey) = portraits::g8(&self.pak, path).map_err(|_| e)?;
            let pixels = grey.iter().flat_map(|&v| [v, v, v, 255]).collect();
            RgbaImage::from_raw(w, h, pixels).context("寸法が不正です")
        })
    }

    pub fn ui_art(&self, path: &str) -> Result<RgbaImage> {
        let key = format!(
            "ui-{}",
            super::art_cache::file_key(&path.to_ascii_lowercase())
        );
        let mut error = None;
        let made = self
            .art
            .image(&key, || match portraits::texture(&self.pak, path) {
                Ok(raw) => Some(super::icon_art::master_at(raw, 192)),
                Err(e) => {
                    error = Some(e);
                    None
                }
            });
        made.ok_or_else(|| error.unwrap_or_else(|| anyhow::anyhow!("画像がありません")))
    }
}
