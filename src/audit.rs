//! Local read-only roster report. Instance IDs are used only to match rows.
use crate::{
    gate::{Game, SUPPORTED_GAME, cheat_only},
    save::{Location, Pal, Stats, World},
};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

fn location(p: &Pal) -> String {
    match p.location {
        Location::Party => "手持ち".into(),
        Location::Box => "ボックス".into(),
        Location::Camp(i) => format!("拠点 {i}"),
        Location::Other => "その他".into(),
        Location::Dimension => "次元".into(),
        Location::Global => "グローバル".into(),
    }
}

/// One changed value. The screen draws it; the exported journal writes
/// [`Change::text`].
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// `what` went from `old` to `new`.
    Set {
        what: String,
        old: String,
        new: String,
    },
    /// `name` was added to `what`; `skill` is its ID and whether it is a
    /// passive, when it is a skill.
    Add {
        what: String,
        name: String,
        skill: Option<(String, bool)>,
    },
    /// `name` was taken out of `what`.
    Remove {
        what: String,
        name: String,
        skill: Option<(String, bool)>,
    },
    /// Anything else, in words.
    Note(String),
}
impl Change {
    pub fn set(what: impl Into<String>, old: impl ToString, new: impl ToString) -> Self {
        Self::Set {
            what: what.into(),
            old: old.to_string(),
            new: new.to_string(),
        }
    }
    pub fn note(text: impl Into<String>) -> Self {
        Self::Note(text.into())
    }
    pub fn text(&self) -> String {
        let join = |what: &str, rest: String| {
            if what.is_empty() {
                rest
            } else {
                format!("{what} {rest}")
            }
        };
        match self {
            Self::Set { what, old, new } => join(what, format!("{old} から {new}")),
            Self::Add { what, name, .. } => join(what, format!("+{name}")),
            Self::Remove { what, name, .. } => join(what, format!("−{name}")),
            Self::Note(text) => text.clone(),
        }
    }
}

/// One item of an operation: a kind such as 指定 or 連動, what it concerns,
/// and the values it changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    pub tag: String,
    pub head: String,
    pub changes: Vec<Change>,
}
impl Detail {
    pub fn new(tag: impl Into<String>, head: impl Into<String>, changes: Vec<Change>) -> Self {
        Self {
            tag: tag.into(),
            head: head.into(),
            changes,
        }
    }
    /// The form written to the exported journal.
    pub fn text(&self) -> String {
        let mut out = match (self.tag.is_empty(), self.head.is_empty()) {
            (true, _) => self.head.clone(),
            (false, true) => self.tag.clone(),
            (false, false) => format!("{}　{}", self.tag, self.head),
        };
        for c in &self.changes {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&c.text());
        }
        out
    }
}
impl From<String> for Detail {
    fn from(head: String) -> Self {
        Self::new("", head, vec![])
    }
}

/// One applied operation and the items it changed, shown for review and
/// exported with the change history.
#[derive(Clone)]
pub struct JournalEntry {
    pub title: String,
    pub details: std::sync::Arc<[Detail]>,
}

impl From<String> for JournalEntry {
    fn from(title: String) -> Self {
        Self {
            title,
            details: Default::default(),
        }
    }
}

impl World {
    pub fn change_files(
        &self,
        edits: &BTreeMap<usize, Stats>,
    ) -> std::collections::BTreeSet<&'static str> {
        let pending = self.pending_files().map(|path| {
            if path.starts_with("Players") {
                if path.to_string_lossy().ends_with("_dps.sav") {
                    "Players/*_dps.sav"
                } else {
                    "Players/*.sav"
                }
            } else {
                match path.to_str() {
                    Some("Level.sav") => "Level.sav",
                    Some("LevelMeta.sav") => "LevelMeta.sav",
                    Some("WorldOption.sav") => "WorldOption.sav",
                    Some("LocalData.sav") => "LocalData.sav",
                    Some("UserOption.sav") => "UserOption.sav",
                    Some("GlobalPalStorage.sav") => "GlobalPalStorage.sav",
                    _ => "Other",
                }
            }
        });
        pending
            .chain(
                edits
                    .keys()
                    .filter_map(|&i| self.pals.get(i))
                    .map(|p| match p.location {
                        Location::Global => "GlobalPalStorage.sav",
                        Location::Dimension => "Players/*_dps.sav",
                        _ => "Level.sav",
                    }),
            )
            .collect()
    }

    /// Export only the visible review, never the underlying save map,
    /// absolute paths, player file names or arbitrary serialized properties.
    pub fn export_history(
        &self,
        path: &Path,
        edits: &BTreeMap<usize, Stats>,
        entries: &[JournalEntry],
    ) -> Result<()> {
        ensure!(!entries.is_empty(), "出力できる変更がありません");
        ensure!(
            edits.keys().all(|&i| i < self.pals.len()),
            "出力対象の個体が変わりました"
        );
        let records = entries
            .iter()
            .enumerate()
            .map(|(n, e)| {
                json!({
                    "number":n+1, "title":e.title,
                    "details":e.details.iter().map(Detail::text).collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>();
        let report = json!({
            "schema":"pal-edit.changes.v1", "editor":env!("CARGO_PKG_VERSION"),
            "supported_game":SUPPORTED_GAME, "files":self.change_files(edits), "changes":records
        });
        crate::write_json(path, &serde_json::to_vec_pretty(&report)?)
    }

    /// Only fully condensed, owned and editable originals qualify. Never
    /// discard actual progress toward another star or affect shared storage.
    pub fn residual_progress(&self, player: usize, edits: &BTreeMap<usize, Stats>) -> Vec<usize> {
        self.pals
            .iter()
            .take(self.original_count())
            .enumerate()
            .filter_map(|(i, p)| {
                let t = &edits.get(&i).unwrap_or(&p.stats).training;
                (p.editable
                    && !cheat_only(p)
                    && p.player == Some(player)
                    && matches!(
                        p.location,
                        Location::Party | Location::Box | Location::Dimension
                    )
                    && t.rank == 5
                    && t.progress > 0
                    && p.stats.training.rank == 5
                    && t.progress == p.stats.training.progress)
                    .then_some(i)
            })
            .collect()
    }

    pub fn clear_max_progress(
        &self,
        game: &Game,
        mode: crate::gate::Mode,
        player: usize,
        edits: &BTreeMap<usize, Stats>,
    ) -> Result<World> {
        let mut pending = edits.clone();
        let targets = self.residual_progress(player, edits);
        ensure!(!targets.is_empty(), "進捗を戻す対象がありません");
        for i in targets {
            pending
                .entry(i)
                .or_insert_with(|| self.pals[i].stats.clone())
                .training
                .progress = 0;
        }
        self.materialize(game, mode, &pending)
    }
}

// Use an explicit allowlist. In particular, never serialize Pal or Training.
fn snapshot(p: &Pal, stats: &Stats) -> Value {
    let t = &stats.training;
    json!({
        "species": p.id, "rare":p.rare, "boss":p.boss(), "expedition":p.on_expedition, "imported":p.imported, "player_number":p.player.map(|i| i+1),
        "location":location(p), "slot":p.slot, "editable":p.editable,
        "level":stats.level, "exp":stats.exp, "iv":stats.iv, "gender":t.gender,
        "rank":t.rank, "progress":t.progress, "work":t.work,"souls":t.souls,
        "awakened":t.awakened,"friendship":t.friendship, "favorite":t.favorite, "sealed":t.sealed,
        "health":t.health, "hunger":t.hunger, "sick":t.sick, "skin":p.skin,
        "hp":p.vitals.hp,
        "learned":stats.learned,"equipped":stats.equipped,"passives":stats.passives
    })
}

impl Game {
    pub fn export_audit(
        &self,
        path: &Path,
        initial: &[Pal],
        pals: &[Pal],
        edits: &BTreeMap<usize, Stats>,
    ) -> Result<()> {
        ensure!(
            edits.keys().all(|&i| i < pals.len()),
            "判定対象が変わりました"
        );
        let mut old = BTreeMap::new();
        let mut counts = BTreeMap::new();
        for p in initial {
            old.entry(p.selection_id()).or_insert_with(Vec::new).push(p);
        }
        for p in pals {
            *counts.entry(p.selection_id()).or_insert(0usize) += 1;
        }
        let mut places = BTreeMap::new();
        let mut species = BTreeMap::new();
        let mut status = BTreeMap::new();
        let mut rows = Vec::with_capacity(pals.len());
        for (i, p) in pals.iter().enumerate() {
            let key = p.selection_id();
            let s = edits.get(&i).unwrap_or(&p.stats);
            let audit = self.audit(p, s);
            let state = if cheat_only(p) {
                "Extended mode 専用"
            } else if audit.issues.is_empty() {
                "指摘なし"
            } else {
                "要確認"
            };
            *status.entry(state).or_insert(0usize) += 1;
            *places.entry(location(p)).or_insert(0usize) += 1;
            *species.entry(&p.id).or_insert(0usize) += 1;
            let mut row = snapshot(p, s);
            // A copied world and its global box can share keys. Do not
            // infer a move or deletion if either side has duplicate IDs.
            let change = match old.get(&key).map(Vec::as_slice) {
                None => "追加",
                Some([b]) if counts[&key] == 1 => {
                    let before = snapshot(b, &b.stats);
                    if row == before && s.training.nickname == b.stats.training.nickname {
                        "変更なし"
                    } else {
                        row["before"] = before;
                        row["nickname_changed"] =
                            json!(s.training.nickname != b.stats.training.nickname);
                        "変更"
                    }
                }
                _ => "照合保留",
            };
            row["change"] = json!(change);
            row["name"] = json!(self.assets.character(&p.id, p.npc.as_deref()));
            row["shop"] = json!(self.assets.shop(&p.id, p.npc.as_deref())?.map(|v| &v.table));
            row["verdict"] = json!(state);
            row["issues"] = json!(audit.issues);
            row["evidence"] = json!(audit.evidence);
            rows.push(row);
        }
        let mut removed = Vec::new();
        for (key, items) in old {
            if !counts.contains_key(&key) {
                removed.extend(items.into_iter().map(|p| snapshot(p, &p.stats)));
            }
        }
        let mut report = json!({
            "schema":"pal-edit.audit.v1","editor":env!("CARGO_PKG_VERSION"),"game":self.assets.version(), "supported_game":SUPPORTED_GAME,
            "total":pals.len(), "initial":initial.len(), "locations":places,
            "verdicts":status, "species":species
        });
        report["pals"] = Value::Array(rows);
        report["removed"] = Value::Array(removed);
        crate::write_json(path, &serde_json::to_vec_pretty(&report)?)
    }
}
