//! Generation templates: a saved individual's build, picked as a file and
//! handed to the creation page. (The training-preset panel was retired in
//! favour of the passive and move presets beside each skill heading.)
use super::*;
use pal_edit::preset::{Part, Preset};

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
pub(super) fn summary(p: &Preset, g: &Game) -> Vec<(Part, &'static str, String)> {
    let names = |v: &[String], passive| {
        if v.is_empty() {
            "なし".into()
        } else {
            v.iter()
                .map(|x| g.name(x, passive))
                .collect::<Vec<_>>()
                .join("・")
        }
    };
    let work = p
        .work
        .iter()
        .enumerate()
        .filter(|(_, v)| **v > 0)
        .map(|(i, val)| format!("{} +{val}", WORK_LABELS[i]))
        .collect::<Vec<_>>()
        .join("　");
    vec![
        (Part::Level, "レベル", p.level.to_string()),
        (
            Part::Talent,
            "個体値　HP / 攻撃 / 防御",
            format!("{} / {} / {}", p.iv[0], p.iv[1], p.iv[2]),
        ),
        (
            Part::Rank,
            "濃縮",
            format!("★{}　進捗 {}", p.rank.saturating_sub(1), p.progress),
        ),
        (
            Part::Souls,
            "パルソウル",
            p.souls.map(|v| v.to_string()).join(" / "),
        ),
        (
            Part::Work,
            "作業適性の強化",
            if work.is_empty() {
                "なし".into()
            } else {
                work
            },
        ),
        (Part::Friendship, "信頼度", p.friendship.to_string()),
        (
            Part::Awakened,
            "覚醒",
            if p.awakened {
                "覚醒済み"
            } else {
                "未覚醒"
            }
            .into(),
        ),
        (Part::Gender, "性別", gender_name(&p.gender).into()),
        (Part::Passives, "パッシブ", names(&p.passives, true)),
        (
            Part::Moves,
            "習得技と装備技",
            format!(
                "習得　{}\n装備　{}",
                names(&p.learned, false),
                names(&p.equipped, false)
            ),
        ),
    ]
}
