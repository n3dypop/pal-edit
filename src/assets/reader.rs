use anyhow::{Context, Result, ensure};

/// Checked little-endian reads for bounded portions of UE packages.
pub(super) struct Reader<'a> {
    bytes: &'a [u8],
    pub pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    pub fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(len).context("範囲が大きすぎます")?;
        let value = self
            .bytes
            .get(self.pos..end)
            .context("ゲームデータが途中で切れています")?;
        self.pos = end;
        Ok(value)
    }

    pub fn expect(&mut self, expected: &[u8]) -> Result<()> {
        ensure!(
            self.take(expected.len())? == expected,
            "未対応のゲームデータ形式です"
        );
        Ok(())
    }

    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    pub fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into()?))
    }

    pub fn string(&mut self) -> Result<String> {
        let n = self.u32()? as i32;
        ensure!(n.unsigned_abs() <= 1 << 20, "文字列が長すぎます");
        if n == 0 {
            return Ok(String::new());
        }
        if n > 0 {
            let text = std::str::from_utf8(self.take(n as usize - 1)?)?;
            self.expect(&[0])?;
            Ok(text.to_owned())
        } else {
            let units = self
                .take(2 * (-n as usize - 1))?
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u16::from_le_bytes([p[0], p[1]]));
            self.expect(&[0, 0])?;
            Ok(char::decode_utf16(units).collect::<Result<String, _>>()?)
        }
    }

    /// Unreal serializes _0 as instance number 1, leaving zero for no suffix.
    pub fn name(&mut self, names: &[String]) -> Result<String> {
        let name = names
            .get(self.u32()? as usize)
            .context("FName が範囲外です")?;
        ensure!(name.len() <= 4096, "FName が長すぎます");
        match self.u32()? {
            0 => Ok(name.clone()),
            n => Ok(format!("{name}_{}", n - 1)),
        }
    }
}
