//! Local palette slots are BGRA8. Buildings store a copy of the selected
//! linear RGB color, opaque alpha and a separate applied flag, not a slot ID.
use super::*;
use std::{collections::BTreeMap, sync::Arc};

const SLOTS: usize = 15;
const LOCAL: &str = "LocalData.sav";
const PREFIX: &str = "palette/";
type Color = [u8; 4];
type Coating = [u8; 20];

pub(super) struct Palette {
    offset: usize,
    colors: [Color; SLOTS],
}

fn parse_local(data: &[u8]) -> Result<Palette> {
    let fields = gvas::open(data, "/Script/Pal.PalLocalWorldSaveGame")?
        .get("SaveData", "StructProperty:PalLocalSaveData")?
        .fields(data)?
        .get(
            "Local_MapObjectPaintPalette",
            "StructProperty:PalMapObjectObjectPaintPalette",
        )?
        .fields(data)?;
    let (count, mut r) = fields
        .get("CustomColors", "ArrayProperty:StructProperty")?
        .reader(data)
        .struct_array("CustomColors", "StructProperty:Color")?;
    ensure!(count == SLOTS, "パレットの枠数が一致しません");
    let offset = r.offset();
    let colors: [Color; SLOTS] = r.take(count * 4)?.as_chunks::<4>().0.try_into()?;
    r.done()?;
    ensure!(
        colors.iter().all(|c| c[3] == 255),
        "未対応の透明度を含むパレットです"
    );
    Ok(Palette { offset, colors })
}

fn hex([b, g, r, _]: Color) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}
fn color(value: &str) -> Result<Color> {
    let rgb = value.strip_prefix('#').unwrap_or(value);
    ensure!(
        rgb.len() == 6 && rgb.bytes().all(|b| b.is_ascii_hexdigit()),
        "色は #RRGGBB 形式で入力してください"
    );
    let mut c = u32::from_str_radix(rgb, 16)?.to_le_bytes();
    c[3] = 255;
    Ok(c)
}

fn linear(v: u8) -> f32 {
    let x = f32::from(v) / 255.;
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}
fn coating(color: Option<Color>) -> Coating {
    let mut bytes = [0; 20];
    let [b, g, r, _] = color.unwrap_or([255; 4]);
    for (dst, n) in bytes.as_chunks_mut::<4>().0.iter_mut().zip([r, g, b, 255]) {
        dst.copy_from_slice(&linear(n).to_le_bytes());
    }
    bytes[16] = u8::from(color.is_some());
    bytes
}

pub(super) fn palette(w: &World, player: usize, updates: &Updates) -> Option<Palette> {
    if !w.is_host(player) || !w.files.as_ref()?.contains(Path::new(LOCAL)) {
        return None;
    }
    parse_local(&w.setting_read(updates, Path::new(LOCAL)).ok()?).ok()
}

impl Palette {
    pub(super) fn slots(&self) -> Vec<Setting> {
        self.colors
            .iter()
            .enumerate()
            .map(|(i, &c)| Setting {
                category: None,
                section: "建築色".into(),
                key: format!("{PREFIX}{}", i + 1),
                name: format!("パレット {:02}", i + 1),
                detail: "#RRGGBB で指定。既に塗装した建築物の色は維持されます。".into(),
                value: hex(c),
                control: Control::Text(7),
            })
            .collect()
    }
    fn choices(&self) -> Vec<(String, String)> {
        let mut rows = vec![("clear".into(), "塗装を解除".into())];
        rows.extend(
            self.colors
                .iter()
                .enumerate()
                .filter(|(i, c)| !self.colors[..*i].contains(c))
                .map(|(i, &c)| {
                    let indices = self
                        .colors
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| **v == c)
                        .map(|(j, _)| format!("{:02}", j + 1))
                        .collect::<Vec<_>>()
                        .join("・");
                    ((i + 1).to_string(), format!("色 {indices}　{}", hex(c)))
                }),
        );
        rows
    }
    fn get(&self, key: &str) -> Result<Coating> {
        if key == "clear" {
            return Ok(coating(None));
        }
        let i = key
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .context("新しい建築色を選択してください")?;
        Ok(coating(Some(
            *self.colors.get(i).context("パレットの枠が不正です")?,
        )))
    }
}

pub(super) fn split(
    w: &World,
    player: usize,
    updates: &mut Updates,
    changes: &Changes,
) -> Result<Changes> {
    let (local, level): (Changes, Changes) = changes
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .partition(|(k, _)| k.starts_with(PREFIX));
    if local.is_empty() {
        return Ok(level);
    }
    let path = Path::new(LOCAL);
    let mut data = w.setting_read(updates, path)?;
    let mut palette =
        palette(w, player, updates).context("ホストの建築パレットを確認できません")?;
    let mut n = 0;
    for (i, slot) in palette.slots().iter().enumerate() {
        if let Some(v) = local.get(&slot.key) {
            slot.check(v)?;
            let c = color(v)?;
            let at = palette.offset + i * 4;
            data[at..at + 4].copy_from_slice(&c);
            palette.colors[i] = c;
            n += 1;
        }
    }
    ensure!(
        n == local.len() && parse_local(&data)?.colors == palette.colors,
        "パレットの再検査に失敗しました"
    );
    w.setting_write(updates, path, &data)?;
    Ok(level)
}

pub(super) struct Group {
    label: String,
    offsets: Vec<usize>,
}
#[derive(Default)]
pub(super) struct Groups(BTreeMap<(usize, String), Group>);
impl Groups {
    pub(super) fn observe(
        &mut self,
        d: &[u8],
        model: &Fields,
        name: &str,
        label: &str,
        camp: usize,
    ) -> Result<()> {
        let Some(paint) = model.optional("Paint", "StructProperty:PalMapObjectPaintSaveData")?
        else {
            return Ok(());
        };
        let f = paint.fields(d)?;
        let tag = f.get("RawData", RAW)?;
        if tag.body.len() != 28 {
            return Ok(());
        }
        let at = tag.body.start + 4;
        let b = tag.raw(d)?.take(24)?;
        if b[17..] != [0; 7]
            || b[16] > 1
            || real(b, 12) != 1.0
            || !(0..3).all(|i| (0.0..=1.0).contains(&real(b, i * 4)))
            || (b[16] == 0 && b[..20] != coating(None))
        {
            return Ok(());
        }
        self.0
            .entry((camp, name.to_owned()))
            .or_insert_with(|| Group {
                label: label.to_owned(),
                offsets: vec![],
            })
            .offsets
            .push(at);
        Ok(())
    }
    pub(super) fn push(self, d: &[u8], palette: &Palette, out: &mut Vec<Entry>) {
        let options = Arc::new(palette.choices());
        for ((camp, name), group) in self.0 {
            let first = group.offsets[0];
            let first = &d[first..first + 20];
            let same = group.offsets.iter().all(|&at| &d[at..at + 20] == first);
            let selected = options
                .iter()
                .find(|(id, _)| same && palette.get(id).is_ok_and(|v| v == first));
            let (value, choices) = match selected {
                Some((id, _)) => (id.clone(), options.clone()),
                None => {
                    let mut list = options.as_ref().clone();
                    list.insert(
                        0,
                        (
                            "keep".into(),
                            if same { "現在の色" } else { "複数の色" }.into(),
                        ),
                    );
                    ("keep".into(), Arc::new(list))
                }
            };
            let n = group.offsets.len();
            let painted = group.offsets.iter().filter(|&&at| d[at + 16] == 1).count();
            out.push(Entry{
                setting:Setting{ category: None,section:"一括塗装".into(),key:format!("coat/{camp}/{name}"),name:format!("拠点{camp} {}　{n} 件",group.label),
                    detail:format!("{name}　塗装済み {painted}/{n}。対象すべてを変更。建築色を同時編集すると変更後のパレットを使用。"),
                    value,control:Control::Choice(choices)},
                field:Field::Paint(Box::new(group)),
            });
        }
    }
}
impl Group {
    pub(super) fn apply(&self, d: &mut [u8], palette: &Palette, key: &str) -> Result<()> {
        let c = palette.get(key)?;
        for &at in &self.offsets {
            d[at..at + 20].copy_from_slice(&c)
        }
        Ok(())
    }
    pub(super) fn check(&self, d: &[u8], palette: &Palette, key: &str) -> Result<()> {
        let c = palette.get(key)?;
        ensure!(
            self.offsets.iter().all(|&at| d[at..at + 20] == c),
            "建築物の塗装結果が一致しません"
        );
        Ok(())
    }
}
