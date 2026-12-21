//! Badges are derived from the current draft, including unsaved favorites.
use super::*;
use pal_edit::assets::icon_art;

fn status(p: &Pal, st: &Stats) -> [Option<PalIcon>; 4] {
    // Same corners as WBP_PalCommonCharacterSlot, in row-major order: the
    // rare star and boss horns sit up-left of centre, Image_Icon_Locked is
    // anchored top right, Image_Icon_GlobalInport bottom left and
    // Image_Icon_Expedition bottom right.
    [
        if p.rare {
            Some(PalIcon::Lucky)
        } else {
            p.boss().then_some(PalIcon::Boss)
        },
        (st.training.favorite != 0).then_some(PalIcon::Favorite(st.training.favorite)),
        p.imported.then_some(PalIcon::GlobalImport),
        p.on_expedition.then_some(PalIcon::Expedition),
    ]
}

fn title(key: PalIcon) -> String {
    match key {
        PalIcon::Boss => "ボス".into(),
        PalIcon::Lucky => "ラッキー（希少）".into(),
        PalIcon::Favorite(n) => format!("お気に入り{n}"),
        PalIcon::Expedition => "遠征中".into(),
        PalIcon::GlobalImport => "遺伝子復元（グローバルから取込済み）".into(),
        _ => String::new(),
    }
}
/// Each state the pal is in, with the game's mark when it has one.
pub(super) fn status_marks(p: &Pal, st: &Stats) -> Vec<(Option<PalIcon>, String)> {
    status(p, st)
        .into_iter()
        .flatten()
        .map(|k| (Some(k), title(k)))
        .chain(st.training.awakened.then(|| (None, "覚醒済み".into())))
        .collect()
}

pub(super) fn status_text(p: &Pal, st: &Stats) -> String {
    status(p, st)
        .into_iter()
        .flatten()
        .map(title)
        .chain(st.training.awakened.then(|| "覚醒済み".into()))
        .collect::<Vec<_>>()
        .join("　")
}
impl Editor {
    /// A mark on the panel background. A light mark gets a dark rim on a
    /// light theme instead of a dark plate behind it.
    pub(super) fn pal_glyph(&self, key: PalIcon, size: f32) -> Option<Div> {
        let image = self.mark_pic(key, size)?;
        Some(
            row()
                .size(px(size))
                .flex_none()
                .justify_center()
                .child(image),
        )
    }

    /// The awakening glow around a portrait `n` pixels wide, as the game's
    /// character slot draws it: yellow-orange and pale gold, on every theme.
    /// It loops wherever it is drawn (unless effects are set to stay still):
    /// every portrait of one size shares each frame's picture.
    pub(super) fn aura(&self, n: f32) -> AnyElement {
        let t = self.colors;
        let reach = n * icon_art::AURA_REACH;
        let color = 0xffffff;
        let layer = div()
            .absolute()
            .top(px(-reach))
            .left(px(-reach))
            .size(px(n + 2. * reach));
        let layer = match self.aura_pic(n + 2. * reach, color, true) {
            Some(glow) => layer.child(glow),
            None => layer.child(
                div().size_full().p(px(reach - 2.)).child(
                    div()
                        .size_full()
                        .rounded_full()
                        .border_2()
                        .border_color(rgb(0xffda00)),
                ),
            ),
        };
        if n >= 90. {
            layer
                .id("portrait-awake")
                .hint(t, "覚醒済み")
                .into_any_element()
        } else {
            layer.into_any_element()
        }
    }

    pub(super) fn portrait_marks(&self, portrait: Div, s: &Session, i: usize, n: f32) -> Div {
        let t = self.colors;
        // GPUI paints a parent's border *after* its children. Finish the
        // framed portrait first, then paint each badge as a separate sibling.
        let mut stack = div().size(px(n)).flex_none().relative().child(portrait);
        if s.stats(i).training.awakened {
            stack = stack.child(self.aura(n));
        }
        let side = (n * 0.34).round().clamp(15., 24.).min((n * 0.5).floor());
        // Anchor the centres to the circumference at 45° on all four sides.
        let inset = 0.5 * (n * (1. - std::f32::consts::FRAC_1_SQRT_2) - side);
        let edge = px(inset.round());
        for (corner, icon) in status(&s.world.pals[i], s.stats(i)).into_iter().enumerate() {
            let Some(key) = icon else { continue };
            let mut badge = row().absolute().justify_center().size(px(side));
            badge = match corner {
                0 => badge.top(edge).left(edge),
                1 => badge.top(edge).right(edge),
                2 => badge.bottom(edge).left(edge),
                _ => badge.bottom(edge).right(edge),
            };
            // The game's marks are cut out and trimmed to one visible size:
            // drawn straight on the portrait as the game draws them. The pale
            // star gets a soft shadow on a light theme, where it would
            // otherwise melt into the pale portrait.
            let pic = if key == PalIcon::Lucky && self.light_ground() {
                self.mark_pic_shadowed(key, side)
            } else {
                self.mark_pic_on(key, side, false)
            };
            let plate = if let Some(icon) = pic {
                row()
                    .justify_center()
                    .flex_none()
                    .size(px(side))
                    .child(icon)
            } else {
                // Without the game's pictures: a symbol on a dark disc.
                let plate = row()
                    .justify_center()
                    .flex_none()
                    .rounded_full()
                    .size(px(side - 2.))
                    .bg(rgb(0x202329));
                match key {
                    PalIcon::Lucky => plate.child(Icon::Star.view(side - 4., 0xb6e5ff)),
                    PalIcon::Boss => plate.child(Icon::Crown.view(side - 4., 0xffc4ad)),
                    PalIcon::Favorite(id) => {
                        plate.child(bold(format!("{id}"), side - 4., 0xffe121))
                    }
                    PalIcon::Expedition => plate.child(Icon::MapPin.view(side - 4., 0xffb476)),
                    _ => plate.child(Icon::Globe.view(side - 4., 0xffffff)),
                }
            };
            let badge = badge.child(plate);
            stack = if n >= 90. {
                stack.child(badge.id(("portrait-state", corner)).hint(t, title(key)))
            } else {
                stack.child(badge)
            };
        }
        stack
    }
}
