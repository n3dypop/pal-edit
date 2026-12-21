//! Local tags and deletion guards. Keys follow an individual across moves.
//! Account IDs, character names and save paths never enter this file.
use crate::save::Pal;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const LIMIT: u64 = 8 * 1024 * 1024;
const MAX_TAGS: usize = 16;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Labels {
    pub protected: bool,
    pub tags: BTreeSet<String>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Book {
    pals: BTreeMap<String, Labels>,
}

pub enum Update<'a> {
    Add(&'a str),
    Remove(&'a str),
    Protect(bool),
}

fn path() -> Result<PathBuf> {
    let root = crate::home::dir().context("エディタのデータの保存先がありません")?;
    Ok(root.join("labels.json"))
}

fn valid_tag(t: &str) -> bool {
    !t.is_empty()
        && t.chars().count() <= 24
        && !t
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '#')
}

fn valid_key(k: &str) -> bool {
    k.len() == 32
        && k.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && k.bytes().any(|b| b != b'0')
}

impl Book {
    pub fn load() -> Result<Self> {
        Self::read(&path()?)
    }
    fn read(path: &Path) -> Result<Self> {
        let file = match fs::File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        ensure!(file.metadata()?.is_file(), "タグの保存先が不正です");
        let mut data = vec![];
        file.take(LIMIT + 1).read_to_end(&mut data)?;
        ensure!(data.len() as u64 <= LIMIT, "タグの保存上限を超えています");
        let value: Self =
            serde_json::from_slice(&data).context("削除保護とタグの設定を読めません")?;
        ensure!(
            value.pals.iter().all(|(k, v)| valid_key(k)
                && v.tags.len() <= MAX_TAGS
                && v.tags.iter().all(|s| valid_tag(s))),
            "タグの形式が不正です"
        );
        Ok(value)
    }

    pub fn labels(&self, pal: &Pal) -> Option<&Labels> {
        if self.pals.is_empty() {
            return None;
        }
        self.pals.get(&pal.selection_id())
    }

    pub fn check_delete<'a>(&self, targets: impl Iterator<Item = &'a Pal>) -> Result<()> {
        let disk = Self::load()?;
        ensure!(
            disk == *self,
            "保護設定が更新されました。「タグ・削除保護」を開き直してください"
        );
        let mut n = 0;
        for p in targets {
            ensure!(valid_key(&p.selection_id()), "個体IDを確認できません");
            n += usize::from(self.labels(p).is_some_and(|v| v.protected));
        }
        ensure!(
            n == 0,
            "削除保護中の個体が {n} 体含まれています。選択から外してください"
        );
        Ok(())
    }

    pub fn update<'a>(
        &mut self,
        pals: impl Iterator<Item = &'a Pal>,
        op: Update<'_>,
    ) -> Result<()> {
        let ids = pals.map(Pal::selection_id).collect::<BTreeSet<_>>();
        ensure!(
            !ids.is_empty() && ids.iter().all(|k| valid_key(k)),
            "個体を選択してください"
        );
        let mut next = self.clone();
        for id in ids {
            let item = next.pals.entry(id).or_default();
            match op {
                Update::Protect(on) => item.protected = on,
                Update::Add(text) => {
                    ensure!(!text.trim().is_empty(), "タグ名を入力してください");
                    for word in text.split_whitespace() {
                        let tag = word.strip_prefix('#').unwrap_or(word);
                        ensure!(
                            valid_tag(tag),
                            "各タグ名は記号 # を除き 1〜24 文字で指定してください"
                        );
                        item.tags.insert(tag.to_owned());
                    }
                    ensure!(
                        item.tags.len() <= MAX_TAGS,
                        "1 体に登録できるタグは 16 件までです"
                    );
                }
                Update::Remove(tag) => {
                    item.tags.remove(tag);
                }
            }
        }
        next.pals
            .retain(|_, item| item.protected || !item.tags.is_empty());
        ensure!(next != *self, "すでに同じ設定です");
        let bytes = serde_json::to_vec(&next)?;
        ensure!(bytes.len() as u64 <= LIMIT, "タグの保存上限を超えています");
        let path = path()?;
        let dir = path.parent().context("設定フォルダが不明です")?;
        fs::create_dir_all(dir)?;
        let lock = fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("labels.lock"))?;
        lock.try_lock()
            .context("別のウィンドウでタグを更新中です")?;
        ensure!(
            Self::read(&path)? == *self,
            "他の変更があります。「タグ・削除保護」を開き直してください"
        );
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist(&path)?;
        *self = next;
        Ok(())
    }
}
