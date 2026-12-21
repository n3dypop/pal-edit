//! Local backups contain only original save bytes. Both the ZIP reader and
//! writer use the same restricted SaveGames layout. No archive is extracted
//! directly over an existing save.
use super::{FILE_LIMIT, GLOBAL, Hash, LEVEL, OPTIONS, PLAYERS, check_kind, hash, read, write_new};
use crate::save::World;
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const MANIFEST: &str = "PalEdit.sha256";
const SIGNATURE: &str = "# Pal Edit backup 1\n";
const MAX_ENTRIES: usize = 4096 + 3;
const MAX_TOTAL: u64 = (2u64 << 30) + 2 * FILE_LIMIT as u64;
const MAX_MANIFEST: u64 = 6 << 20;

pub fn directory() -> Result<PathBuf> {
    crate::home::sub("Backups").context("エディタのデータの保存先が見つかりません")
}

fn stamp() -> String {
    jiff::Zoned::now().strftime("%Y%m%d-%H%M%S-%3f").to_string()
}

fn component(s: &str) -> bool {
    if s.is_empty()
        || s.len() > 255
        || s.ends_with([' ', '.'])
        || !s
            .chars()
            .all(|c| c.is_alphanumeric() || " _-().".contains(c))
    {
        return false;
    }
    let device = s.split('.').next().unwrap().trim_end().to_ascii_uppercase();
    !matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !["LPT", "COM"].iter().any(|prefix| {
            device.strip_prefix(prefix).is_some_and(|suffix| {
                suffix.chars().count() == 1 && "0123456789¹²³".contains(suffix)
            })
        })
}

fn folder(path: &Path, fallback: &str) -> String {
    path.file_name()
        .and_then(|v| v.to_str())
        .filter(|s| component(s))
        .unwrap_or(fallback)
        .to_owned()
}

type Source = (String, PathBuf, Hash);

impl World {
    fn originals(&self) -> Result<Vec<Source>> {
        let world = self.files.as_ref();
        let account = self.index.account.as_ref();
        let home = world
            .and_then(|s| s.dir.parent())
            .or_else(|| account.and_then(|a| a.path.parent()))
            .context("セーブの保存先が不明です")?;
        let name = if home
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|n| n.eq_ignore_ascii_case("SaveGames"))
        {
            folder(home, "Account")
        } else {
            "Account".into()
        };
        let prefix = format!("SaveGames/{name}");
        let mut rows = Vec::new();
        if let Some(s) = world {
            let dir = folder(&s.dir, "World");
            for (path, expected) in &s.hashes {
                let leaf = path
                    .file_name()
                    .and_then(|v| v.to_str())
                    .context("ファイル名を確認できません")?;
                ensure!(
                    component(leaf),
                    "バックアップできないファイル名です　{leaf}"
                );
                let sub = if path.starts_with(PLAYERS) {
                    "Players/"
                } else {
                    ""
                };
                rows.push((
                    format!("{prefix}/{dir}/{sub}{leaf}"),
                    s.dir.join(path),
                    *expected,
                ));
            }
            if let Some((path, expected)) = &s.options {
                rows.push((format!("SaveGames/{OPTIONS}"), path.clone(), *expected));
            }
            // A global storage that could not be read is not written by
            // this save; it is still kept in the backup as it is now, so a
            // world save is not held up by it.
            let global = home.join(GLOBAL);
            if account.is_none() && global.try_exists()? {
                let expected = hash(&read(&global)?);
                rows.push((format!("{prefix}/{GLOBAL}"), global, expected));
            }
        }
        if let Some(a) = account {
            rows.push((format!("{prefix}/{GLOBAL}"), a.path.clone(), a.expected));
        }
        Ok(rows)
    }

    pub fn backup_count(&self) -> usize {
        self.files
            .as_ref()
            .map_or(0, |s| s.hashes.len() + usize::from(s.has_options()))
            + usize::from(self.index.account.is_some())
    }
    pub fn backup_has_options(&self) -> bool {
        self.files.as_ref().is_some_and(|s| s.has_options())
    }

    /// Reject destinations inside the current world even through an alias.
    pub fn check_backup_parent(&self, parent: &Path) -> Result<()> {
        check_kind(parent, true)?;
        if let Some(s) = &self.files {
            ensure!(
                !parent.canonicalize()?.starts_with(&s.dir),
                "元のワールドの外で操作してください"
            );
        }
        Ok(())
    }

    pub fn backup(&self, parent: &Path) -> Result<Archive> {
        let sources = self.originals()?;
        // Refused before anything is made: the nearest folder that exists
        // is checked first, so no folder appears inside the world.
        let existing = parent
            .ancestors()
            .find(|a| a.exists())
            .context("バックアップ先がありません")?;
        self.check_backup_parent(existing)?;
        fs::create_dir_all(parent)?;
        self.check_backup_parent(parent)?;
        let now = jiff::Zoned::now();
        let date = zip::DateTime::from_date_and_time(
            now.year() as u16,
            now.month() as u8,
            now.day() as u8,
            now.hour() as u8,
            now.minute() as u8,
            now.second() as u8,
        )?;
        let dest = parent.join(format!(
            "PalEdit-{}-{:08x}.zip",
            stamp(),
            rand::random::<u32>()
        ));
        let tmp = tempfile::Builder::new()
            .prefix(".pal-edit-")
            .tempfile_in(parent)?;
        let mut zip = ZipWriter::new(BufWriter::new(tmp.as_file()));
        let opt = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .last_modified_time(date)
            .unix_permissions(0o600);
        let mut manifest = SIGNATURE.to_owned();
        for (name, path, expected) in &sources {
            check_kind(path.parent().context("保存先が不明です")?, true)?;
            let bytes = read(path)?;
            ensure!(
                hash(&bytes) == *expected,
                "元のセーブが変更されました。開き直してください　{name}"
            );
            zip.start_file(name, opt)?;
            zip.write_all(&bytes)?;
            manifest.push_str(&format!("{:x}  {name}\n", Sha256::digest(&bytes)));
        }
        zip.start_file(MANIFEST, opt)?;
        zip.write_all(manifest.as_bytes())?;
        zip.finish()?.flush()?;
        tmp.as_file().sync_all()?;
        let mut report = inspect(tmp.path()).context("作成した ZIP の再検査に失敗しました")?;
        ensure!(
            report.fingerprint == hash(manifest.as_bytes()),
            "バックアップの内容が一致しません"
        );
        if let Some(s) = &self.files {
            let after = super::Snapshot::scan(&s.dir)?;
            ensure!(
                after.hashes == s.hashes
                    && after.options == s.options
                    && after.has_players == s.has_players,
                "バックアップ中に元のセーブが変更されました"
            );
        }
        if let Some(a) = &self.index.account {
            a.read()?;
        }
        ensure!(
            sources == self.originals()?,
            "バックアップの対象が変わりました"
        );
        tmp.persist_noclobber(&dest)
            .context("バックアップを保存できません")?;
        report.path = dest;
        Ok(report)
    }
}

#[derive(Clone)]
pub struct Archive {
    path: PathBuf,
    fingerprint: Hash,
    entry: PathBuf,
    files: Vec<(String, u64)>,
    pub bytes: u64,
    pub compressed: u64,
}

impl Archive {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn files(&self) -> &[(String, u64)] {
        &self.files
    }
    pub fn entry(&self) -> &Path {
        &self.entry
    }

    /// Re-read and validate the selected ZIP, then publish a new directory.
    /// The returned path can be opened by the regular save reader.
    pub fn restore(&self, parent: &Path) -> Result<PathBuf> {
        check_kind(parent, true)?;
        let tmp = tempfile::Builder::new()
            .prefix(".pal-edit-restore-")
            .tempdir_in(parent)?;
        let checked = process(&self.path, Some(tmp.path()))?;
        ensure!(
            self.fingerprint == checked.fingerprint && self.entry == checked.entry,
            "選択後に ZIP が変更されました。選び直してください"
        );
        World::open_with_storage(&tmp.path().join(&self.entry))
            .context("復元したセーブを読み込めません")?;
        let dest = parent.join(format!(
            "PalEdit-Restore-{}-{:08x}",
            stamp(),
            rand::random::<u32>()
        ));
        ensure!(!dest.try_exists()?, "復元先が既に存在します");
        fs::rename(tmp.path(), &dest)?;
        let _ = tmp.keep();
        Ok(dest.join(&self.entry))
    }
}
pub fn inspect(path: &Path) -> Result<Archive> {
    process(path, None)
}

// The writer emits small, single-disk ZIP32 directories with no comment.
// Bound the directory before the ZIP library allocates per-entry metadata.
fn open_zip(path: &Path) -> Result<(ZipArchive<BufReader<File>>, u64)> {
    check_kind(path, false)?;
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    ensure!(
        (22..=MAX_TOTAL + (64 << 20)).contains(&size),
        "ZIP サイズが範囲外です"
    );
    file.seek(SeekFrom::End(-22))?;
    let mut end = [0; 22];
    file.read_exact(&mut end)?;
    let count = u16::from_le_bytes(end[10..12].try_into()?) as usize;
    let span = u32::from_le_bytes(end[12..16].try_into()?) as u64;
    let start = u32::from_le_bytes(end[16..20].try_into()?) as u64;
    ensure!(
        end[..8] == *b"PK\x05\x06\0\0\0\0"
            && end[8..10] == end[10..12]
            && end[20..] == [0, 0]
            && (2..=MAX_ENTRIES).contains(&count)
            && span <= MAX_MANIFEST
            && span + start + 22 == size,
        "Pal Edit のバックアップ形式ではないか、ZIP が破損しています"
    );
    file.rewind()?;
    let mut zip = ZipArchive::new(BufReader::new(file))?;
    ensure!(
        zip.len() == count && zip.offset() == 0 && zip.central_directory_start() == start,
        "ZIP の件数または位置が一致しません"
    );
    zip.validate_header_consistency()?;
    ensure!(!zip.has_overlapping_files()?, "ZIP の領域が重複しています");
    Ok((zip, size))
}

#[derive(Default)]
struct Layout {
    account: Option<String>,
    world: Option<String>,
    level: Option<PathBuf>,
    global: Option<PathBuf>,
    options: bool,
    names: BTreeSet<String>,
}
impl Layout {
    fn accept(&mut self, name: &str) -> Result<()> {
        ensure!(
            self.names.insert(name.to_lowercase()),
            "ZIP 内に同名のファイルがあります"
        );
        let parts: Vec<_> = name.split('/').collect();
        ensure!(
            parts.iter().all(|p| component(p)) && parts.first() == Some(&"SaveGames"),
            "ZIP 内のパスが不正です"
        );
        if parts.as_slice() == ["SaveGames", OPTIONS] {
            self.options = true;
            return Ok(());
        }
        let [_, account, rest @ ..] = parts.as_slice() else {
            anyhow::bail!("アカウントを特定できません");
        };
        ensure!(
            self.account.get_or_insert_with(|| account.to_string()) == account,
            "複数のアカウントが含まれています"
        );
        match rest {
            [GLOBAL] => self.global = Some(name.into()),
            [world, leaf] | [world, PLAYERS, leaf] => {
                ensure!(
                    self.world.get_or_insert_with(|| world.to_string()) == world,
                    "複数のワールドが含まれています"
                );
                ensure!(
                    Path::new(leaf)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("sav")),
                    "セーブ以外が含まれています"
                );
                if rest.len() == 2 && *leaf == LEVEL {
                    self.level = Some(name.into());
                }
            }
            _ => anyhow::bail!("バックアップの階層が不正です"),
        }
        Ok(())
    }

    fn entry(self) -> Result<PathBuf> {
        ensure!(
            self.level.is_some() || (self.world.is_none() && !self.options),
            "バックアップに Level.sav がありません"
        );
        self.level
            .or(self.global)
            .context("開けるセーブがありません")
    }
}

fn process(path: &Path, output: Option<&Path>) -> Result<Archive> {
    let (mut zip, compressed) = open_zip(path)?;
    let mut files = Vec::new();
    let mut layout = Layout::default();
    let mut bytes = 0u64;
    let mut manifest = SIGNATURE.to_owned();
    let count = zip.len();
    for i in 0..count {
        let mut entry = zip.by_index(i)?;
        let name = std::str::from_utf8(entry.name_raw())?.to_owned();
        ensure!(
            entry.is_file()
                && !entry.is_symlink()
                && !entry.encrypted()
                && entry.enclosed_name().is_some()
                && entry.name()? == name
                && entry.compression() == CompressionMethod::Deflated,
            "未対応の ZIP 項目です"
        );
        let len = entry.size();
        if i + 1 == count {
            ensure!(
                name == MANIFEST && len == manifest.len() as u64 && len <= MAX_MANIFEST,
                "バックアップの検査表がありません"
            );
            let mut expected = Vec::new();
            entry.take(len + 1).read_to_end(&mut expected)?;
            ensure!(
                expected == manifest.as_bytes(),
                "バックアップの SHA-256 が一致しません"
            );
            break;
        }
        layout.accept(&name)?;
        ensure!(
            len <= FILE_LIMIT as u64 && bytes + len <= MAX_TOTAL,
            "バックアップの展開上限を超えています"
        );
        bytes += len;
        let mut data = Vec::new();
        entry.by_ref().take(len + 1).read_to_end(&mut data)?;
        ensure!(len == data.len() as u64, "展開したファイルの長さが不正です");
        manifest.push_str(&format!("{:x}  {name}\n", Sha256::digest(&data)));
        if let Some(base) = output {
            let dest = base.join(&name);
            let parent = dest.parent().context("復元先が不正です")?;
            fs::create_dir_all(parent)?;
            check_kind(parent, true)?;
            ensure!(
                parent.canonicalize()?.starts_with(base.canonicalize()?),
                "復元先が不正です"
            );
            write_new(&dest, &data)?;
            ensure!(read(&dest)? == data, "復元したファイルが一致しません");
        }
        files.push((name, len));
    }
    Ok(Archive {
        path: path.to_owned(),
        fingerprint: hash(manifest.as_bytes()),
        entry: layout.entry()?,
        files,
        bytes,
        compressed,
    })
}
