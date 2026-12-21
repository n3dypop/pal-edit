//! PlM1 Mermaid framing, and read-only support for older PlZ2 worlds.
use anyhow::{Context, Result, bail, ensure};
use flate2::bufread::ZlibDecoder;
use std::io::Read;

const BLOCK: usize = 1 << 18;
pub(super) const LIMIT: usize = 512 << 20;
pub(super) const FILE_LIMIT: usize = LIMIT + LIMIT / BLOCK * 2 + 12;

fn inflate(input: &[u8], size: usize) -> Result<Vec<u8>> {
    let mut decoder = ZlibDecoder::new(input);
    let mut out = Vec::new();
    decoder
        .by_ref()
        .take(size as u64 + 1)
        .read_to_end(&mut out)?;
    ensure!(
        out.len() == size && decoder.get_ref().is_empty(),
        "PlZ2 の展開長が異なります"
    );
    Ok(out)
}

// Parse every frame before passing anything to the decoder. In particular,
// a successful decode of the declared size alone would miss trailing bytes.
fn mermaid_blocks(mut src: &[u8], len: usize) -> Result<Vec<&[u8]>> {
    let mut out = Vec::new();
    for off in (0..len).step_by(BLOCK) {
        ensure!(src.len() >= 2, "PlM1 ブロックが途切れています");
        let flags = src[0];
        ensure!(
            flags & 0x3f == 0x0c && src[1] == 0x0a && (off != 0 || flags & 0x80 != 0),
            "未対応の PlM1 ブロックです"
        );
        let n = if flags & 0x40 != 0 {
            2 + (len - off).min(BLOCK)
        } else {
            ensure!(src.len() >= 5, "PlM1 ヘッダが途切れています");
            let h = u32::from_be_bytes([0, src[2], src[3], src[4]]) as usize;
            match h & (BLOCK - 1) {
                n if n < BLOCK - 1 => 6 + n,
                _ if h >> 18 == 1 => 6, // single-byte fill
                _ => bail!("未知の PlM1 圧縮形式です"),
            }
        };
        let (block, rest) = src
            .split_at_checked(n)
            .context("PlM1 のブロック長が不正です")?;
        out.push(block);
        src = rest;
    }
    ensure!(src.is_empty(), "PlM1 の末尾に余剰データがあります");
    Ok(out)
}

pub(super) fn decode(b: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        b.len() >= 12 && b.len() <= FILE_LIMIT,
        "セーブファイルのサイズが不正です"
    );
    let len = u32::from_le_bytes(b[..4].try_into()?) as usize;
    let mid = u32::from_le_bytes(b[4..8].try_into()?) as usize;
    ensure!(
        (4..=LIMIT).contains(&len) && (1..=FILE_LIMIT).contains(&mid),
        "展開サイズが上限外です"
    );
    let data = &b[12..];
    match &b[8..12] {
        b"PlM1" => {
            ensure!(data.len() == mid, "PlM1 の圧縮サイズが異なります");
            mermaid_blocks(data, len)?;
            let mut out = vec![0; len];
            let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                oozextract::Extractor::new().read_from_slice(data, &mut out)
            }))
            .map_err(|_| anyhow::anyhow!("PlM1 の展開に失敗しました"))??;
            ensure!(got == len, "PlM1 の展開サイズが異なります");
            Ok(out)
        }
        b"PlZ2" => inflate(&inflate(data, mid)?, len),
        _ => bail!("未対応のセーブ形式です"),
    }
}

pub(super) fn encode(original: &[u8], before: &[u8], after: &[u8]) -> Result<Vec<u8>> {
    ensure!(after.len() <= LIMIT, "編集結果がサイズ上限を超えました");
    ensure!(&original[8..12] == b"PlM1", "このセーブ形式は閲覧のみです");
    if before == after {
        return Ok(original.to_vec());
    }

    let blocks = mermaid_blocks(&original[12..], before.len())?;
    // A change of length shifts everything after it, but the blocks wholly
    // before the first changed byte are the same and keep their packing,
    // so a rename near the end no longer writes the whole file unpacked.
    let same = before
        .iter()
        .zip(after)
        .position(|(a, b)| a != b)
        .unwrap_or(before.len().min(after.len()));
    let mut literal = after
        .chunks(BLOCK)
        .enumerate()
        .map(|(i, chunk)| {
            if before.len() != after.len() {
                (i + 1) * BLOCK > same || i >= blocks.len()
            } else {
                &before[i * BLOCK..i * BLOCK + chunk.len()] != chunk
            }
        })
        .collect::<Vec<_>>();
    for attempt in 0..=3 {
        let mut b = Vec::with_capacity(if before.len() == after.len() {
            original.len()
        } else {
            after.len() + literal.len() * 2 + 12
        });
        b.extend((after.len() as u32).to_le_bytes());
        b.extend([0; 4]);
        b.extend(b"PlM1");
        for (i, chunk) in after.chunks(BLOCK).enumerate() {
            if literal[i] {
                b.extend([if i == 0 { 0xcc } else { 0x4c }, 0x0a]);
                b.extend(chunk);
            } else {
                b.extend(blocks[i]);
            }
        }
        let packed = (b.len() - 12) as u32;
        b[4..8].copy_from_slice(&packed.to_le_bytes());

        // Compressed blocks may reference previous blocks. Replace affected
        // dependants too, then retry with a completely literal stream if needed.
        let check = decode(&b)?;
        if check == after {
            return Ok(b);
        }
        for (i, (a, c)) in after.chunks(BLOCK).zip(check.chunks(BLOCK)).enumerate() {
            literal[i] |= a != c || attempt >= 2;
        }
    }
    bail!("PlM1 の再展開結果が編集内容と一致しません")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PlM1 file of stored (unpacked) blocks.
    fn stored(data: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend((data.len() as u32).to_le_bytes());
        b.extend([0; 4]);
        b.extend(b"PlM1");
        for (i, chunk) in data.chunks(BLOCK).enumerate() {
            b.extend([if i == 0 { 0xcc } else { 0x4c }, 0x0a]);
            b.extend(chunk);
        }
        let packed = (b.len() - 12) as u32;
        b[4..8].copy_from_slice(&packed.to_le_bytes());
        b
    }

    #[test]
    fn a_longer_tail_keeps_the_blocks_before_it() {
        let before: Vec<u8> = (0..BLOCK * 3 - 100).map(|i| (i * 7 % 251) as u8).collect();
        let original = stored(&before);
        let mut after = before.clone();
        after.splice(BLOCK * 2 + 10..BLOCK * 2 + 10, *b"renamed");
        let out = encode(&original, &before, &after).unwrap();
        assert_eq!(decode(&out).unwrap(), after);
        // The first two blocks are taken over as they were.
        let head = 12 + 2 * (2 + BLOCK);
        assert_eq!(out[12..head], original[12..head]);
        // An unchanged world is the original file itself.
        assert_eq!(encode(&original, &before, &before).unwrap(), original);
    }
}
