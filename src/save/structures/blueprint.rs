//! Portable, one-storey equipment layouts. No object identifiers, owners,
//! signs or inventory leave the world. Only the target's own move fields
//! are staged, and the usual support/clearance checks run before applying.
use super::*;
use serde::{Deserialize, Serialize};
use std::{fs::File, io::Read};

const FORMAT: &str = "pal-edit/equipment-xy/1";
const MAX_OBJECTS: usize = 256;
const MAX_BYTES: u64 = 128 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layout {
    format: String,
    anchor: String,
    members: Vec<Member>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    kind: String,
    offset_cm: [f64; 2],
}

impl FloorPlan {
    // Match by exact type first, then by map-object order within that type.
    // The user-selected anchor always occupies a separate, named slot.
    fn layout_members(&self, anchor: usize, ids: &BTreeSet<usize>) -> Result<Vec<&Selection>> {
        ensure!(
            ids.contains(&anchor) && (2..=MAX_OBJECTS).contains(&ids.len()),
            "基準を含む 2〜{MAX_OBJECTS} 台を選択してください"
        );
        let layer = self.layer(anchor);
        ensure!(
            ids.iter().all(|no| layer.iter().any(|f| f.no == *no)),
            "同じ拠点と階の移設候補だけを選んでください"
        );
        let mut members = ids
            .iter()
            .filter(|&&no| no != anchor)
            .map(|no| &self.selections[no])
            .collect::<Vec<_>>();
        members.sort_by(|a, b| a.kind.cmp(&b.kind).then(a.source.no.cmp(&b.source.no)));
        Ok(members)
    }

    pub fn export_layout(&self, path: &Path, anchor: usize, ids: &BTreeSet<usize>) -> Result<()> {
        let members = self.layout_members(anchor, ids)?;
        let base = &self.selections[&anchor];
        let layout = Layout {
            format: FORMAT.to_owned(),
            anchor: base.kind.clone(),
            members: members
                .into_iter()
                .map(|m| Member {
                    kind: m.kind.clone(),
                    offset_cm: [0, 1].map(|i| m.source.xyz[i] - base.source.xyz[i]),
                })
                .collect(),
        };
        crate::write_json(path, &serde_json::to_vec_pretty(&layout)?)
    }

    pub fn import_layout(
        &self,
        path: &Path,
        anchor: usize,
        ids: &BTreeSet<usize>,
        dest: [i64; 3],
    ) -> Result<Changes> {
        self.import_layout_at(path, anchor, ids, dest.map(|x| x as f64))
    }

    pub fn import_layout_at(
        &self,
        path: &Path,
        anchor: usize,
        ids: &BTreeSet<usize>,
        dest: [f64; 3],
    ) -> Result<Changes> {
        let members = self.layout_members(anchor, ids)?;
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("json")),
            "配置図のJSONを指定してください"
        );
        let file = File::open(path)?;
        ensure!(file.metadata()?.is_file(), "ファイルを指定してください");
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= MAX_BYTES, "配置図が大きすぎます");
        let layout: Layout = serde_json::from_slice(&bytes).context("配置図を読み込めません")?;
        ensure!(layout.format == FORMAT, "未対応の配置図です");
        ensure!(
            layout.anchor == self.selections[&anchor].kind && layout.members.len() == members.len(),
            "基準設備の種類と台数を配置図に合わせてください"
        );
        let origin = self.translated_at(anchor, &BTreeSet::from([anchor]), dest)?[0];
        let plane = self.plane(anchor, dest[2])?;
        let mut moved = vec![origin];
        for (saved, t) in layout.members.iter().zip(members) {
            ensure!(
                saved.kind == t.kind,
                "選択した設備の種類と台数が配置図に一致しません"
            );
            let mut target = t.source;
            for (i, delta) in saved.offset_cm.iter().enumerate() {
                ensure!(
                    delta.is_finite() && delta.abs() <= 200_000.,
                    "配置図の相対距離が不正です"
                );
                let coord = origin.xyz[i] + delta;
                // Avoid an apparent edit caused solely by round-off when
                // adding a saved offset back to the same origin.
                if (coord - target.xyz[i]).abs() > 1e-8 {
                    target.xyz[i] = coord;
                }
            }
            target.xyz[2] = plane + t.lift;
            moved.push(target);
        }
        self.move_fields(anchor, &moved)
    }
}
