//! Reads the game's own executable (`Palworld-Win64-Shipping.exe`, never a
//! mod or DLL) to re-check the logic Pal Edit follows: breeding, mutation,
//! the alpha forms and the passive pools. Function addresses change with
//! every build, so each check finds its function again from what does not:
//! reflected property offsets, the function-name strings the game keeps for
//! its own diagnostics, constants and who calls whom. A check that cannot
//! find what it expects says what is missing.
use anyhow::{Context, Result, bail, ensure};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The executable beside a game's PAK (`…/Pal/Content/Paks/Pal-Windows.pak`).
pub fn beside(pak: &Path) -> Option<PathBuf> {
    let pal = pak.parent()?.parent()?.parent()?;
    let exe = pal
        .join("Binaries")
        .join("Win64")
        .join("Palworld-Win64-Shipping.exe");
    exe.is_file().then_some(exe)
}

struct Section {
    name: String,
    rva: u32,
    size: u32,
    raw: u32,
}

pub struct Exe {
    data: Vec<u8>,
    base: u64,
    sections: Vec<Section>,
    /// `.pdata` functions as (begin, end) RVAs, sorted.
    funcs: Vec<(u32, u32)>,
    text: (u32, u32, u32),
    calls: std::sync::OnceLock<HashMap<u32, Vec<u32>>>,
}

fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?))
}
fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?))
}
fn u64_at(d: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(d.get(o..o + 8)?.try_into().ok()?))
}

/// `needle` in `hay`, every start.
fn find_all(hay: &[u8], needle: &[u8]) -> Vec<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return vec![];
    }
    let first = needle[0];
    let mut out = vec![];
    let mut i = 0;
    while let Some(p) = hay[i..=hay.len() - needle.len()]
        .iter()
        .position(|&b| b == first)
    {
        let at = i + p;
        if &hay[at..at + needle.len()] == needle {
            out.push(at);
        }
        i = at + 1;
        if i > hay.len() - needle.len() {
            break;
        }
    }
    out
}

impl Exe {
    pub fn open(path: &Path) -> Result<Self> {
        let data = std::fs::read(path)
            .with_context(|| format!("実行ファイルを読めません（{}）", path.display()))?;
        Self::parse(data)
    }

    fn parse(data: Vec<u8>) -> Result<Self> {
        ensure!(data.starts_with(b"MZ"), "実行ファイルの形式ではありません");
        let pe = u32_at(&data, 0x3C).context("PE ヘッダーがありません")? as usize;
        ensure!(
            data.get(pe..pe + 4) == Some(b"PE\0\0"),
            "PE ヘッダーがありません"
        );
        let count = u16_at(&data, pe + 6).context("セクション数がありません")? as usize;
        let optional = u16_at(&data, pe + 20).context("オプションヘッダーがありません")? as usize;
        ensure!(
            u16_at(&data, pe + 24) == Some(0x20B),
            "64 ビットの実行ファイルではありません"
        );
        let base = u64_at(&data, pe + 24 + 24).context("イメージベースがありません")?;
        ensure!(
            base <= u64::MAX - u64::from(u32::MAX),
            "イメージベースがありません"
        );
        let mut sections = vec![];
        let mut o = pe + 24 + optional;
        for _ in 0..count {
            ensure!(o + 40 <= data.len(), "セクション表が途中で切れています");
            let name = data
                .get(o..o + 8)
                .context("セクション表が途中で切れています")?;
            let name = String::from_utf8_lossy(name)
                .trim_end_matches('\0')
                .to_owned();
            sections.push(Section {
                name,
                size: u32_at(&data, o + 16).unwrap_or(0),
                rva: u32_at(&data, o + 12).unwrap_or(0),
                raw: u32_at(&data, o + 20).unwrap_or(0),
            });
            let section = sections.last().unwrap();
            ensure!(
                section
                    .raw
                    .checked_add(section.size)
                    .is_some_and(|end| end as usize <= data.len())
                    && section.rva.checked_add(section.size).is_some(),
                "本体のセクションが範囲外です"
            );
            o += 40;
        }
        let text = sections
            .iter()
            .find(|s| s.name == ".text")
            .map(|s| (s.rva, s.raw, s.size))
            .context(".text セクションがありません")?;
        let pdata = sections
            .iter()
            .find(|s| s.name == ".pdata")
            .context(".pdata セクションがありません")?;
        let mut funcs = vec![];
        let start = pdata.raw as usize;
        let end = (start + pdata.size as usize).min(data.len());
        let mut i = start;
        while i + 12 <= end {
            let (b, e) = (
                u32_at(&data, i).unwrap_or(0),
                u32_at(&data, i + 4).unwrap_or(0),
            );
            if b != 0 && e > b {
                ensure!(
                    sections.iter().any(|s| s.rva <= b && e <= s.rva + s.size),
                    "本体のセクションが範囲外です"
                );
                funcs.push((b, e));
            }
            i += 12;
        }
        funcs.sort_unstable();
        funcs.dedup_by_key(|f| f.0);
        ensure!(!funcs.is_empty(), "関数の一覧（.pdata）が空です");
        Ok(Self {
            data,
            base,
            sections,
            funcs,
            text,
            calls: Default::default(),
        })
    }

    pub fn va(&self, rva: u32) -> u64 {
        self.base + u64::from(rva)
    }

    fn offset(&self, rva: u32) -> Option<usize> {
        self.sections
            .iter()
            .find(|s| s.rva <= rva && rva < s.rva + s.size)
            .map(|s| (s.raw + (rva - s.rva)) as usize)
    }
    fn rva_of(&self, offset: usize) -> Option<u32> {
        let o = offset as u32;
        self.sections
            .iter()
            .find(|s| s.raw <= o && o < s.raw + s.size)
            .map(|s| s.rva + (o - s.raw))
    }

    fn text_bytes(&self) -> &[u8] {
        let (_, raw, size) = self.text;
        let end = (raw as usize + size as usize).min(self.data.len());
        &self.data[raw as usize..end]
    }

    /// The function containing `rva`.
    fn func(&self, rva: u32) -> Option<(u32, u32)> {
        let i = self.funcs.partition_point(|f| f.0 <= rva).checked_sub(1)?;
        let f = self.funcs[i];
        (rva < f.1).then_some(f)
    }
    fn is_start(&self, rva: u32) -> bool {
        self.funcs.binary_search_by_key(&rva, |f| f.0).is_ok()
    }
    fn body(&self, start: u32) -> &[u8] {
        let Some(f) = self.func(start) else {
            return &[];
        };
        let (Some(a), Some(b)) = (self.offset(f.0), self.offset(f.1 - 1)) else {
            return &[];
        };
        self.data.get(a..=b).unwrap_or_default()
    }

    /// Direct calls and tail jumps from each function to function starts.
    fn call_map(&self) -> &HashMap<u32, Vec<u32>> {
        self.calls.get_or_init(|| {
            let mut map: HashMap<u32, Vec<u32>> = HashMap::new();
            let text = self.text_bytes();
            let t0 = self.text.0;
            let mut i = 0;
            while i + 5 <= text.len() {
                if matches!(text[i], 0xE8 | 0xE9) {
                    let rel = i32::from_le_bytes(text[i + 1..i + 5].try_into().unwrap());
                    let at = t0 + i as u32;
                    let target = (at as i64 + 5 + rel as i64) as u32;
                    if self.is_start(target)
                        && let Some(f) = self.func(at)
                        && f.0 != target
                    {
                        map.entry(f.0).or_default().push(target);
                    }
                }
                i += 1;
            }
            for v in map.values_mut() {
                v.sort_unstable();
                v.dedup();
            }
            map
        })
    }
    pub fn calls(&self, f: u32) -> &[u32] {
        self.call_map().get(&f).map_or(&[], Vec::as_slice)
    }
    /// Functions calling `g` directly.
    pub fn callers(&self, g: u32) -> Vec<u32> {
        let mut out: Vec<u32> = self
            .call_map()
            .iter()
            .filter(|(_, v)| v.contains(&g))
            .map(|(f, _)| *f)
            .collect();
        out.sort_unstable();
        out
    }
    /// `f` calls `g` directly or through one function in between.
    pub fn reaches(&self, f: u32, g: u32) -> bool {
        self.calls(f)
            .iter()
            .any(|&c| c == g || self.calls(c).contains(&g))
    }

    /// Functions reading or writing `[reg + disp]` with a 32-bit `disp`.
    pub fn uses(&self, disp: u32) -> BTreeSet<u32> {
        let text = self.text_bytes();
        let mut out = BTreeSet::new();
        for p in find_all(text, &disp.to_le_bytes()) {
            let modrm = |b: u8| b >> 6 == 2;
            let direct = p >= 1 && modrm(text[p - 1]) && text[p - 1] & 7 != 4;
            let sib = p >= 2 && modrm(text[p - 2]) && text[p - 2] & 7 == 4;
            if (direct || sib)
                && let Some(f) = self.func(self.text.0 + p as u32)
            {
                out.insert(f.0);
            }
        }
        out
    }

    /// Functions with `cmp byte ptr [reg + disp8], 0`.
    pub fn compares_zero(&self, disp: u32) -> BTreeSet<u32> {
        let text = self.text_bytes();
        let mut out = BTreeSet::new();
        let Ok(d) = u8::try_from(disp) else {
            return out;
        };
        for p in find_all(text, &[d, 0]) {
            if p >= 2
                && text[p - 2] == 0x80
                && (0x78..=0x7F).contains(&text[p - 1])
                && text[p - 1] != 0x7C
                && let Some(f) = self.func(self.text.0 + p as u32)
            {
                out.insert(f.0);
            }
        }
        out
    }

    /// Whether function `f` uses `[reg + disp]` (8- or 32-bit `disp`).
    pub fn touches(&self, f: u32, disp: u32) -> bool {
        let b = self.body(f);
        if disp < 0x80 {
            b.windows(2)
                .any(|w| w[0] >> 6 == 1 && w[0] & 7 != 4 && u32::from(w[1]) == disp)
                || b.windows(3)
                    .any(|w| w[0] >> 6 == 1 && w[0] & 7 == 4 && u32::from(w[2]) == disp)
        } else {
            let d = disp.to_le_bytes();
            b.windows(5).any(|w| w[0] >> 6 == 2 && w[1..] == d)
        }
    }

    /// The RVA of the first NUL-ended string `s` in a data section.
    fn string(&self, s: &[u8]) -> Option<u32> {
        for sec in self.sections.iter().filter(|s| s.name != ".text") {
            let start = sec.raw as usize;
            let end = (start + sec.size as usize).min(self.data.len());
            let hay = &self.data[start..end];
            for p in find_all(hay, s) {
                let nul = hay.get(p + s.len()) == Some(&0);
                let before = p == 0 || hay[p - 1] == 0 || s.first() != Some(&b'U');
                if nul && before {
                    return Some(sec.rva + p as u32);
                }
            }
        }
        None
    }

    /// Functions referring to each target RIP-relatively, one pass.
    fn referrers(&self, targets: &[u32]) -> HashMap<u32, BTreeSet<u32>> {
        let want: HashSet<u32> = targets.iter().copied().collect();
        let text = self.text_bytes();
        let t0 = self.text.0 as i64;
        let mut out: HashMap<u32, BTreeSet<u32>> = HashMap::new();
        for p in 0..text.len().saturating_sub(4) {
            let disp = i32::from_le_bytes(text[p..p + 4].try_into().unwrap()) as i64;
            let target = t0 + p as i64 + 4 + disp;
            if (0..=u32::MAX as i64).contains(&target)
                && want.contains(&(target as u32))
                && let Some(f) = self.func(self.text.0 + p as u32)
            {
                out.entry(target as u32).or_default().insert(f.0);
            }
        }
        out
    }

    /// The field offset of reflected properties called `name`: every
    /// distinct offset, from the property parameter records (NameUTF8,
    /// RepNotify, …, offset). A bool's offset comes from its bit setter.
    pub fn property_offsets(&self, name: &str) -> BTreeSet<u32> {
        let mut out = BTreeSet::new();
        let mut needle = vec![0];
        needle.extend_from_slice(name.as_bytes());
        needle.push(0);
        let mut names = vec![];
        for p in find_all(&self.data, &needle) {
            if let Some(r) = self.rva_of(p + 1) {
                names.push(self.va(r));
            }
        }
        for va in names {
            for f in find_all(&self.data, &va.to_le_bytes()) {
                if u64_at(&self.data, f + 8) != Some(0) {
                    continue;
                }
                let generation = self.data.get(f + 24).map_or(0, |g| g & 0x3F);
                if generation == 12 {
                    // FBoolPropertyParams: find the setter among its words.
                    for k in (32..=80).step_by(8) {
                        let Some(ptr) = u64_at(&self.data, f + k) else {
                            continue;
                        };
                        let Some(code) = ptr
                            .checked_sub(self.base)
                            .and_then(|r| self.offset(r as u32))
                            .and_then(|o| self.data.get(o..o + 8))
                        else {
                            continue;
                        };
                        // mov byte ptr [rcx+disp8], 1 / [rcx+disp32], 1
                        // or byte ptr [rcx+disp8], mask (bitfields)
                        if code[0] == 0x80 && code[1] == 0x49 {
                            out.insert(u32::from(code[2]));
                            break;
                        }
                        if code[0] == 0xC6 && code[1] == 0x41 && code[3] == 1 {
                            out.insert(u32::from(code[2]));
                            break;
                        }
                        if code[0] == 0xC6 && code[1] == 0x81 && code[6] == 1 {
                            out.insert(u32_at(code, 2).unwrap_or(0));
                            break;
                        }
                    }
                } else if let Some(off) = u16_at(&self.data, f + 56) {
                    out.insert(u32::from(off));
                }
            }
        }
        out
    }

    fn property(&self, name: &str) -> Result<u32> {
        let found = self.property_offsets(name);
        match found.len() {
            0 => bail!("{name} の位置が見つかりません"),
            1 => Ok(*found.first().unwrap()),
            _ => bail!("{name} の位置が 1 つに決まりません（{found:x?}）"),
        }
    }
}

/// What the executable shows for one ledger entry: what was found, or
/// why it was not.
pub type Check = std::result::Result<String, String>;

/// The checks, by ledger key.
pub fn checks(exe: &Exe) -> BTreeMap<String, Check> {
    let mut out = BTreeMap::new();
    let found = Found::find(exe);
    let mut put = |key: &str, c: Result<String>| {
        out.insert(key.to_owned(), c.map_err(|e| format!("{e:#}")));
    };
    let need = || -> Result<&Found> { found.as_ref().map_err(|e| anyhow::anyhow!("{e:#}")) };
    put("mutation-target", need().and_then(|f| f.target(exe)));
    put("mutation-draw", need().and_then(|f| f.draw(exe)));
    put("nearest-rank", need().and_then(|f| f.nearest(exe)));
    put("mutation-alpha", need().and_then(|f| f.alpha(exe)));
    put("breed-alpha", need().and_then(|f| f.breed_alpha(exe)));
    put("special", need().and_then(|f| f.special(exe)));
    put("mutation-talent", need().and_then(|f| f.talent(exe)));
    put("mutation-passives", need().and_then(|f| f.passives(exe)));
    put("mutation-rate", need().and_then(|f| f.rate(exe)));
    out
}

const SETTING: [&str; 9] = [
    "Combi_BossPalRate",
    "Combi_MutationRate",
    "Combi_MutationRankCoefficient",
    "Combi_MutationRankDiffPenalty",
    "Combi_MutationRandomCoefficient",
    "Combi_MutationMinTalent",
    "Combi_MutationInitialRank",
    "Combi_SpecialMutationRate",
    "Combi_SpecialMutationCombiRankThreshold",
];
const RARE: &str = "UPalDatabaseCharacterParameter::FindRarePalNameByNomalName";
const BOSS: &str = "UPalDatabaseCharacterParameter::FindBossPalNameByCharacterID";

/// The functions the checks look at, found again in this build.
struct Found {
    offsets: HashMap<&'static str, u32>,
    breed: u32,
    mutation: u32,
    rare: u32,
    boss: u32,
}

impl Found {
    fn find(exe: &Exe) -> Result<Self> {
        let mut offsets = HashMap::new();
        for name in SETTING {
            offsets.insert(name, exe.property(name)?);
        }
        let off = |n: &str| offsets[n];
        // The mutation child reads the mutation settings; the breeding
        // child reads the boss-birth rate and calls it.
        let mut mutation: BTreeSet<u32> = exe.uses(off("Combi_MutationRankCoefficient"));
        for n in [
            "Combi_MutationRandomCoefficient",
            "Combi_MutationMinTalent",
            "Combi_SpecialMutationRate",
            "Combi_SpecialMutationCombiRankThreshold",
        ] {
            let more = exe.uses(off(n));
            mutation.retain(|f| more.contains(f));
        }
        let boss_rate = exe.uses(off("Combi_BossPalRate"));
        let pairs: Vec<(u32, u32)> = boss_rate
            .iter()
            .flat_map(|&b| {
                mutation
                    .iter()
                    .filter(move |&&m| exe.calls(b).contains(&m))
                    .map(move |&m| (b, m))
            })
            .collect();
        let [(breed, mutation)] = pairs[..] else {
            bail!(
                "配合の子と突然変異の子の関数が 1 組に決まりません（{} 組）",
                pairs.len()
            );
        };
        let (rare_s, boss_s) = (
            exe.string(RARE.as_bytes())
                .context("FindRarePalNameByNomalName の名前が見つかりません")?,
            exe.string(BOSS.as_bytes())
                .context("FindBossPalNameByCharacterID の名前が見つかりません")?,
        );
        let refs = exe.referrers(&[rare_s, boss_s]);
        let one = |s: u32, what: &str| -> Result<u32> {
            let set = refs.get(&s).cloned().unwrap_or_default();
            match set.len() {
                1 => Ok(*set.first().unwrap()),
                n => bail!("{what} の関数が 1 つに決まりません（{n} 件）"),
            }
        };
        Ok(Self {
            rare: one(rare_s, "FindRarePalNameByNomalName")?,
            boss: one(boss_s, "FindBossPalNameByCharacterID")?,
            offsets,
            breed,
            mutation,
        })
    }

    fn at(&self, exe: &Exe, f: u32) -> String {
        format!("0x{:X}", exe.va(f))
    }

    fn off(&self, n: &str) -> u32 {
        self.offsets[n]
    }

    /// The nearest-rank search: the mutation child's callee that reads
    /// CombiRank and CombiDuplicatePriority and that ordinary breeding
    /// does not call.
    fn nearest_fn(&self, exe: &Exe) -> Result<(u32, u32, u32)> {
        let rank = exe.property("CombiRank")?;
        let priority = exe.property("CombiDuplicatePriority")?;
        let ordinary = exe.calls(self.breed);
        let found: Vec<u32> = exe
            .calls(self.mutation)
            .iter()
            .copied()
            .filter(|c| !ordinary.contains(c))
            .filter(|&c| exe.touches(c, rank) && exe.touches(c, priority))
            .collect();
        match found[..] {
            [f] => Ok((f, rank, priority)),
            _ => bail!(
                "配合ランクが最も近い子を探す関数が 1 つに決まりません（候補 {} 件）",
                found.len()
            ),
        }
    }

    fn target(&self, exe: &Exe) -> Result<String> {
        for n in [
            "Combi_MutationRankCoefficient",
            "Combi_MutationRankDiffPenalty",
            "Combi_MutationRandomCoefficient",
        ] {
            ensure!(
                exe.touches(self.mutation, self.off(n)),
                "突然変異の子の関数が {n} を読んでいません"
            );
        }
        Ok(format!(
            "{}: RankCoefficient +0x{:X}, RankDiffPenalty +0x{:X}, RandomCoefficient +0x{:X}",
            self.at(exe, self.mutation),
            self.off("Combi_MutationRankCoefficient"),
            self.off("Combi_MutationRankDiffPenalty"),
            self.off("Combi_MutationRandomCoefficient")
        ))
    }

    fn draw(&self, exe: &Exe) -> Result<String> {
        let b = exe.body(self.mutation);
        ensure!(
            b.windows(5).any(|w| w == [0x25, 0xFF, 0x7F, 0, 0]),
            "突然変異の子の関数に rand() & 0x7FFF がありません"
        );
        Ok(format!("{}: rand() & 0x7FFF", self.at(exe, self.mutation)))
    }

    fn nearest(&self, exe: &Exe) -> Result<String> {
        let (f, rank, priority) = self.nearest_fn(exe)?;
        for n in ["IsBoss", "IgnoreCombi"] {
            let offs: Vec<u32> = exe
                .property_offsets(n)
                .into_iter()
                .filter(|&o| o > 0x40)
                .collect();
            ensure!(
                offs.iter().any(|&o| exe.touches(f, o)),
                "最も近い子を探す関数が {n} を読んでいません"
            );
        }
        Ok(format!(
            "{}: CombiRank +0x{rank:X}, CombiDuplicatePriority +0x{priority:X}, IsBoss, IgnoreCombi",
            self.at(exe, f)
        ))
    }

    fn alpha(&self, exe: &Exe) -> Result<String> {
        let bgm = exe.property("BattleBGM")?;
        let tribe = exe.property("Tribe")?;
        ensure!(
            exe.touches(self.rare, bgm) && exe.touches(self.rare, tribe),
            "FindRarePalNameByNomalName が Tribe・BattleBGM を読んでいません"
        );
        for n in ["IsBoss", "IsTowerBoss", "IsRaidBoss"] {
            for off in exe.property_offsets(n) {
                if off > 0x40 {
                    ensure!(
                        exe.touches(self.rare, off),
                        "FindRarePalNameByNomalName が {n}（+0x{off:X}）を読んでいません"
                    );
                }
            }
        }
        ensure!(
            exe.reaches(self.mutation, self.rare),
            "突然変異の子の関数が FindRarePalNameByNomalName を呼んでいません"
        );
        Ok(format!(
            "FindRarePalNameByNomalName {}: Tribe +0x{tribe:X}, BattleBGM +0x{bgm:X}; called from {}",
            self.at(exe, self.rare),
            self.at(exe, self.mutation)
        ))
    }

    fn breed_alpha(&self, exe: &Exe) -> Result<String> {
        ensure!(
            exe.reaches(self.breed, self.rare),
            "配合の子の関数が FindRarePalNameByNomalName を呼んでいません"
        );
        Ok(format!(
            "{}: Combi_BossPalRate +0x{:X}, calls FindRarePalNameByNomalName",
            self.at(exe, self.breed),
            self.off("Combi_BossPalRate")
        ))
    }

    fn special(&self, exe: &Exe) -> Result<String> {
        let boss = exe
            .string(
                &"BOSS_"
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>(),
            )
            .context("\"BOSS_\" の文字列が見つかりません")?;
        let refs = exe.referrers(&[boss]);
        ensure!(
            refs.get(&boss).is_some_and(|s| s.contains(&self.boss)),
            "FindBossPalNameByCharacterID が \"BOSS_\" を使っていません"
        );
        ensure!(
            exe.reaches(self.mutation, self.boss),
            "突然変異の子の関数が FindBossPalNameByCharacterID を呼んでいません"
        );
        for n in [
            "Combi_SpecialMutationRate",
            "Combi_SpecialMutationCombiRankThreshold",
        ] {
            ensure!(
                exe.touches(self.mutation, self.off(n)),
                "突然変異の子の関数が {n} を読んでいません"
            );
        }
        Ok(format!(
            "{}: SpecialMutationRate +0x{:X}, threshold +0x{:X}, calls FindBossPalNameByCharacterID {} (\"BOSS_\")",
            self.at(exe, self.mutation),
            self.off("Combi_SpecialMutationRate"),
            self.off("Combi_SpecialMutationCombiRankThreshold"),
            self.at(exe, self.boss)
        ))
    }

    fn talent(&self, exe: &Exe) -> Result<String> {
        for n in ["Combi_MutationMinTalent", "Combi_MutationInitialRank"] {
            ensure!(
                exe.touches(self.mutation, self.off(n)),
                "突然変異の子の関数が {n} を読んでいません"
            );
        }
        Ok(format!(
            "{}: MinTalent +0x{:X}, InitialRank +0x{:X}",
            self.at(exe, self.mutation),
            self.off("Combi_MutationMinTalent"),
            self.off("Combi_MutationInitialRank")
        ))
    }

    fn passives(&self, exe: &Exe) -> Result<String> {
        let flags: Vec<u32> = ["AddPal", "AddRarePal", "AddWorldTreePal", "AddMutationPal"]
            .iter()
            .map(|n| {
                exe.property_offsets(n)
                    .into_iter()
                    .find(|&o| o > 8)
                    .with_context(|| format!("{n} の位置が見つかりません"))
            })
            .collect::<Result<_>>()?;
        let weight = exe.property("LotteryWeight")?;
        // The pool builder compares every flag of a passive row with 0;
        // it fills one pool field per flag. The mutation child picks from
        // two of those pools through two small wrappers.
        let mut builders = exe.compares_zero(flags[0]);
        for &o in &flags[1..] {
            let more = exe.compares_zero(o);
            builders.retain(|f| more.contains(f));
        }
        builders.retain(|&f| exe.touches(f, weight));
        let [builder] = builders.iter().copied().collect::<Vec<_>>()[..] else {
            bail!(
                "パッシブの抽選対象を作る関数が 1 つに決まりません（{} 件）",
                builders.len()
            );
        };
        let b = exe.body(builder);
        let pools: BTreeSet<u32> = b
            .windows(7)
            .filter(|w| w[1] == 0x8D && w[2] >> 6 == 2 && w[2] & 7 != 4)
            .filter_map(|w| u32_at(w, 3))
            .filter(|d| (0x100..0x1000).contains(d))
            .collect();
        // Wrappers: tiny callees on one pool each, calling the same pick.
        let mut by_pick: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        for &c in exe.calls(self.mutation) {
            if exe.body(c).len() >= 0x80 {
                continue;
            }
            let used: Vec<u32> = pools
                .iter()
                .copied()
                .filter(|&d| exe.touches(c, d))
                .collect();
            // A wrapper passes its pool and that pool's weight table: the
            // pool is the lower field.
            if let Some(&d) = used.first() {
                for &pick in exe.calls(c) {
                    by_pick.entry(pick).or_default().insert(d);
                }
            }
        }
        let distinct = by_pick
            .into_values()
            .max_by_key(BTreeSet::len)
            .unwrap_or_default();
        ensure!(
            distinct.len() >= 2,
            "突然変異の子の関数がパッシブの抽選対象を 2 つ使っていません（{} 個）",
            distinct.len()
        );
        Ok(format!(
            "pools {}: flags +0x{:X}/+0x{:X}/+0x{:X}/+0x{:X}; {} picks from {}",
            self.at(exe, builder),
            flags[0],
            flags[1],
            flags[2],
            flags[3],
            self.at(exe, self.mutation),
            distinct
                .iter()
                .map(|d| format!("+0x{d:X}"))
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }

    fn rate(&self, exe: &Exe) -> Result<String> {
        // The egg is decided before the child: a caller of the breeding
        // child, one or two levels up, reads the rate itself or through
        // one function.
        let rate = self.off("Combi_MutationRate");
        let users = exe.uses(rate);
        let reads = |f: u32| users.contains(&f) || exe.calls(f).iter().any(|c| users.contains(c));
        let mut up: Vec<u32> = exe.callers(self.breed);
        up.extend(up.clone().into_iter().flat_map(|c| exe.callers(c)));
        let found: Vec<String> = up
            .into_iter()
            .filter(|&f| reads(f))
            .map(|f| self.at(exe, f))
            .collect();
        ensure!(
            !found.is_empty(),
            "配合の子を呼ぶ関数が Combi_MutationRate（+0x{rate:X}）を読んでいません"
        );
        Ok(format!(
            "{} calls {}: Combi_MutationRate +0x{rate:X}",
            found.join(", "),
            self.at(exe, self.breed)
        ))
    }
}

impl Exe {}

#[cfg(test)]
#[test]
fn incomplete_sections_and_out_of_range_functions_are_rejected() {
    let mut d = vec![0u8; 384];
    d[..2].copy_from_slice(b"MZ");
    d[60] = 64;
    d[64..68].copy_from_slice(b"PE\0\0");
    d[70] = 2;
    d[84] = 64;
    d[88..90].copy_from_slice(&0x20bu16.to_le_bytes());
    for (at, name, pos) in [(152, ".text", 240), (192, ".pdata", 252)] {
        d[at..at + name.len()].copy_from_slice(name.as_bytes());
        d[at + 12] = pos;
        d[at + 16] = 12;
        d[at + 20] = pos;
    }
    d[252] = 240;
    d[256] = 252;
    assert!(Exe::parse(d.clone()).is_ok());
    assert!(Exe::parse(d[..212].to_vec()).is_err());
    d[256] = 253;
    assert!(Exe::parse(d.clone()).is_err());
    d[256] = 252;
    d[173] = 2;
    assert!(Exe::parse(d).is_err());
}
