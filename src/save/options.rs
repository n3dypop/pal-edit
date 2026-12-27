//! Account-independent UI and input preferences. Keep online/identity
//! entries opaque and byte-identical. UserOption uses plain GVAS.
use super::{
    World,
    edit::{Patches, text_value},
    files::OPTIONS,
    gvas,
    settings::{Changes, Control, Setting, Updates},
};
use crate::gate::{Game, Mode};
use anyhow::{Context, Result, ensure};
use std::{collections::HashSet, path::Path};

// Only explicit UI overrides are stored. Never make up an action name or
// infer a default binding from another player's file.
fn bindings(
    d: &[u8],
    data: &gvas::Fields,
    changes: &Changes,
    mode: Mode,
    fields: &mut Vec<Setting>,
    batch: &mut Patches,
) -> Result<()> {
    let Some(group) = data.optional("KeyConfigSettings", "StructProperty:PalKeyConfigSettings")?
    else {
        return Ok(());
    };
    let keys = group.fields(d)?;
    let Some(map) = keys.optional(
        "MouseAndKeyboardUIInputMappings",
        "MapProperty:NameProperty:StructProperty",
    )?
    else {
        return Ok(());
    };
    let (n, mut reader) = map.map(d)?;
    ensure!(n <= 512, "UIのキー割り当て数が上限を超えています");
    let choices: std::sync::Arc<Vec<(String, String)>> = std::sync::Arc::new(
        ('A'..='Z')
            .map(|c| c.to_string())
            .chain((1..=12).map(|k| format!("F{k}")))
            .map(|v| (v.clone(), v))
            .collect(),
    );
    let mut ids = HashSet::new();
    let mut used = HashSet::new();
    let mut duplicates = HashSet::new();
    let mut edited = HashSet::new();
    let mut record = |key: &str| {
        let key = key.to_ascii_lowercase();
        if !used.insert(key.clone()) {
            duplicates.insert(key);
        }
    };
    let start = batch.delta;
    for _ in 0..n {
        let id = reader.string()?;
        ensure!(
            ids.insert(id.to_ascii_lowercase()),
            "UIのキー割り当てが重複しています"
        );
        let entry = reader.fields()?;
        let tag = entry.get("KeyName", "NameProperty")?;
        let value = tag.text(d)?;
        let supported = id
            .strip_prefix("Legacy_DT_UIInputAction_")
            .filter(|suffix| {
                !suffix.is_empty()
                    && suffix
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            });
        let Some(action) = supported else {
            record(&value);
            continue;
        };
        let key = format!("ui-key/{action}");
        let label = match action {
            "OpenTechnologyMenu" => "テクノロジーを開く",
            _ => action,
        };
        let control = if mode == Mode::Cheat
            && entry.map.len() == 1
            && choices.iter().any(|(k, _)| k == &value)
        {
            Control::Choice(choices.clone())
        } else {
            Control::ReadOnly
        };
        let field = Setting { category: None,
            section: "共通設定".into(),
            key: key.clone(),
            name: format!("キー割り当て　{label}"),
            detail:
                "全ワールド共通。保存済みのUIキーのみ。Extended mode 専用。既定キーとの競合はゲーム内で確認してください。"
                    .into(),
            value,
            control,
        };
        let new = changes.get(&key).unwrap_or(&field.value);
        record(new);
        if *new != field.value {
            field.check(new)?;
            let bytes = text_value(new);
            batch.resize(tag, bytes.len() as isize - tag.body.len() as isize)?;
            batch.replace(tag.body.clone(), bytes);
            edited.insert(new.to_ascii_lowercase());
        }
        fields.push(field);
    }
    reader.done()?;
    ensure!(
        edited.is_disjoint(&duplicates),
        "保存されているUIキーが競合します"
    );
    if !duplicates.is_empty() {
        let mut keys = duplicates
            .into_iter()
            .map(|k| k.to_ascii_uppercase())
            .collect::<Vec<_>>();
        keys.sort();
        fields.push(Setting {
            category: None,
            section: "共通設定".into(),
            key: "binding_conflicts".into(),
            name: "使用中のキーの重複".into(),
            detail: "全ワールド共通。ゲーム内で割り当てを確認してください。".into(),
            value: keys.join("・"),
            control: Control::ReadOnly,
        });
    }
    let delta = batch.delta - start;
    batch.resize(map, delta)?;
    batch.resize(group, delta)?;
    Ok(())
}

fn values(d: &[u8], changes: &Changes, mode: Mode) -> Result<(Vec<Setting>, Vec<u8>)> {
    let root = gvas::open(d, "/Script/Pal.PalOptionSaveGame")?;
    let outer = root.get("OptionSaveData", "StructProperty:PalOptionSaveData")?;
    let data = outer.fields(d)?;
    let mut fields = vec![];
    let mut batch = Patches::default();
    for (section, ty, items) in [
        (
            "CommonSettings",
            "StructProperty:PalOptionCommonSettings",
            &[
                ("bEnableMotionBlur", "モーションブラー", 0, 1, 0),
                ("bEnableCameraShake", "カメラの揺れ", 0, 1, 0),
                ("FOV", "視野角の補正", 0, 30, 1),
                ("Brightness", "明るさ（100 で 1.0）", -100, 100, 100),
                (
                    "PalRideCameraLengthRate",
                    "騎乗カメラ距離（%）",
                    50,
                    200,
                    100,
                ),
                ("ScreenPercentage", "描画解像度（%）", 50, 100, -1),
            ][..],
        ),
        (
            "KeyboardSettings",
            "StructProperty:PalOptionKeyboardSettings",
            &[
                ("bIsDashHold", "ダッシュを長押し", 0, 1, 0),
                ("MouseSensitivity", "マウス感度（100 で 1.0）", 1, 1000, 100),
                (
                    "MouseAimSensitivity",
                    "照準感度（100 で 1.0）",
                    1,
                    1000,
                    100,
                ),
            ][..],
        ),
        (
            "VoiceChatSettings",
            "StructProperty:PalOptionVoiceChatSettings",
            &[(
                "bVoiceChatPushToTalk",
                "ボイスチャット・押して話す",
                0,
                1,
                0,
            )][..],
        ),
        (
            "UISettings",
            "StructProperty:PalOptionUISettings",
            &[
                ("ReticleColorIndex", "照準色の番号", 0, 3, -1),
                (
                    "bCompletedGlobapPalboxTutotial",
                    "グローバルパルボックスの説明を確認済み",
                    0,
                    1,
                    0,
                ),
            ][..],
        ),
    ] {
        let Some(group) = data.optional(section, ty)? else {
            continue;
        };
        let f = group.fields(d)?;
        for &(key, name, min, max, scale) in items {
            let Some(t) = f.optional(
                key,
                match scale {
                    0 => "BoolProperty",
                    -1 => "IntProperty",
                    _ => "FloatProperty",
                },
            )?
            else {
                continue;
            };
            let value = match scale {
                0 => i64::from(t.flag),
                -1 => i64::from(i32::from_le_bytes(t.value(d)?)),
                _ => {
                    let x = f32::from_le_bytes(t.value(d)?);
                    ensure!(x.is_finite(), "設定値が不正です");
                    (x * scale as f32).round() as i64
                }
            };
            let field = Setting {
                category: None,
                section: "共通設定".into(),
                key: key.into(),
                name: name.into(),
                detail: if key == "bVoiceChatPushToTalk" {
                    "全ワールド共通。オフにするとボタンを押さずに音声が送信される場合があります。"
                } else {
                    "全ワールド共通。接続履歴を含むため、ファイルを共有しないでください。"
                }
                .into(),
                value: value.to_string(),
                control: if scale == 0 {
                    Control::Toggle
                } else {
                    Control::Number { min, max, step: 1 }
                },
            };
            if let Some(v) = changes.get(key) {
                field.check(v)?;
                let n = v.parse::<i32>()?;
                match scale {
                    0 => {
                        let pos = t.size_offset + 8;
                        batch.replace(pos..pos + 1, vec![n as u8]);
                    }
                    -1 => batch.replace(t.body.clone(), n.to_le_bytes().to_vec()),
                    _ => batch.replace(
                        t.body.clone(),
                        (n as f32 / scale as f32).to_le_bytes().to_vec(),
                    ),
                }
            }
            fields.push(field);
        }
    }
    bindings(d, &data, changes, mode, &mut fields, &mut batch)?;
    batch.resize(outer, batch.delta)?;
    Ok((fields, batch.finish(d)?))
}

pub(super) fn inspect(w: &World, _: usize, _: &Game, mode: Mode) -> Result<Vec<Setting>> {
    let Some(files) = w.files.as_ref().filter(|f| f.has_options()) else {
        return Ok(vec![]);
    };
    Ok(values(&files.read(Path::new(OPTIONS))?, &Changes::new(), mode)?.0)
}
pub(super) fn apply(
    w: &World,
    _: usize,
    _: &Game,
    mode: Mode,
    changes: &Changes,
    updates: &mut Updates,
) -> Result<()> {
    let files = w
        .files
        .as_ref()
        .filter(|f| f.has_options())
        .context("共通設定がありません")?;
    let path = Path::new(OPTIONS);
    let (_, out) = values(&files.read(path)?, changes, mode)?;
    let check = values(&out, &Changes::new(), mode)?.0;
    for (k, v) in changes {
        ensure!(
            check.iter().any(|f| &f.key == k && &f.value == v),
            "共通設定が再読み込みできません"
        );
    }
    updates.insert(path.into(), out);
    Ok(())
}
