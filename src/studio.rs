//! Read-only indexes and typed proposals shared by the native workspace.
//! Proposals carry neither executable commands nor serialized save blobs.
use crate::{
    gate::{Game, Mode, WORK_LABELS, cheat_only},
    preset::Preset,
    save::{
        Location, Pal, Stats, World,
        settings::{Changes, Control, Setting},
        transfer::Generate,
    },
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
pub type Edits = BTreeMap<usize, Stats>;
fn slot_domain(p: &Pal) -> u8 {
    match p.location {
        Location::Global => 1,
        Location::Dimension => 2,
        _ => 0,
    }
}
// The world and every player's dimensional store share the same ID
// namespace. Global copies have their own. Comparison still needs the
// specific storage domain to decide whether a row is editable.
fn audit_key(location: Location, id: String) -> (bool, String) {
    (location == Location::Global, id)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    Normal,
    Conditional,
    Unknown,
    Extended,
    External,
    Invalid,
}
impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "正規",
            Self::Conditional => "条件付き",
            Self::Unknown => "未確認",
            Self::Extended => "拡張",
            Self::External => "MOD / ?",
            Self::Invalid => "不整合",
        }
    }
}
pub fn verdict(g: &Game, w: &World, i: usize, st: &Stats) -> Verdict {
    let p = &w.pals[i];
    if st.passives.iter().any(|k| !g.learn.passives.contains(k))
        || st
            .learned
            .iter()
            .chain(&st.equipped)
            .any(|k| !g.learn.actions.contains(k))
        || (g.growth(p).is_none() && !g.learn.is_human(&p.id))
    {
        return if w.modded {
            Verdict::External
        } else {
            Verdict::Unknown
        };
    }
    if cheat_only(p) {
        return Verdict::Extended;
    }
    if !g.supported() || !g.acquisition().available(&p.id, p.npc.as_deref()) {
        return Verdict::Unknown;
    }
    let report = g.audit(p, st);
    if !report.issues.is_empty() {
        if g.validate_change(w, i, st, Mode::Normal).is_err()
            && g.validate_change(w, i, st, Mode::Cheat).is_ok()
        {
            return Verdict::Extended;
        }
        if g.unresolved_source(p, st) {
            return Verdict::Unknown;
        }
        return Verdict::Invalid;
    }
    if g.conditional_source(p, st) {
        Verdict::Conditional
    } else {
        Verdict::Normal
    }
}

#[derive(Default, Serialize)]
pub struct Health {
    pub revision: u32,
    pub extra_paks: usize,
    pub unparsed: usize,
    pub base_tables: usize,
    pub overrides: usize,
    pub additions: usize,
    pub blocked_domains: usize,
    #[serde(skip)]
    pub tables: Vec<(bool, String)>,
    #[serde(skip)]
    pub domains: Vec<(String, String, usize, usize)>,
    pub files: usize,
    pub players: usize,
    pub pals: usize,
    pub modded: bool,
    pub compatible: bool,
    pub unreadable: usize,
    pub disconnected: usize,
    pub unassigned: usize,
    pub repeated_ids: usize,
    pub repeated_slots: usize,
    pub outside: usize,
    pub unknown_owners: usize,
    pub missing_assets: usize,
    pub verdicts: [usize; 6],
    #[serde(skip)]
    pub flags: BTreeMap<usize, Vec<&'static str>>,
}
impl Health {
    pub fn scan(g: &Game, w: &World, edits: &Edits) -> Self {
        let packs = g.assets.extra_tables();
        let mut out = Self {
            extra_paks: packs.packs,
            unparsed: packs.unknown,
            base_tables: packs.base,
            overrides: packs.overlaps.len(),
            additions: packs.additions.len(),
            tables: packs
                .overlaps
                .into_iter()
                .map(|k| (true, k))
                .chain(packs.additions.into_iter().map(|k| (false, k)))
                .collect(),
            revision: w.revision,
            files: w.file_sizes().len(),
            players: w.players.len(),
            pals: w.pals.len(),
            modded: w.modded,
            compatible: g.supported(),
            unreadable: w.stores().iter().filter(|s| s.problem.is_some()).count(),
            disconnected: w.missing_containers().len(),
            missing_assets: w
                .pals
                .iter()
                .filter(|p| g.assets.character(&p.id, p.npc.as_deref()).is_none())
                .count(),
            ..Self::default()
        };
        let mut ids = BTreeMap::new();
        let mut slots = BTreeMap::new();
        for (i, p) in w.pals.iter().enumerate() {
            let mut flag = |j, k| out.flags.entry(j).or_default().push(k);
            if let Some(j) = ids.insert(audit_key(p.location, p.selection_id()), i) {
                out.repeated_ids += 1;
                flag(i, "個体ID");
                flag(j, "個体ID")
            }
            if p.location == Location::Other {
                out.unassigned += 1;
                flag(i, "未割り当て")
            } else {
                if let Some(j) = slots.insert((p.location, p.player, p.slot), i) {
                    out.repeated_slots += 1;
                    flag(j, "スロット");
                    flag(i, "スロット")
                }
                if p.slot == 0
                    || w.slot_count(p.location, p.player.unwrap_or(0))
                        .is_some_and(|capacity| p.slot as usize > capacity)
                {
                    flag(i, "容量");
                    out.outside += 1;
                }
                if p.player.is_some_and(|n| n >= w.players.len())
                    || (p.player.is_none()
                        && matches!(
                            p.location,
                            Location::Box | Location::Party | Location::Dimension
                        ))
                {
                    out.unknown_owners += 1;
                    flag(i, "所有者")
                }
            }
            let v = verdict(g, w, i, edits.get(&i).unwrap_or(&p.stats));
            out.verdicts[v as usize] += 1;
            if v >= Verdict::Unknown {
                flag(i, v.label())
            }
        }
        out
    }
    pub fn inspect_domains(&mut self, w: &World, g: &Game, player: usize, mode: Mode) {
        let Ok(fields) = w.settings(player, g, mode) else {
            self.blocked_domains = usize::from(!w.global_only());
            return;
        };
        let mut sections: BTreeMap<String, (String, usize, usize)> = BTreeMap::new();
        for f in &fields {
            let domain = f.key.split('/').next().unwrap_or_default().to_owned();
            let values = sections.entry(domain).or_default();
            if f.key.ends_with("/error") {
                self.blocked_domains += 1;
                values.0 = f.name.clone();
                continue;
            }
            if values.0.is_empty() {
                values.0 = f.section.clone()
            }
            values.1 += usize::from(!matches!(f.control, Control::ReadOnly));
            values.2 += 1;
        }
        self.domains = sections
            .into_iter()
            .map(|(k, (name, enabled, total))| (k, name, enabled, total))
            .collect();
    }
    /// Count-only allowlist. Never serialize diagnostics, names, ids, paths or hashes.
    pub fn export(&self, path: &std::path::Path) -> Result<()> {
        crate::write_json(path, &serde_json::to_vec_pretty(self)?)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BatchOp {
    Transfer(usize, u8),
    Iv,
    Work,
    Add,
    Replace,
    Remove,
    Forget,
    Name,
    Repair,
    Experience,
    Rank,
}
#[derive(Clone)]
pub struct Batch {
    pub kind: BatchOp,
    pub arg: String,
}
#[derive(PartialEq, Eq)]
pub enum Outcome {
    Ready(Box<Stats>),
    Same,
    Locked,
    ReadOnly,
    Blocked(String),
}
fn skill(g: &Game, word: &str, passive: bool) -> Result<String> {
    let word = word.trim();
    let pool = if passive {
        &g.learn.passives
    } else {
        &g.learn.actions
    };
    if pool.contains(word) {
        return Ok(word.into());
    }
    let mut hits = pool
        .iter()
        .filter(|s| s.eq_ignore_ascii_case(word) || g.name(s, passive).eq_ignore_ascii_case(word));
    let k = hits.next().context("該当なし")?;
    ensure!(hits.next().is_none(), "ID");
    Ok(k.clone())
}
impl Batch {
    fn candidate(
        &self,
        g: &Game,
        p: &Pal,
        st: &Stats,
        n: usize,
        source: Option<&Stats>,
    ) -> Result<Stats> {
        let mut v = st.clone();
        let arg = self.arg.trim();
        match self.kind {
            BatchOp::Transfer(_, mask) => {
                let source = source.context("要確認")?;
                anyhow::ensure!(mask > 0 && mask <= 31, "要確認");
                if mask & 1 != 0 {
                    v.passives.clone_from(&source.passives);
                }
                if mask & 2 != 0 {
                    v.equipped.clone_from(&source.equipped);
                    v.learned.clone_from(&source.learned);
                }
                if mask & 4 != 0 {
                    v.iv = source.iv;
                }
                if mask & 8 != 0 {
                    v.training.souls = source.training.souls;
                }
                if mask & 16 != 0 {
                    v.training.work.clone_from(&source.training.work);
                }
            }
            BatchOp::Iv => {
                let limit = if arg.is_empty() {
                    90
                } else {
                    arg.parse::<u8>()
                        .ok()
                        .filter(|x| *x <= 100)
                        .context("0–100")?
                };
                for x in &mut v.iv {
                    if x.unwrap_or(0) < limit {
                        *x = Some(100)
                    }
                }
            }
            BatchOp::Work => {
                v.training.work = g.max_native_work(p, &v.training).context("作業適性")?
            }
            BatchOp::Add => {
                let id = skill(g, arg, true)?;
                if !v.passives.contains(&id) {
                    v.passives.push(id)
                }
            }
            BatchOp::Replace => {
                let (a, b) = arg.split_once('>').context("A > B")?;
                let id = skill(g, a, true)?;
                if let Some(x) = v.passives.iter_mut().find(|x| **x == id) {
                    *x = skill(g, b, true)?;
                }
            }
            BatchOp::Remove => {
                let id = skill(g, arg, true)?;
                v.passives.retain(|x| *x != id)
            }
            BatchOp::Forget => {
                let id = skill(g, arg, false)?;
                v.equipped.retain(|x| *x != id);
                v.learned.retain(|x| *x != id)
            }
            BatchOp::Name => {
                ensure!(!arg.is_empty(), "ニックネーム");
                v.training.nickname = format!("{arg}{n:02}")
            }
            BatchOp::Repair => v = g.repair(p, st).0,
            BatchOp::Rank => {
                if v.training.rank == 5 {
                    v.training.progress = 0
                }
            }
            BatchOp::Experience => {
                let level = st.level.unwrap_or(1);
                let low = *g
                    .learn
                    .exp
                    .get(&level)
                    .context("経験値表を確認できません")?;
                let high = if level == crate::gate::PAL_LEVEL_LIMIT {
                    i64::MAX
                } else {
                    level
                        .checked_add(1)
                        .and_then(|n| g.learn.exp.get(&n))
                        .and_then(|x| x.checked_sub(1))
                        .filter(|&x| x >= low)
                        .context("経験値表を確認できません")?
                };
                let old = v.exp.unwrap_or_default();
                let new = old.clamp(low, high);
                if new != old {
                    v.exp = Some(new)
                }
            }
        }
        Ok(v)
    }
    pub fn preview(
        &self,
        g: &Game,
        w: &World,
        edits: &Edits,
        scope: &Scope,
        selected: &[usize],
    ) -> Vec<(usize, Outcome)> {
        let mut n = 1;
        selected
            .iter()
            .copied()
            .filter(|&i| i < w.pals.len())
            .map(|i| {
                let p = &w.pals[i];
                let st = edits.get(&i).unwrap_or(&p.stats);
                let decision = (|| -> Result<Outcome> {
                    if scope.protected.contains(&i) {
                        return Ok(Outcome::Locked);
                    }
                    if !w.may_edit(scope.player, p) {
                        return Ok(Outcome::ReadOnly);
                    }
                    let source = match self.kind {
                        BatchOp::Transfer(index, _) => w
                            .pals
                            .get(index)
                            .map(|pal| edits.get(&index).unwrap_or(&pal.stats)),
                        _ => None,
                    };
                    let next = self.candidate(g, p, st, n, source)?;
                    if next == *st {
                        return Ok(Outcome::Same);
                    }
                    g.validate_change(w, i, &next, scope.mode)?;
                    if scope.mode == Mode::Normal {
                        let before = g.audit(p, st);
                        if let Some(e) = g
                            .audit(p, &next)
                            .issues
                            .into_iter()
                            .find(|e| !before.issues.contains(e))
                        {
                            return Err(anyhow::anyhow!(e));
                        }
                    }
                    n += 1;
                    Ok(Outcome::Ready(Box::new(next)))
                })()
                .unwrap_or_else(|e| Outcome::Blocked(e.to_string()));
                (i, decision)
            })
            .collect()
    }
}
pub struct Scope {
    pub player: usize,
    pub protected: BTreeSet<usize>,
    pub mode: Mode,
}
impl Scope {
    pub fn free(&self, w: &World, i: usize) -> bool {
        w.pals
            .get(i)
            .is_some_and(|p| w.may_edit(self.player, p) && !self.protected.contains(&i))
    }
}
/// Expandable preview attached to a selection, never trusted input.
pub enum Restore {
    Stats(usize, Box<Stats>),
    Build(Generate, Box<Preset>),
    Fields(Changes),
    ReadOnly,
}
pub struct Difference {
    pub group: &'static str,
    pub name: String,
    pub detail: String,
    pub focus: Option<usize>,
    pub action: Restore,
}
impl Restore {
    pub fn apply(
        &self,
        g: &Game,
        w: &World,
        edits: &Edits,
        scope: &Scope,
    ) -> Result<(World, Option<usize>)> {
        let mode = scope.mode;
        match self {
            Self::Stats(i, v) => {
                ensure!(scope.free(w, *i), "保護");
                g.validate_change(w, *i, v, mode)?;
                let mut changes = edits.clone();
                changes.insert(*i, (**v).clone());
                let k = w.pal_key(&w.pals[*i]);
                let next = w.materialize(g, mode, &changes)?;
                let focus = next.find_pal(k).context("個体ID")?;
                Ok((next, Some(focus)))
            }
            Self::Build(req, build) => {
                ensure!(req.player == scope.player, "所有者");
                w.generate_with_preset(g, mode, edits, req.clone(), Some(build))
            }
            Self::Fields(c) => Ok((
                w.materialize(g, mode, edits)?
                    .configure(scope.player, g, mode, c)?,
                None,
            )),
            Self::ReadOnly => anyhow::bail!("読み取り専用"),
        }
    }
}
fn appearance(k: &str) -> bool {
    matches!(
        k.split('/').nth(1),
        Some(
            "VoiceID"
                | "BodyMeshName"
                | "HeadMeshName"
                | "HairMeshName"
                | "EyeMaterialName"
                | "ArmVolume"
                | "TorsoVolume"
                | "LegVolume"
                | "HairColor"
                | "EyeColor"
                | "BrowColor"
                | "BodyColor"
                | "BodySubsurfaceColor"
        )
    )
}
fn group_key(k: &str) -> (&'static str, &str) {
    if k.starts_with("inventory/bag/") {
        ("持ち物", k.rsplit_once('/').unwrap().0)
    } else if k.starts_with("player/") && appearance(k) {
        ("外見", k)
    } else if k.starts_with("exploration/options/") {
        ("ワールド設定", k)
    } else {
        ("その他", k.split('/').next().unwrap_or(k))
    }
}
pub fn stat_diff(g: &Game, a: &Stats, b: &Stats) -> String {
    let mut lines = vec![];
    macro_rules! show {
        ($name:expr,$v:expr,$x:expr) => {
            if $v != $x {
                lines.push(format!("{} {:?} → {:?}", crate::i18n::text($name), $v, $x));
            }
        };
    }
    show!("Lv.", a.level.unwrap_or(1), b.level.unwrap_or(1));
    show!(
        "個体値",
        a.iv.map(Option::unwrap_or_default),
        b.iv.map(Option::unwrap_or_default)
    );
    for (pass, tag, list, new) in [
        (true, "パッシブ", &a.passives, &b.passives),
        (false, "習得技", &a.learned, &b.learned),
        (false, "装備技", &a.equipped, &b.equipped),
    ] {
        if list != new {
            let names = |v: &[String]| {
                v.iter()
                    .map(|k| g.name(k, pass))
                    .collect::<Vec<_>>()
                    .join(" / ")
            };
            lines.push(format!(
                "{} {} → {}",
                crate::i18n::text(tag),
                names(list),
                names(new)
            ))
        }
    }
    let (x, y) = (&a.training, &b.training);
    show!("ニックネーム", x.nickname, y.nickname);
    show!("性別", x.gender, y.gender);
    show!("濃縮", x.rank, y.rank);
    show!("パルソウル", x.souls, y.souls);
    show!("覚醒", x.awakened, y.awakened);
    show!("作業適性", x.work, y.work);
    show!("信頼度", x.friendship, y.friendship);
    show!("お気に入り", x.favorite, y.favorite);
    show!("EXP", a.exp.unwrap_or(0), b.exp.unwrap_or(0));
    show!("濃縮進捗", x.progress, y.progress);
    show!("封印", x.sealed, y.sealed);
    show!(
        "状態",
        (x.health, x.hunger, x.sick),
        (y.health, y.hunger, y.sick)
    );
    lines.join("  ·  ")
}

pub fn compare(
    g: &Game,
    w: &World,
    edits: &Edits,
    scope: &Scope,
    other: &World,
    source: usize,
    import: bool,
) -> Result<Vec<Difference>> {
    compare_snapshots(
        g,
        w,
        edits,
        scope,
        other,
        source,
        if import {
            Comparison::Import
        } else {
            Comparison::Restore
        },
    )
}

pub fn compare_draft(
    g: &Game,
    w: &World,
    edits: &Edits,
    scope: &Scope,
    other: &World,
    source: usize,
) -> Result<Vec<Difference>> {
    compare_snapshots(g, w, edits, scope, other, source, Comparison::Draft)
}

enum Comparison {
    Import,
    Restore,
    Draft,
}

fn comparison_slot(p: &Pal) -> String {
    let loc = match p.location {
        Location::Party => "手持ちパル".into(),
        Location::Box => "パルボックス".into(),
        Location::Camp(i) => format!("拠点 {i}"),
        Location::Other => "その他".into(),
        Location::Dimension => "パル次元ストレージ".into(),
        Location::Global => "グローバルパルボックス".into(),
    };
    format!("{} #{}", crate::i18n::text(&loc), p.slot)
}

fn compare_snapshots(
    g: &Game,
    w: &World,
    edits: &Edits,
    scope: &Scope,
    other: &World,
    source: usize,
    kind: Comparison,
) -> Result<Vec<Difference>> {
    let draft = matches!(kind, Comparison::Draft);
    let import = matches!(kind, Comparison::Import);
    let global_only = draft && other.global_only();
    let id = w.player_identity(scope.player);
    let src = other.player_identity(source);
    let same = id.is_some() && id == src;
    ensure!(global_only || import || same, "所有者");
    ensure!(global_only || source < other.players.len(), "プレイヤー");
    let mut result = vec![];
    // Both drafts and backup ZIPs may omit a storage domain.
    let mut omitted = [false; 3];
    if !import {
        let mut skip = |domain: usize, name: &str| {
            omitted[domain] = true;
            result.push(Difference {
                group: "確認できません",
                name: name.to_owned(),
                detail: "—".into(),
                focus: None,
                action: Restore::ReadOnly,
            });
        };
        if global_only && !w.global_only() {
            skip(0, "Level.sav");
        }
        for (domain, loc, label) in [
            (1, Location::Global, "GlobalPalStorage.sav"),
            (2, Location::Dimension, "*_dps.sav"),
        ] {
            let a = w.storage(loc, scope.player);
            let b = other.storage(loc, source);
            if a.is_some() != b.is_some() || a.into_iter().chain(b).any(|s| s.problem.is_some()) {
                skip(domain, label);
            }
        }
    }
    // Match editable records only in their own domain. An ID found
    // elsewhere is evidence against creating a copy, never proof that a
    // global entry and a world entry are the same editable individual.
    let index = |world: &World| {
        let mut ids = BTreeMap::<String, Vec<usize>>::new();
        for (i, p) in world.pals.iter().enumerate() {
            ids.entry(p.selection_id()).or_default().push(i);
        }
        ids
    };
    let all_local = index(w);
    let all_other = index(other);
    let mut relocated = BTreeSet::new();
    let uid = |p: &Pal| (slot_domain(p), p.selection_id());
    let eligible = |p: &Pal, n: usize| {
        !omitted[slot_domain(p) as usize]
            && (p.player == Some(n) || matches!(p.location, Location::Camp(_) | Location::Global))
    };
    let mut local = BTreeMap::new();
    let mut foreign = BTreeMap::new();
    for (i, p) in w
        .pals
        .iter()
        .enumerate()
        .filter(|(_, p)| eligible(p, scope.player))
    {
        local.entry(uid(p)).or_insert_with(Vec::new).push(i);
    }
    for p in other.pals.iter().filter(|p| eligible(p, source)) {
        *foreign.entry(uid(p)).or_insert(0) += 1;
    }
    let name = |p: &Pal| {
        g.assets
            .character(&p.id, p.npc.as_deref())
            .unwrap_or_else(|| p.id.clone())
    };
    for p in other.pals.iter().filter(|p| eligible(p, source)) {
        let matches = local.get(&uid(p)).map_or(&[][..], Vec::as_slice);
        let one = foreign[&uid(p)] == 1;
        let unique = one && matches.len() == 1;
        let label = format!("{}  #{}", name(p), p.slot);
        let mut d = Difference {
            group: "パル",
            name: label,
            detail: "—".into(),
            focus: None,
            action: Restore::ReadOnly,
        };
        if !import && unique {
            let i = matches[0];
            let current = &w.pals[i];
            let st = edits.get(&i).unwrap_or(&current.stats);
            d.focus = Some(i);
            if current.id == p.id && current.npc == p.npc && current.rare == p.rare {
                let moved = current.location != p.location || current.slot != p.slot;
                if *st == p.stats && !moved {
                    continue;
                }
                d.detail = stat_diff(g, st, &p.stats);
                if moved {
                    d.detail.push_str(&format!(
                        "  {} → {}",
                        comparison_slot(current),
                        comparison_slot(p)
                    ));
                }
                if !draft
                    && *st != p.stats
                    && scope.free(w, i)
                    && g.validate_change(w, i, &p.stats, scope.mode).is_ok()
                {
                    d.action = Restore::Stats(i, Box::new(p.stats.clone()))
                }
            } else {
                d.detail = format!("{} / {}", name(current), name(p))
            }
        } else if !import && let Some(ids) = all_local.get(&p.selection_id()) {
            d.group = "確認できません";
            if let [i] = ids.as_slice()
                && all_other[&p.selection_id()].len() == 1
                && eligible(&w.pals[*i], scope.player)
            {
                relocated.insert(*i);
                d.focus = Some(*i);
                d.group = "保管データ";
                d.detail = format!("{} → {}", comparison_slot(&w.pals[*i]), comparison_slot(p));
            }
        } else if !import && (omitted.iter().any(|&v| v) || all_other[&p.selection_id()].len() != 1)
        {
            d.group = "確認できません";
        } else if (matches.is_empty() || import) && one {
            d.group = if draft {
                "下書きと比較"
            } else {
                "保管データ"
            };
            d.detail = format!(
                "Lv.{}  ·  {}",
                p.stats.level.unwrap_or(1),
                p.stats
                    .passives
                    .iter()
                    .map(|s| g.name(s, true))
                    .collect::<Vec<_>>()
                    .join(" / ")
            );
            if !draft
                && p.npc.is_none()
                && !p.on_expedition
                && p.editable
                && !p.rare
                && other.may_edit(source, p)
            {
                let preset = Preset::capture(&p.id, &p.stats);
                d.group = "新規生成";
                d.action = Restore::Build(
                    Generate {
                        player: scope.player,
                        id: p.id.clone(),
                        npc: p.npc.clone(),
                        level: preset.level,
                        count: 1,
                        destination: Location::Box,
                        first: 0,
                    },
                    Box::new(preset),
                )
            }
        }
        result.push(d)
    }
    if !import {
        for (k, ids) in local {
            if !foreign.contains_key(&k) {
                for i in ids {
                    if relocated.contains(&i) {
                        continue;
                    }
                    let p = &w.pals[i];
                    result.push(Difference {
                        group: if all_other.contains_key(&p.selection_id())
                            || omitted.iter().any(|&v| v)
                        {
                            "確認できません"
                        } else {
                            "現在のみ"
                        },
                        name: name(p),
                        detail: format!("#{}", p.slot),
                        focus: Some(i),
                        action: Restore::ReadOnly,
                    })
                }
            }
        }
    }
    if !global_only {
        let current = w.settings(scope.player, g, scope.mode)?;
        let previous = other.settings(source, g, scope.mode)?;
        result.extend(field_diff(&current, &previous, import));
    }
    if draft {
        for change in &mut result {
            change.action = Restore::ReadOnly;
        }
    }
    Ok(result)
}
pub fn field_diff(current: &[Setting], other: &[Setting], import: bool) -> Vec<Difference> {
    let map = |f: &[Setting]| {
        f.iter()
            .enumerate()
            .map(|(i, v)| (v.key.clone(), i))
            .collect::<BTreeMap<_, _>>()
    };
    let left = map(current);
    let right = map(other);
    let mut slots: BTreeMap<(&str, &str), Vec<&str>> = BTreeMap::new();
    for key in left
        .keys()
        .chain(right.keys().filter(|k| !left.contains_key(*k)))
    {
        let group = group_key(key);
        if import && !matches!(group.0, "外見" | "ワールド設定") {
            continue;
        }
        slots.entry(group).or_default().push(key)
    }
    let mut result = vec![];
    for ((group, id), keys) in slots {
        let mut allowed = group != "その他";
        let mut fields = Changes::new();
        let mut detail = vec![];
        let mut name = String::new();
        for k in keys {
            let a = left.get(k).map(|&i| &current[i]);
            let b = right.get(k).map(|&i| &other[i]);
            if let Some(field) = a.or(b)
                && name.is_empty()
            {
                name = field.name.clone()
            }
            if k.ends_with("/view") {
                allowed = false
            }
            let old = a.map(|f| f.value.as_str());
            let new = b.map(|f| f.value.as_str());
            if old == new {
                continue;
            }
            if let (Some(field), Some(v)) = (a, new)
                && field.check(v).is_ok()
                && !matches!(field.control, Control::ReadOnly | Control::Fog(_))
            {
                fields.insert(k.to_owned(), v.into());
            } else {
                allowed = false
            }
            if group == "その他" {
                name = id.into();
                detail.push(String::new());
            } else {
                detail.push(format!("{} → {}", old.unwrap_or("—"), new.unwrap_or("—")))
            }
        }
        if detail.is_empty() {
            continue;
        }
        result.push(Difference {
            group,
            name,
            detail: if group == "その他" {
                format!("Δ {}", detail.len())
            } else {
                detail.join("  ·  ")
            },
            focus: None,
            action: if allowed && !fields.is_empty() {
                Restore::Fields(fields)
            } else {
                Restore::ReadOnly
            },
        });
    }
    result
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Collection {
    Iv,
    Young,
    Parents,
    Done,
    Duplicates,
    Merchants,
    Review,
    Donors,
    Protected,
}
impl Collection {
    pub fn label(self) -> &'static str {
        match self {
            Self::Iv => "IV ≥ 290",
            Self::Young => "未覚醒",
            Self::Parents => "配合候補",
            Self::Done => "育成済み",
            Self::Duplicates => "整理候補",
            Self::Merchants => "商人",
            Self::Review => "要確認",
            Self::Donors => "継承元",
            Self::Protected => "保護",
        }
    }
}
pub const BOXES: [Collection; 9] = [
    Collection::Iv,
    Collection::Young,
    Collection::Parents,
    Collection::Done,
    Collection::Duplicates,
    Collection::Merchants,
    Collection::Review,
    Collection::Donors,
    Collection::Protected,
];
fn dominates(a: &Stats, b: &Stats) -> bool {
    let (x, y) = (&a.training, &b.training);
    let covers = |list: &[String], want: &[String]| want.iter().all(|s| list.contains(s));
    let high = |l: &[u8], r: &[u8]| l.iter().zip(r).all(|(v, w)| v >= w);
    x.gender == y.gender
        && (x.awakened || !y.awakened)
        && x.sealed == y.sealed
        && (x.rank, x.progress) >= (y.rank, y.progress)
        && x.friendship >= y.friendship
        && a.level >= b.level
        && a.exp >= b.exp
        && high(&x.souls, &y.souls)
        && x.work.iter().zip(y.work).all(|(l, r)| *l >= r)
        && a.iv.iter().zip(b.iv).all(|(l, r)| *l >= r)
        && covers(&a.passives, &b.passives)
        && covers(&b.passives, &a.passives)
        && covers(&a.known_moves(), &b.known_moves())
}
pub fn collection(
    g: &Game,
    w: &World,
    edits: &Edits,
    scope: &Scope,
    c: Collection,
) -> Vec<(usize, Option<usize>)> {
    use Collection::*;
    let stats = |i: usize| edits.get(&i).unwrap_or(&w.pals[i].stats);
    let eligible =
        |p: &Pal| p.player.is_none_or(|n| n == scope.player) && p.location != Location::Other;
    let mut out = vec![];
    let mut groups = BTreeMap::new();
    let mut donors = BTreeMap::new();
    for (i, p) in w.pals.iter().enumerate().filter(|(_, p)| eligible(p)) {
        if matches!(c, Duplicates | Donors)
            && !g.learn.is_human(&p.id)
            && !matches!(p.location, Location::Global | Location::Dimension)
        {
            groups.entry(&p.id).or_insert_with(Vec::new).push(i);
            if scope.free(w, i) {
                let st = stats(i);
                for (pass, id) in st
                    .passives
                    .iter()
                    .map(|v| (true, v))
                    .chain(st.learned.iter().chain(&st.equipped).map(|v| (false, v)))
                {
                    donors
                        .entry((pass, id))
                        .or_insert_with(BTreeSet::new)
                        .insert(i);
                }
            }
        }
    }
    let unique = donors
        .values()
        .filter(|v| v.len() == 1)
        .flatten()
        .copied()
        .collect::<BTreeSet<_>>();
    for (i, p) in w.pals.iter().enumerate().filter(|(_, p)| eligible(p)) {
        let st = stats(i);
        let t = &st.training;
        let sum = st.iv.iter().flatten().map(|&x| u16::from(x)).sum::<u16>();
        let mut peer = None;
        if match c {
            Iv => sum >= 290,
            Young => !t.awakened && g.growth(p).is_some(),
            Parents => {
                scope.free(w, i)
                    && g.has_parents(p)
                    && !t.gender.is_empty()
                    && (sum >= 270 || st.passives.len() == 4)
            }
            Done => sum == 300 && t.rank == 5 && st.passives.len() == 4,
            Merchants => {
                g.learn.is_human(&p.id)
                    && g.assets
                        .shop(&p.id, p.npc.as_deref())
                        .is_ok_and(|v| v.is_some())
            }
            Review => verdict(g, w, i, st) >= Verdict::Unknown,
            Protected => scope.protected.contains(&i),
            Donors => unique.contains(&i),
            Duplicates => {
                if p.location != Location::Box
                    || p.rare
                    || p.boss()
                    || p.imported
                    || p.skin.is_some()
                    || t.favorite != 0
                    || !t.nickname.is_empty()
                    || !scope.free(w, i)
                    || unique.contains(&i)
                    || edits.contains_key(&i)
                    || verdict(g, w, i, st) >= Verdict::Unknown
                {
                    continue;
                }
                peer = groups.get(&p.id).into_iter().flatten().copied().find(|&j| {
                    let q = &w.pals[j];
                    let best = stats(j);
                    j != i
                        && scope.free(w, j)
                        && !q.imported
                        && !q.rare
                        && dominates(best, st)
                        && (j < i || !dominates(st, best))
                        && verdict(g, w, j, best) < Verdict::Unknown
                });
                peer.is_some()
            }
        } {
            out.push((i, peer))
        }
    }
    out
}

pub struct Worker {
    pub index: usize,
    pub level: u8,
    pub rate: f32,
    pub night: bool,
    pub food: Option<u32>,
    pub incumbent: bool,
}
#[derive(Default)]
pub struct RosterPlan {
    pub members: Vec<Worker>,
    pub assigned: Vec<usize>,
    pub free: usize,
    pub before: f32,
    pub after: f32,
    pub food: [u32; 2],
}
pub fn staff(
    g: &Game,
    w: &World,
    edits: &Edits,
    scope: &Scope,
    camp: usize,
    work: usize,
    dex: Option<&crate::dex::Dex>,
) -> Result<RosterPlan> {
    use crate::dex::Cat;
    ensure!(work < WORK_LABELS.len(), "作業適性");
    let dest = Location::Camp(camp);
    let free = w
        .targets(g, scope.player)
        .into_iter()
        .find(|t| t.location == dest)
        .context("拠点")?
        .free
        .len();
    let mut plan = RosterPlan {
        free,
        ..Default::default()
    };
    let trait_flag = |cat, id: &str, word: &str| {
        dex.and_then(|d| d.entries.get(&cat)?.get(d.find(cat, id)?))
            .is_some_and(|e| {
                e.sections.iter().flat_map(|s| &s.lines).any(|l| {
                    l.label == word
                        || l.label == crate::i18n::text(word)
                        || l.value.contains(word)
                        || l.value.contains(&crate::i18n::text(word))
                })
            })
    };
    for (i, p) in w.pals.iter().enumerate() {
        let incumbent = p.location == dest;
        if !incumbent && (p.location != Location::Box || !scope.free(w, i)) {
            continue;
        }
        let st = edits.get(&i).unwrap_or(&p.stats);
        let t = &st.training;
        if !incumbent
            && (t.favorite != 0
                || t.health != 0
                || t.sick.is_some()
                || p.vitals.hp == Some(0)
                || p.imported
                || verdict(g, w, i, st) >= Verdict::Unknown)
        {
            continue;
        }
        let Some(r) = g.work_levels(p, t.rank, Mode::Normal) else {
            continue;
        };
        let level =
            (i32::from(*r[work].start()) + t.work[work] + g.passive_work(p, &st.passives)[work])
                .clamp(0, 10) as u8;
        let food = g.food(p).1;
        if incumbent {
            plan.food[0] += food.unwrap_or_default()
        }
        if level == 0 {
            continue;
        }
        let night = trait_flag(Cat::Pal, &p.id, "夜行性")
            || st
                .passives
                .iter()
                .any(|v| trait_flag(Cat::Passive, v, "夜型") || v == "NightOwl");
        let rate = g.work_rate(st);
        if incumbent {
            plan.before += f32::from(level) * rate
        }
        plan.members.push(Worker {
            index: i,
            level,
            rate,
            night,
            food,
            incumbent,
        })
    }
    plan.members.sort_by(|x, y| {
        y.incumbent
            .cmp(&x.incumbent)
            .then(y.level.cmp(&x.level))
            .then(y.night.cmp(&x.night))
            .then(y.rate.total_cmp(&x.rate))
            .then(x.food.cmp(&y.food))
    });
    plan.after = plan.before;
    plan.food[1] = plan.food[0];
    for x in plan.members.iter().filter(|x| !x.incumbent).take(free) {
        plan.assigned.push(x.index);
        plan.food[1] += x.food.unwrap_or_default();
        plan.after += f32::from(x.level) * x.rate;
    }
    Ok(plan)
}
pub struct Progress {
    pub section: String,
    pub prefix: String,
    pub value: String,
    pub remaining: Vec<(String, String)>,
}
pub fn progress(fields: &[Setting]) -> Vec<Progress> {
    let mut out = vec![];
    let groups = [
        "exploration/record/PaldeckUnlockFlag/",
        "exploration/record/PalCaptureCount/",
        "player/tech/",
        "exploration/level/lab/",
        "player/completed/",
        "exploration/record/UnlockedWorldMapFlags/",
        "player/skin/",
        "exploration/record/NormalBossDefeatFlag/",
        "exploration/record/RaidBossDefeatCount/",
        "exploration/record/SpecificBossDefeatFlag/",
        "exploration/record/NoteObtainForInstanceFlag/",
        "exploration/record/RelicPossessNumMap/",
        "exploration/record/TowerBossDefeatFlag/",
        "exploration/record/FastTravelPointUnlockFlag/",
        "exploration/record/ItemPickupObtainForInstanceFlag/",
    ];
    for prefix in groups {
        let mut total = 0;
        let mut remaining = vec![];
        let mut section = String::new();
        for f in fields
            .iter()
            .filter(|f| f.key.starts_with(prefix) && !f.key.ends_with("/all"))
        {
            let complete = match f.control {
                Control::ReadOnly if !prefix.contains("/lab/") => {
                    let Ok(v) = f.value.parse::<i64>() else {
                        continue;
                    };
                    v > 0
                }
                Control::Toggle => f.value == "1",
                Control::Number { max, .. } if prefix.contains("/lab/") => {
                    f.value.parse::<i64>().is_ok_and(|n| n >= max)
                }
                Control::Number { .. } => f.value.parse::<i64>().is_ok_and(|n| n > 0),
                _ => continue,
            };
            section.clone_from(&f.section);
            total += 1;
            if !complete {
                remaining.push((f.name.clone(), f.key.clone()))
            }
        }
        if total > 0 {
            out.push(Progress {
                section,
                prefix: prefix.into(),
                value: format!("{} / {total}", total - remaining.len()),
                remaining,
            })
        }
    }
    for f in fields {
        if let Control::Fog(m) = &f.control {
            out.push(Progress {
                section: f.section.clone(),
                prefix: f.key.clone(),
                value: format!("{:.1}%", m.percent()),
                remaining: vec![(f.name.clone(), f.key.clone())],
            })
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn field(key: &str, value: &str, control: Control) -> Setting {
        Setting {
            key: key.into(),
            section: "test".into(),
            name: "test".into(),
            value: value.into(),
            control,
            detail: String::new(),
            category: None,
        }
    }
    fn count() -> Control {
        Control::Number {
            min: 0,
            max: 99,
            step: 1,
        }
    }
    #[test]
    fn audits_share_dimension_ids_with_the_world_but_not_with_global_copies() {
        let key = |where_| super::audit_key(where_, "same".to_owned());
        assert_eq!(key(Location::Box), key(Location::Dimension));
        assert_ne!(key(Location::Box), key(Location::Global));
    }

    #[test]
    fn report_has_no_names_or_identifiers() {
        let mut h = Health::default();
        h.flags.insert(4321, vec!["PRIVATE"]);
        h.tables.push((true, "PRIVATE".into()));
        h.domains.push(("PRIVATE".into(), "PRIVATE".into(), 0, 1));
        let json = serde_json::to_string(&h).unwrap();
        assert!(!json.contains("PRIVATE") && !json.contains("4321"));
    }
    #[test]
    fn inventory_changes_are_atomic_and_not_portable() {
        let mut a = vec![
            field("inventory/bag/4/count", "1", count()),
            field("inventory/bag/4/item", "x", Control::Text(4)),
        ];
        let mut b = vec![
            field("inventory/bag/4/count", "3", count()),
            field("inventory/bag/4/item", "y", Control::Text(4)),
        ];
        let diff = field_diff(&a, &b, false);
        assert_eq!(diff.len(), 1);
        assert!(matches!(&diff[0].action,Restore::Fields(d) if d.len()==2));
        assert!(field_diff(&a, &b, true).is_empty());
        a[1].control = Control::ReadOnly;
        assert!(matches!(
            field_diff(&a, &b, false)[0].action,
            Restore::ReadOnly
        ));
        b.remove(1);
        assert!(matches!(
            field_diff(&a, &b, false)[0].action,
            Restore::ReadOnly
        ));
    }
    #[test]
    fn settings_portability_is_an_allowlist() {
        let a = vec![
            field("player/position/x", "1", count()),
            field("player/HairColor/R", "24", count()),
            field("player/completed/Q", "1", Control::Toggle),
            field("player/Exp", "99", count()),
        ];
        let mut b = a.clone();
        for f in &mut b {
            f.value = "0".into()
        }
        let d = field_diff(&a, &b, true);
        assert_eq!(d.len(), 1);
        assert!(matches!(&d[0].action,Restore::Fields(c) if c.contains_key("player/HairColor/R")));
    }
    #[test]
    fn progress_counts_read_only_quest_flags_not_aggregate_controls() {
        let f = vec![
            field("player/completed/a", "0", Control::ReadOnly),
            field("player/completed/b", "1", Control::Toggle),
            field("player/tech/all", "1", Control::Toggle),
            field(
                "exploration/record/TowerBossDefeatFlag/A",
                "1",
                Control::ReadOnly,
            ),
            field("exploration/record/TowerBossDefeatCount/A", "11", count()),
        ];
        let d = progress(&f);
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].value, "1 / 2");
        assert_eq!(d[0].remaining[0].1, "player/completed/a");
        assert_eq!(d[1].value, "1 / 1");
    }
}
