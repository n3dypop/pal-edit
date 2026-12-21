//! Portable offline WorldOption settings. No connection or identity fields.
use crate::{
    gate::SUPPORTED_GAME,
    save::settings::{Changes, Control, Setting},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
};

const PREFIX: &str = "exploration/options/";
const MAX_BYTES: u64 = 65536;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rules {
    version: u8,
    game: String,
    settings: Vec<(String, String)>,
}

// Only values exposed by the offline provider in the currently opened
// world can be named in a preset, in either mode.
fn catalog(fields: &[Setting]) -> BTreeMap<&str, &Setting> {
    fields
        .iter()
        .filter_map(|f| {
            let key = f.key.strip_prefix(PREFIX)?;
            (f.section == "ワールド"
                && !key.contains('/')
                && matches!(
                    f.control,
                    Control::Number { .. } | Control::Choice(_) | Control::Toggle
                ))
            .then_some((key, f))
        })
        .collect()
}
fn check(field: &Setting, value: &str) -> Result<()> {
    field.check(value)?;
    if matches!(field.control, Control::Number { .. }) {
        let v = value.parse::<i64>()?;
        ensure!(v.to_string() == value, "数値表記が不正です");
        if matches!(
            field.key.strip_prefix(PREFIX),
            Some("BaseCampWorkerMaxNum" | "BaseCampMaxNumInGuild")
        ) {
            ensure!(
                v >= field.value.parse::<i64>()?,
                "登録済みの拠点・作業枠を保護するため上限を下げられません"
            );
        }
    }
    Ok(())
}

pub fn save(path: &Path, fields: &[Setting], pending: &Changes) -> Result<usize> {
    let mut settings = vec![];
    for (key, f) in catalog(fields) {
        let value = pending.get(&f.key).unwrap_or(&f.value);
        if check(f, value).is_err() && !pending.contains_key(&f.key) {
            continue;
        }
        check(f, value)?;
        settings.push((key.to_owned(), value.clone()));
    }
    let n = settings.len();
    ensure!(n > 0, "書き出せるワールド設定がありません");
    let buf = serde_json::to_vec_pretty(&Rules {
        version: 1,
        game: SUPPORTED_GAME.to_string(),
        settings,
    })?;
    ensure!(buf.len() as u64 <= MAX_BYTES);
    crate::write_json(path, &buf)?;
    Ok(n)
}

pub fn plan(path: &Path, fields: &[Setting], pending: &Changes) -> Result<Changes> {
    let file = std::fs::File::open(path)?;
    ensure!(file.metadata()?.is_file(), "設定ファイルを選択してください");
    let mut buf = vec![];
    file.take(MAX_BYTES + 1).read_to_end(&mut buf)?;
    ensure!(buf.len() as u64 <= MAX_BYTES, "設定ファイルが大きすぎます");
    let rules: Rules = serde_json::from_slice(&buf).context("ワールド設定を読み込めません")?;
    ensure!(
        rules.version == 1 && rules.game == SUPPORTED_GAME,
        "ワールド設定の形式・対応ゲーム版を確認してください"
    );
    let known = catalog(fields);
    let mut seen = BTreeSet::new();
    let mut planned = Changes::new();
    for (id, value) in rules.settings {
        let field = known
            .get(id.as_str())
            .context("このワールドにない項目や対応外の項目があります")?;
        ensure!(seen.insert(id), "設定項目が重複しています");
        check(field, &value)?;
        if let Some(existing) = pending.get(&field.key) {
            ensure!(
                *existing == value,
                "変更予定の「{}」と競合しています",
                field.name
            );
        } else if value != field.value {
            planned.insert(field.key.clone(), value);
        }
    }
    // An empty plan is a finished check: the caller says so plainly.
    Ok(planned)
}
