//! Whole-row decoding of cooked DataTables, for the read-only game guide.
use super::reflect::StructDef;
pub use super::uprops::Value;
use super::{Assets, reader::Reader, tables::Table, uprops};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DataTable {
    pub stem: String,
    pub row_struct: String,
    pub rows: Vec<(String, Value)>,
}

impl DataTable {
    pub fn row(&self, key: &str) -> Option<&Value> {
        self.rows
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    }
}

impl Assets {
    /// Every DataTable stem in the base PAK's DataTable folder, sorted.
    pub fn table_stems(&self) -> Vec<String> {
        self.pak.table_stems()
    }

    pub fn reflection(&self) -> Result<&super::reflect::Reflection> {
        self.reflection
            .get_or_init(|| {
                // Started from the kept copy, the game's executable is not
                // read: everything decoded with it was kept already.
                if self.is_kept() {
                    return Err("保存したゲームデータから読み込み中のため、実行ファイルは読みません。設定の「ゲームデータ」の「読み込み直す」で作り直してください".to_owned());
                }
                super::reflect::Reflection::for_pak(&self.path).map_err(|e| format!("{e:#}"))
            })
            .as_ref()
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    /// A DataTable's rows: from the kept decoded tables when they are
    /// ready, else decoded from the game.
    pub fn data_table(&self, stem: &str) -> Result<DataTable> {
        if self.is_kept() || crate::dex::dump::ready(self) {
            let kept = self.kept_tables();
            let key = stem.to_ascii_lowercase();
            if let Some(t) = kept.tables.get(&key) {
                return Ok(t.clone());
            }
            if let Some((_, why)) = kept.failures.iter().find(|(s, _)| *s == key) {
                anyhow::bail!("{why}");
            }
            anyhow::bail!("{stem} がありません");
        }
        self.decode_table(stem)
    }

    /// The decoded tables, read once and shared until [`Self::take_tables`].
    pub fn kept_tables(&self) -> std::sync::Arc<crate::dex::dump::Kept> {
        self.kept_tables_with(&|_, _| {})
    }

    /// As [`Self::kept_tables`]; `progress` hears (done, total) while the
    /// tables are decoded from the game the first time.
    pub fn kept_tables_with(
        &self,
        progress: &(dyn Fn(usize, usize) + Sync),
    ) -> std::sync::Arc<crate::dex::dump::Kept> {
        let mut slot = self.tables.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(k) = slot.as_ref() {
            return k.clone();
        }
        let (tables, failures) = crate::dex::dump::tables(self, progress);
        let k = std::sync::Arc::new(crate::dex::dump::Kept { tables, failures });
        *slot = Some(k.clone());
        k
    }

    /// The decoded tables, no longer kept in memory by the game once the
    /// guide has what it needs.
    pub fn take_tables(&self) -> std::sync::Arc<crate::dex::dump::Kept> {
        let k = self.kept_tables();
        *self.tables.lock().unwrap_or_else(|e| e.into_inner()) = None;
        k
    }

    /// Decode every row of a DataTable. The row layout comes from the
    /// executable and must consume the table exactly.
    pub fn decode_table(&self, stem: &str) -> Result<DataTable> {
        let reflection = self.reflection()?;
        let table = Table::load(&self.pak, stem)?;
        ensure!(
            !table.names.iter().any(|n| n == "CurveTable"),
            "{stem} はカーブテーブルです"
        );
        ensure!(
            !table.names.iter().any(|n| n == "UserDefinedStruct"),
            "{stem} はブループリント定義の行型のため未対応です"
        );
        let def = uprops::row_struct(reflection, &table.names)
            .with_context(|| format!("{stem} の行の型"))?;
        Self::decode_rows(stem, &table, &def)
    }

    /// Decode a table whose row type a blueprint defines, by the fields
    /// the caller knows it to have, in the type's order.
    pub(super) fn decode_table_as(&self, stem: &str, def: &StructDef) -> Result<DataTable> {
        let table = Table::load(&self.pak, stem)?;
        Self::decode_rows(stem, &table, def)
    }

    fn decode_rows(stem: &str, table: &Table, def: &StructDef) -> Result<DataTable> {
        let body = &table.data[..table.data.len() - 4];
        // DataTable: RowStruct. CompositeDataTable: ParentTables, then
        // RowStruct. Each is followed by UObject's "has GUID" flag.
        let mut r = Reader::new(body);
        match body.get(..4) {
            Some([0, 3, ..]) => r.pos = 10,
            Some([0, 2, 1, 3]) => {
                r.pos = 4;
                let parents = r.u32()? as usize;
                ensure!(parents <= 64, "{stem} の親テーブルが多すぎます");
                r.take(parents * 4 + 8)?;
            }
            _ => anyhow::bail!("{stem} は未対応のテーブル形式です"),
        }
        let count = r.u32()? as usize;
        ensure!(count <= 200_000, "{stem} の行数が多すぎます");
        let decoder = uprops::Decoder {
            names: &table.names,
        };
        let mut rows = Vec::with_capacity(count);
        for i in 0..count {
            let key = r.name(&table.names)?;
            let value = decoder
                .structure(&mut r, def, 0)
                .with_context(|| format!("{stem} の {i} 行目 {key}"))?;
            rows.push((key, value));
        }
        ensure!(
            r.pos == body.len(),
            "{stem} の末尾に未解釈のデータが {} バイトあります",
            body.len() - r.pos
        );
        Ok(DataTable {
            stem: stem.to_owned(),
            row_struct: def.name.clone(),
            rows,
        })
    }
}
