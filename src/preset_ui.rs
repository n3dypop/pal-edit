//! Generation templates: a saved individual's build, picked as a file and
//! handed to the creation page. (The training-preset panel was retired in
//! favour of the passive and move presets beside each skill heading.)
use super::*;
use pal_edit::preset::Preset;

impl Editor {
    pub(super) fn pick_template(&mut self, cx: &mut Context<Self>) {
        let dir = match Preferences::templates() {
            Ok(p) => p,
            Err(e) => return self.warn(e.to_string()),
        };
        if let Some(path) = FileDialog::new()
            .set_directory(dir)
            .add_filter(pal_edit::i18n::text("Pal Edit テンプレート"), &["json"])
            .pick_file()
        {
            match Preset::load(&path, self.game.as_ref().unwrap()) {
                Ok(preset) => self.create_template(preset, template_name(&path), cx),
                Err(e) => self.warn(format!("{e:#}")),
            }
        }
    }
}

fn template_name(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    stem.strip_prefix("Pal-").unwrap_or(&stem).to_owned()
}
impl Editor {
    pub(super) fn template_summary(&self, p: &Preset) -> Vec<(&'static str, Div)> {
        let plain = |v: String| note(v, self.colors.dim);
        let work = p
            .work
            .iter()
            .enumerate()
            .filter(|(_, v)| **v > 0)
            .map(|(i, val)| format!("{} +{val}", WORK_LABELS[i]))
            .collect::<Vec<_>>()
            .join("　");
        vec![
            (
                "濃縮",
                plain(format!(
                    "★{}　進捗 {}",
                    p.rank.saturating_sub(1),
                    p.progress
                )),
            ),
            (
                "パルソウル",
                plain(p.souls.map(|v| v.to_string()).join(" / ")),
            ),
            (
                "覚醒",
                plain(
                    if p.awakened {
                        "覚醒済み"
                    } else {
                        "未覚醒"
                    }
                    .into(),
                ),
            ),
            ("レベル", plain(p.level.to_string())),
            ("性別", plain(gender_name(&p.gender).into())),
            ("装備技", self.skill_list(&p.equipped, false)),
            ("パッシブ", self.skill_list(&p.passives, true)),
            ("信頼度", plain(p.friendship.to_string())),
            (
                "個体値　攻撃 / 防御 / HP",
                plain(TALENTS.map(|(i, _)| p.iv[i].to_string()).join(" / ")),
            ),
            (
                "作業適性の強化",
                plain(if work.is_empty() {
                    "なし".into()
                } else {
                    work
                }),
            ),
            ("習得技", self.skill_list(&p.learned, false)),
        ]
    }
}
