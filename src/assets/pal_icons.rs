//! Presentation resources for the character slot, detail and work panels.
//! The save, never the availability of a texture, determines each status.
//! Each image is the largest the game ships for that mark, made into a
//! master by `icon_art` so it stays sharp at every displayed size, once per
//! game build (see `art_cache`).
use super::art_cache::{ArtCache, file_key};
use super::{Pak, icon_art, portraits};
use image::RgbaImage;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PalIcon {
    Lucky,
    Boss,
    /// FavoriteIndex values 1 through 3. Zero has no marker.
    Favorite(u8),
    Male,
    Female,
    /// Zero-based index into the editor's WORK_IDS.
    Work(usize),
    Expedition,
    GlobalImport,
    Friendship,
    Soul,
    /// Filled or empty star in the condensation gauge.
    RankStar(bool),
    /// One frame of the white glow around an awakened pal's portrait.
    /// See `icon_art::aura`.
    Aura(u8),
}

const UI: &str = "Pal/Content/Pal/Texture/UI";

pub(super) fn load(pak: &Pak, cache: &ArtCache) -> BTreeMap<PalIcon, RgbaImage> {
    use PalIcon::*;
    let mut icons = BTreeMap::new();
    let mut keep = |key: PalIcon, make: &dyn Fn() -> Option<RgbaImage>| {
        if let Some(image) = cache.image(&file_key(&format!("{key:?}")), || {
            make().map(|image| prepare(key, image))
        }) {
            icons.insert(key, image);
        }
    };

    // WBP_PalCommonCharacterSlot and WBP_IngameMenu_PalBox_PalDetail.
    // Tint values are the widgets' linear ColorAndOpacity converted to sRGB.
    for (key, texture, tint) in [
        (Lucky, "InGame/T_icon_pal_rare", None),
        (Boss, "InGame/T_icon_enemy_strong", None),
        (GlobalImport, "Main_Menu/T_Icon_PalGlobalInport", None),
        // The 80 px picture of the same arch as the 32 px slot icon.
        (Expedition, "IngameMenu/T_icon_dungeon", Some(0xffa03f)),
        (Friendship, "Main_Menu/T_Icon_PalFriendship", Some(0xff7f9e)),
        (Soul, "IngameMenu/T_icon_buildup", None),
        (RankStar(false), "InGame/T_icon_enemy_rarity_00", None),
        (RankStar(true), "InGame/T_icon_enemy_rarity_01", None),
    ] {
        keep(key, &|| {
            let image =
                portraits::texture(pak, &format!("{UI}/{texture}")).or_else(|e| match key {
                    Expedition => {
                        portraits::texture(pak, &format!("{UI}/IngameMenu/T_icon_dungeon_S"))
                    }
                    _ => Err(e),
                });
            let mut image = image.ok()?;
            if let Some(tint) = tint {
                portraits::tint(&mut image, tint);
            }
            Some(image)
        });
    }

    // WBP_PalGenderIcon::Setup and BP_PalUIFunctionLibrary::GetFavoriteIcon.
    for (key, name, side) in [
        (Male, "T_Icon_PanGender_Male", 34),
        (Female, "T_Icon_PanGender_Female", 34),
        (Favorite(1), "T_icon_PalLock", 32),
        (Favorite(2), "T_icon_PalLock_2", 32),
        (Favorite(3), "T_icon_PalLock_3", 32),
    ] {
        keep(key, &|| {
            let mut image =
                portraits::bgra_icon(pak, &format!("{UI}/Main_Menu/{name}"), side).ok()?;
            if matches!(key, Favorite(_)) {
                portraits::tint(&mut image, 0xffe121);
            }
            // The operating table draws the same symbols at 180 px.
            let large = match key {
                Male => Some("T_icon_Operating_Gender_Male"),
                Female => Some("T_icon_Operating_Gender_Female"),
                _ => None,
            }
            .and_then(|n| {
                portraits::texture(pak, &format!("{UI}/IngameMenu/OperatingTable/{n}")).ok()
            });
            Some(large.map_or(image.clone(), |l| restyle(&l, &image)))
        });
    }

    // WBP_IconPalWork::IconMap has ProductMedicine at 08 and OilExtraction
    // at 09, opposite to their order in EPalWorkSuitability. 13 is Anyone.
    const WORK_ICONS: [u8; crate::save::WORK_COUNT] = [0, 1, 2, 3, 4, 5, 6, 7, 9, 8, 10, 11, 12];
    for (work, index) in WORK_ICONS.into_iter().enumerate() {
        keep(Work(work), &|| {
            portraits::texture(pak, &format!("{UI}/InGame/T_icon_palwork_{index:02}")).ok()
        });
    }

    // WBP_PalCommonCharacterSlot::Overlay_Awakening and its material
    // MI_UI_AuraEffect_PalAwake. The two textures are decoded only when a
    // frame has to be made.
    let sources = std::cell::OnceCell::new();
    let sources = || {
        sources.get_or_init(|| {
            let aura = |name: &str| portraits::texture(pak, name).ok();
            aura("Pal/Content/Pal/Material/UI/Texture/T_UI_BlurCircle_AuraMask_2")
                .zip(aura(&format!("{UI}/InGame/T_eff_attention_material_01")))
        })
    };
    for frame in 0..icon_art::AURA_FRAMES {
        let phase = f32::from(frame) / f32::from(icon_art::AURA_FRAMES);
        keep(Aura(frame), &|| {
            let (ring, noise) = sources().as_ref()?;
            icon_art::aura(ring, noise, phase)
        });
    }

    icons
}

/// The texture as the editor draws it. Every mark but the aura, which is
/// made at full size, is redrawn into a mark master: the marks come with
/// different empty borders (the star fills about half its canvas, the lock
/// nine tenths), and redrawn they all show at one size.
fn prepare(key: PalIcon, image: RgbaImage) -> RgbaImage {
    match key {
        PalIcon::Aura(_) => image,
        _ => icon_art::mark(image),
    }
}

/// The large symbol's shape in the slot icon's flat colour. The operating
/// table version has a wide glow that blurs it at small sizes: keep only
/// its opaque body.
fn restyle(large: &RgbaImage, small: &RgbaImage) -> RgbaImage {
    let mut counts = BTreeMap::<[u8; 3], u32>::new();
    for p in small.pixels().filter(|p| p[3] >= 250) {
        *counts.entry([p[0], p[1], p[2]]).or_default() += 1;
    }
    let Some((&color, _)) = counts.iter().max_by_key(|(_, n)| **n) else {
        return small.clone();
    };
    let mut out = large.clone();
    for p in out.pixels_mut() {
        let a = (f32::from(p[3]) / 255. - 0.55) / 0.4;
        let a = a.clamp(0., 1.);
        let a = a * a * (3. - 2. * a);
        *p = image::Rgba([color[0], color[1], color[2], (a * 255.).round() as u8]);
    }
    out
}
