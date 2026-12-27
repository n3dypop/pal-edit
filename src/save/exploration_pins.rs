use super::*;
use crate::save::{
    atlas::{
        Bounds,
        pins::{self, Pins},
    },
    edit::{tag_bytes, text_value},
};

const KEY: &str = "Local_CustomMarkerSaveData";
const ARRAY: &str = "ArrayProperty:StructProperty";
const ITEM: &str = "StructProperty:PalCustomMarkerSaveData";
const VECTOR: &str = "StructProperty:Vector";

impl Document<'_> {
    pub(super) fn pins(&mut self, f: &Fields) -> Result<()> {
        if !self.world.is_host(self.player) {
            return Ok(());
        }
        let d = self.data;
        let Some(limit) = pins::limit(self.game) else {
            self.add(
                MAP,
                "pins/unavailable",
                "個人ピンの追加・削除",
                "本体の個人ピン上限を確認できません",
                "",
                Control::ReadOnly,
            )?;
            return Ok(());
        };
        let list = f.optional(KEY, ARRAY)?;
        let mut rows = Vec::new();
        if let Some(list) = list {
            let (n, mut r) = list.reader(d).struct_array(KEY, ITEM)?;
            if n > limit {
                self.add(
                    MAP,
                    "pins/unavailable",
                    "個人ピンの追加・削除",
                    format!("個人ピンは最大 {limit} 件です"),
                    n,
                    Control::ReadOnly,
                )?;
                return Ok(());
            }
            for _ in 0..n {
                let offset = r.offset();
                let row = r.fields()?;
                if row
                    .map
                    .keys()
                    .any(|k| !matches!(k.as_str(), "IconType" | "IconLocation"))
                {
                    return Ok(());
                }
                let Some(loc) = row.optional("IconLocation", VECTOR)? else {
                    return Ok(());
                };
                let mut coords = [0f64; 3];
                for (v, raw) in coords
                    .iter_mut()
                    .zip(loc.value::<24>(d)?.as_chunks::<8>().0)
                {
                    *v = f64::from_le_bytes(*raw);
                }
                let kind = row
                    .optional("IconType", "IntProperty")?
                    .map(|t| t.value(d).map(i32::from_le_bytes))
                    .transpose()?
                    .unwrap_or(0);
                if !(0..i32::from(pins::KINDS)).contains(&kind)
                    || coords[2] != 0.
                    || !coords.iter().all(|v| v.is_finite())
                {
                    return Ok(());
                }
                rows.push((coords, &d[offset..r.offset()]));
            }
            r.done()?;
        }
        self.pins = Some(list.map_or_else(Vec::new, |tag| d[tag.body.clone()].to_vec()));
        let Some(value) = self.add(
            MAP,
            "pins",
            format!("個人ピンの追加・削除　{} / {limit}", rows.len()),
            "地上の地図で地点を指定。直接入力は X,Y,種類（0〜15）、削除は -番号。複数は空白区切り。",
            "",
            Control::Text(pins::input_size(limit)),
        )?
        else {
            return Ok(());
        };
        ensure!(
            !self.changes.keys().any(|k| k.starts_with("local/marker/")),
            "既存ピンの種類・座標の変更と追加・削除は別々に反映してください"
        );
        let batch = Pins::parse(&value, rows.len(), limit)?;
        ensure!(
            !batch.add.is_empty() || !batch.remove.is_empty(),
            "ピンの変更がありません"
        );
        let sheets = self.game.assets.sheets()?;
        let map = sheets
            .iter()
            .find(|b| !b.tree)
            .context("地上のマップ範囲が不明です")?;
        let bounds = Bounds {
            tree: false,
            min: map.min,
            max: map.max,
        };
        let mut data = Vec::new();
        let mut taken = HashSet::new();
        for (i, (coords, raw)) in rows.iter().enumerate() {
            ensure!(
                bounds.project(*coords).is_some(),
                "地上以外または範囲外のピンを含むため、追加・削除できません"
            );
            if batch.remove.contains(&(i + 1)) {
                continue;
            }
            data.extend_from_slice(raw);
            taken.insert([coords[0].round() as i64, coords[1].round() as i64]);
        }
        let count = rows.len() - batch.remove.len() + batch.add.len();
        for [x, y, kind] in batch.add {
            let xyz = [x as f64, y as f64, 0.];
            ensure!(
                bounds.project(xyz).is_some(),
                "ピンの追加は地上マップの範囲内に限ります"
            );
            ensure!(taken.insert([x, y]), "同じ位置に既存のピンがあります");
            let v = xyz
                .into_iter()
                .flat_map(f64::to_le_bytes)
                .collect::<Vec<_>>();
            data.extend(tag_bytes("IconLocation", VECTOR, &v));
            data.extend(tag_bytes(
                "IconType",
                "IntProperty",
                &(kind as i32).to_le_bytes(),
            ));
            data.extend(text_value("None"));
        }
        let mut body = Vec::new();
        if count > 0 {
            body.extend((count as u32).to_le_bytes());
            body.extend(tag_bytes(KEY, ITEM, &data));
        }
        ensure!(
            self.pins.as_ref() != Some(&body),
            "すでに同じ内容のピンです"
        );
        let tag = if count == 0 {
            Vec::new()
        } else {
            tag_bytes(KEY, ARRAY, &body)
        };
        let range = list.map_or(f.terminator..f.terminator, |t| t.start_offset..t.body.end);
        self.patch.replace(range, tag);
        self.pins = Some(body);
        Ok(())
    }
}
