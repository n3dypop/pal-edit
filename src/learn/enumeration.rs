//! Unreal serializes some table enums as integers but stores their names in
//! saves. Read the static reflection records as data, without loading a DLL,
//! mapping executable pages, or running the game.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use super::{bytes, dword, word};
use anyhow::{Context, Result, ensure};

/// Read one reflected enum (including the trailing "::" in its prefix)
/// from the Windows installation containing the selected PAK.
pub fn enumeration(pak: &Path, prefix: &str) -> Result<BTreeMap<u16, String>> {
    let game = pak
        .ancestors()
        .nth(3)
        .context("本体 PAK の配置を確認してください")?;
    let binary = game.join("Binaries/Win64/Palworld-Win64-Shipping.exe");
    let mut file =
        File::open(&binary).with_context(|| format!("{} を読めません", binary.display()))?;
    let (base, data) = read_constants(&mut file)?;
    decode_enum(&data, base, prefix)
        .with_context(|| format!("本体の {prefix} 列挙値を確認できません"))
}

/// Only read the PE header and the (bounded) read-only data section.
fn read_constants(file: &mut File) -> Result<(u64, Vec<u8>)> {
    let mut dos = [0; 64];
    file.read_exact(&mut dos)?;
    ensure!(&dos[..2] == b"MZ", "本体のファイル形式が不正です");
    file.seek(SeekFrom::Start(dword(&dos, 60)?.into()))?;
    let mut pe = [0; 24];
    file.read_exact(&mut pe)?;
    let count = word(&pe, 6)?;
    let size = word(&pe, 20)?;
    ensure!(
        &pe[..4] == b"PE\0\0" && (1..=96).contains(&count) && size >= 32,
        "本体の PE ヘッダーが不正です"
    );
    let mut opt = vec![0; usize::from(size)];
    file.read_exact(&mut opt)?;
    ensure!(word(&opt, 0)? == 0x20b, "64 ビット版のゲーム本体が必要です");
    let base = u64::from_le_bytes(bytes(&opt, 24)?);
    for _ in 0..count {
        let mut section = [0; 40];
        file.read_exact(&mut section)?;
        if &section[..8] != b".rdata\0\0" {
            continue;
        }
        let length = dword(&section, 16)?;
        let pos = u64::from(dword(&section, 20)?);
        ensure!(
            length <= 128 * 1024 * 1024 && pos + u64::from(length) <= file.metadata()?.len(),
            "本体の定数領域のサイズが不正です"
        );
        let address = base
            .checked_add(dword(&section, 12)?.into())
            .context("定数領域の範囲外です")?;
        file.seek(SeekFrom::Start(pos))?;
        let mut data = vec![0; length as usize];
        file.read_exact(&mut data)?;
        return Ok((address, data));
    }
    anyhow::bail!("本体の定数領域がありません")
}

fn decode_enum(data: &[u8], base: u64, prefix: &str) -> Result<BTreeMap<u16, String>> {
    // Each FEnumeratorParam is a VA pointing at a NUL-terminated name and
    // a signed 64-bit value. Read the actual values, never assume that
    // sorting the text or indexing into a string pool gives the right ID.
    let first = format!("{prefix}None\0");
    let offset = data
        .windows(first.len())
        .position(|w| w == first.as_bytes())
        .context("列挙子 None がありません")?;
    let pointer = base
        .checked_add(offset as u64)
        .context("定数領域の範囲外です")?
        .to_le_bytes();
    let (words, _) = data.as_chunks::<8>();
    let index = words
        .iter()
        .position(|w| *w == pointer)
        .context("列挙子の参照がありません")?;
    let mut result = BTreeMap::new();
    let mut names = BTreeSet::new();
    let (records, _) = data[index * 8..].as_chunks::<16>();
    for record in records {
        let ptr = u64::from_le_bytes(bytes(record, 0)?);
        let Some(name) = ptr
            .checked_sub(base)
            .and_then(|n| usize::try_from(n).ok())
            .and_then(|n| data.get(n..))
            .filter(|s| s.starts_with(prefix.as_bytes()))
        else {
            break;
        };
        let end = name
            .iter()
            .take(256)
            .position(|&b| b == 0)
            .context("列挙子名が長すぎます")?;
        let text = std::str::from_utf8(&name[..end])?;
        let id = u16::try_from(i64::from_le_bytes(bytes(record, 8)?))?;
        ensure!(
            names.insert(text) && result.insert(id, text.to_owned()).is_none(),
            "列挙子に重複があります"
        );
    }
    ensure!(
        result.len() > 1
            && result
                .get(&0)
                .is_some_and(|s| s == first.trim_end_matches('\0')),
        "列挙値を検証できません"
    );
    if prefix == "EPalWazaID::" {
        ensure!(
            result
                .last_key_value()
                .is_some_and(|(_, s)| s == "EPalWazaID::MAX"),
            "技の列挙値が不足しています"
        );
    }
    Ok(result)
}
