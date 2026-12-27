pub mod assets;
mod audit;
pub use audit::{Change, Detail, JournalEntry};
mod breed;
pub mod dex;
pub mod gate;
pub mod home;
pub mod i18n;
pub mod labels;
pub mod learn;
pub mod prepare;
pub mod preset;
pub mod save;
pub mod studio;
pub mod world_rules;

fn write_json(path: &std::path::Path, bytes: &[u8]) -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    use std::io::Write;
    ensure!(
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json")),
        ".json ファイルを指定してください"
    );
    let mut f = tempfile::NamedTempFile::new_in(path.parent().context("保存先がありません")?)?;
    f.write_all(bytes)?;
    f.as_file().sync_all()?;
    // The save dialog has already asked before replacing a file; the
    // replace itself is whole or not at all.
    f.persist(path)
        .map_err(|e| e.error)
        .context("ファイルを書き込めません")?;
    Ok(())
}
