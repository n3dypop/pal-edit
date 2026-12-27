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
        || s.encode_utf16().count() > 255
        || s.ends_with([' ', '.'])
        || s.chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return false;
    }
    let device = s.split('.').next().unwrap().trim_end().to_ascii_uppercase();
    !matches!(
        device.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !["LPT", "COM"].iter().any(|prefix| {
        device
            .strip_prefix(prefix)
            .is_some_and(|suffix| suffix.chars().count() == 1 && "0123456789¹²³".contains(suffix))
    })
}

fn folder(path: &Path, fallback: &str) -> String {
    path.file_name()
        .and_then(|v| v.to_str())
        .filter(|s| component(s))
        .unwrap_or(fallback)
        .to_owned()
}

pub(super) fn account_name(home: &Path) -> String {
    if home
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|n| n.eq_ignore_ascii_case("SaveGames"))
    {
        folder(home, "Account")
    } else {
        "Account".into()
    }
}

type Source = (String, PathBuf, Hash);
const EXTERNAL: &str = "ExternalGlobal";

fn global_member(home: &Path, prefix: &str, path: &Path) -> Result<String> {
    let parent = path.parent().context("保存先が不明です")?;
    if parent.canonicalize()? == home.canonicalize()? {
        Ok(format!("{prefix}/{GLOBAL}"))
    } else {
        // Never put another account's data where copying SaveGames back
        // would silently install it as the world's own Global Palbox.
        Ok(format!("{EXTERNAL}/{}/{GLOBAL}", account_name(parent)))
    }
}

impl World {
    fn extra_global(&self) -> Option<PathBuf> {
        if self.index.account.is_some() {
            return None;
        }
        self.files
            .as_ref()?
            .global_path()
            .filter(|path| path.exists())
    }

    pub fn backup_includes_unreadable_global(&self) -> bool {
        self.extra_global().is_some()
    }

    fn originals(&self) -> Result<Vec<Source>> {
        let world = self.files.as_ref();
        let account = self.index.account.as_ref();
        let home = world
            .and_then(|s| s.dir.parent())
            .or_else(|| account.and_then(|a| a.path.parent()))
            .context("セーブの保存先が不明です")?;
        let name = account_name(home);
        let prefix = format!("SaveGames/{name}");
        let mut rows = Vec::new();
        if let Some(s) = world {
            let dir = folder(&s.dir, "World");
            for (path, expected) in &s.hashes {
                let path = s.spelling.physical(path);
                let leaf = path
                    .file_name()
                    .and_then(|v| v.to_str())
                    .context("ファイル名を確認できません")?;
                ensure!(
                    component(leaf),
                    "バックアップできないファイル名です　{leaf}"
                );
                let sub = path
                    .parent()
                    .and_then(|p| p.file_name())
                    .and_then(|p| p.to_str())
                    .map(|p| format!("{p}/"))
                    .unwrap_or_default();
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
            if let Some(global) = self.extra_global() {
                super::check_global_marker(&global)?;
                let expected = hash(&read(&global)?);
                rows.push((global_member(home, &prefix, &global)?, global, expected));
            }
        }
        if let Some(a) = account {
            rows.push((
                global_member(home, &prefix, &a.path)?,
                a.path.clone(),
                a.expected,
            ));
        }
        Ok(rows)
    }

    pub fn backup_count(&self) -> usize {
        self.files
            .as_ref()
            .map_or(0, |s| s.hashes.len() + usize::from(s.has_options()))
            + usize::from(self.index.account.is_some() || self.backup_includes_unreadable_global())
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
        let canonical = parent.canonicalize()?;
        let parent = canonical.as_path();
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
                    && after.spelling == s.spelling,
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
    /// Completed overwrite whose marker could not be removed.
    pub retained_marker: Option<PathBuf>,
    path: PathBuf,
    fingerprint: Hash,
    external: Option<PathBuf>,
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
        self.publish(parent, false).map(|(entry, _)| entry)
    }

    pub fn external_global(&self) -> Option<&Path> {
        self.external.as_deref()
    }

    pub fn source_for(&self, entry: &Path) -> Result<super::GlobalSource> {
        ensure!(entry.ends_with(&self.entry), "復元先が不正です");
        Ok(match &self.external {
            Some(path) => {
                let root = entry
                    .ancestors()
                    .nth(self.entry.components().count())
                    .context("復元先が不正です")?;
                super::GlobalSource::Specified(root.join(path))
            }
            None => super::GlobalSource::Nearby,
        })
    }

    /// Recovery keeps the original bytes of unreadable optional stores.
    /// ZIP, checksum, and primary save checks are identical to restore().
    pub fn recover(&self, parent: &Path) -> Result<(PathBuf, Option<String>)> {
        self.publish(parent, true)
    }
    fn publish(&self, parent: &Path, recover: bool) -> Result<(PathBuf, Option<String>)> {
        check_kind(parent, true)?;
        let canonical = parent.canonicalize()?;
        let parent = canonical.as_path();
        let tmp = tempfile::Builder::new()
            .prefix(".pal-edit-restore-")
            .tempdir_in(parent)?;
        let checked = process(&self.path, Some(tmp.path())).map_err(crate::save::input_error)?;
        ensure!(
            self.fingerprint == checked.fingerprint && self.entry == checked.entry,
            "選択後に ZIP が変更されました。選び直してください"
        );
        let entry = tmp.path().join(&self.entry);
        let restored = World::open_with_source(&entry, self.source_for(&entry)?)
            .context("復元したセーブを読み込めません")?;
        let problems = restored
            .stores()
            .iter()
            .filter_map(|store| store.problem.as_deref())
            .collect::<Vec<_>>();
        let warning = (!problems.is_empty()).then(|| problems.join(" / "));
        if !recover && let Some(problem) = &warning {
            anyhow::bail!("復元した保管データを読み込めません　{problem}");
        }
        let dest = parent.join(format!(
            "PalEdit-Restore-{}-{:08x}",
            stamp(),
            rand::random::<u32>()
        ));
        ensure!(!dest.try_exists()?, "復元先が既に存在します");
        fs::rename(tmp.path(), &dest)?;
        let _ = tmp.keep();
        Ok((dest.join(&self.entry), warning))
    }
}
pub fn inspect(path: &Path) -> Result<Archive> {
    process(path, None).map_err(crate::save::input_error)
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
    external: Option<PathBuf>,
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
        if let [EXTERNAL, account, GLOBAL] = parts.as_slice() {
            ensure!(
                component(account) && self.external.is_none() && self.global.is_none(),
                "ZIP 内のパスが不正です"
            );
            self.external = Some(name.into());
            return Ok(());
        }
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
            [GLOBAL] => {
                ensure!(self.external.is_none(), "複数のアカウントが含まれています");
                self.global = Some(name.into());
            }
            [world, leaf] | [world, _, leaf]
                if rest.len() == 2 || rest[1].eq_ignore_ascii_case(PLAYERS) =>
            {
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
                if rest.len() == 2 && leaf.eq_ignore_ascii_case(LEVEL) {
                    self.level = Some(name.into());
                }
            }
            _ => anyhow::bail!("バックアップの階層が不正です"),
        }
        Ok(())
    }

    fn entry(self) -> Result<PathBuf> {
        ensure!(
            self.level.is_some()
                || (self.world.is_none() && !self.options && self.external.is_none()),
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
        retained_marker: None,
        path: path.to_owned(),
        fingerprint: hash(manifest.as_bytes()),
        external: layout.external.clone(),
        entry: layout.entry()?,
        files,
        bytes,
        compressed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn external_global_is_never_an_account_replacement() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let account = tmp.path().join("SaveGames/A");
        let other = tmp.path().join("SaveGames/B");
        fs::create_dir_all(&account)?;
        fs::create_dir_all(&other)?;
        let ext = global_member(&account, "SaveGames/A", &other.join(GLOBAL))?;
        assert_eq!(ext, "ExternalGlobal/B/GlobalPalStorage.sav");
        assert_eq!(
            global_member(&account, "SaveGames/A", &account.join(GLOBAL))?,
            "SaveGames/A/GlobalPalStorage.sav"
        );
        let mut layout = Layout::default();
        layout.accept("SaveGames/A/W/Level.sav")?;
        layout.accept(&ext)?;
        assert!(layout.accept("SaveGames/A/GlobalPalStorage.sav").is_err());
        assert!(
            layout
                .accept("ExternalGlobal/C/GlobalPalStorage.sav")
                .is_err()
        );
        assert!(
            Layout::default()
                .accept("ExternalGlobal/../GlobalPalStorage.sav")
                .is_err()
        );
        let mut orphan = Layout::default();
        orphan.accept(&ext)?;
        assert!(orphan.entry().is_err());
        Ok(())
    }

    #[test]
    fn accepts_save_copies_without_allowing_windows_paths() {
        for good in ["Level [old].sav", "Level+1.sav", "セーブ (写し).sav"] {
            assert!(component(good));
        }
        for bad in [
            "",
            "..",
            "CON.sav",
            "com¹.sav",
            "foo:stream.sav",
            "dir/name",
            "dir\\name",
            "LPT1.sav",
            "x. ",
            "A\nB",
            "CONOUT$.sav",
        ] {
            assert!(!component(bad), "{bad}");
        }
        let mut layout = Layout::default();
        assert!(
            layout
                .accept("SaveGames/owner/world/players/one.sav")
                .is_ok()
        );
        assert!(
            layout
                .accept("SaveGames/owner/world/Players/ONE.sav")
                .is_err()
        );
        assert!(
            layout
                .accept("SaveGames/owner/world/../unsafe.sav")
                .is_err()
        );
        assert!(layout.accept("SaveGames/owner/world/LEVEL.SAV").is_ok());
        assert_eq!(
            layout.entry().unwrap(),
            Path::new("SaveGames/owner/world/LEVEL.SAV")
        );
    }
}
