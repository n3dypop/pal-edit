//! The game's own white UI symbols that the editor uses for its controls
//! (search, delete, the status marks and so on). Each is made into a mask
//! once per game build: turned into coverage, then redrawn into a sharp
//! symbol master with the common margin, so the editor can paint it in any
//! ink at any size.
use super::art_cache::{ArtCache, file_key};
use super::{Pak, icon_art, portraits};
use image::{Rgba, RgbaImage};
use std::collections::BTreeMap;

const UI: &str = "Pal/Content/Pal/Texture/UI";

/// Paths under the game's UI texture folder.
pub const TEXTURES: [&str; 52] = [
    "Main_Menu/T_icon_paldex_num_get",
    "InGame/T_FolderIcon",
    "Main_Menu/T_icon_money",
    "Main_Menu/T_icon_plus",
    "InGame/SkillIcon/T_icon_skill_pal_HPRecovery",
    "Main_Menu/T_icon_option_copy",
    "Main_Menu/T_Icon_lock",
    "IngameMenu/T_icon_ItemCategory_All",
    "IngameMenu/Research/EffectIcon/T_icon_Research_EggHatchingSpeed",
    "Main_Menu/T_icon_garbage",
    "Main_Menu/T_icon_Guild_Edit",
    "Main_Menu/T_icon_Filter",
    "Main_Menu/T_icon_search",
    "Main_Menu/T_icon_repair",
    "Main_Menu/T_icon_option_visibility_show",
    "Main_Menu/T_icon_option_visibility_hide",
    "Main_Menu/T_icon_caution_tri",
    "Main_Menu/T_icon_drop",
    "Main_Menu/T_Icon_PalSkillCoolTime",
    "IngameMenu/T_icon_camp",
    "IngameMenu/T_icon_Ban_L",
    "InGame/SkillIcon/T_icon_skill_pal_00",
    "Main_Menu/T_icon_status_00",
    "Main_Menu/T_icon_status_01",
    "Main_Menu/T_icon_status_02",
    "Main_Menu/T_icon_status_03",
    "Main_Menu/T_icon_status_05",
    "InGame/T_gauge_icon_hunger",
    "Main_Menu/T_icon_skillstatus_rank_arrow_01",
    "IngameMenu/T_prt_monitoring_button_0",
    "IngameMenu/T_prt_monitoring_button_1",
    "IngameMenu/T_prt_monitoring_button_2",
    "IngameMenu/T_prt_monitoring_button_3",
    "IngameMenu/T_icon_basecamp_info_alarmmode_0",
    "IngameMenu/T_prt_mission_check",
    "InGame/T_gauge_icon_HP",
    "Main_Menu/T_icon_weight",
    "IngameMenu/Buildup/T_icon_Buildup_Player_00",
    "IngameMenu/Buildup/T_icon_Buildup_Player_01",
    "IngameMenu/Buildup/T_icon_Buildup_Player_02",
    "IngameMenu/Buildup/T_icon_Buildup_Player_03",
    "IngameMenu/Buildup/T_icon_Buildup_Player_04",
    "IngameMenu/Buildup/T_icon_Buildup_Player_05",
    "IngameMenu/Buildup/T_icon_Buildup_Player_06",
    "IngameMenu/Buildup/T_icon_Buildup_Player_07",
    "IngameMenu/Buildup/T_icon_Buildup_Player_08",
    "IngameMenu/Buildup/T_icon_Buildup_Player_09",
    "IngameMenu/Buildup/T_icon_Buildup_Player_10",
    "IngameMenu/Buildup/T_icon_Buildup_Player_11",
    "IngameMenu/Buildup/T_icon_Buildup_Player_12",
    "Main_Menu/T_icon_timezone_daytime",
    "Main_Menu/T_icon_timezone_night",
];

pub(super) fn load(pak: &Pak, cache: &ArtCache) -> BTreeMap<&'static str, RgbaImage> {
    let mut out = BTreeMap::new();
    for path in TEXTURES {
        let made = cache.image(&file_key(&format!("glyph-{path}")), || {
            let full = format!("{UI}/{path}");
            let raw = portraits::texture(pak, &full)
                .or_else(|_| portraits::bgra_icon_auto(pak, &full))
                .ok()?;
            let raw = if stencil(&raw) { cut_out(&raw) } else { raw };
            Some(icon_art::symbol(mask(&raw)))
        });
        if let Some(image) = made {
            out.insert(path, image);
        }
    }
    out
}

/// A few of the game's symbols are stencils: an opaque white square with the
/// symbol cut out of it (T_icon_paldex_num_get), for the game to lay over a
/// coloured plate. Their border is opaque where a symbol's is clear.
fn stencil(image: &RgbaImage) -> bool {
    let (w, h) = image.dimensions();
    if w < 4 || h < 4 {
        return false;
    }
    let border: Vec<u8> = (0..w)
        .flat_map(|x| [image.get_pixel(x, 0)[3], image.get_pixel(x, h - 1)[3]])
        .chain((0..h).flat_map(|y| [image.get_pixel(0, y)[3], image.get_pixel(w - 1, y)[3]]))
        .collect();
    let mean = border.iter().map(|&a| u32::from(a)).sum::<u32>() / border.len() as u32;
    mean > 200
}

/// The stencil's hole as the symbol, white on clear: the outside becomes
/// clear and what the game leaves half open (a band across it) stays light.
fn cut_out(image: &RgbaImage) -> RgbaImage {
    RgbaImage::from_fn(image.width(), image.height(), |x, y| {
        Rgba([255, 255, 255, 255 - image.get_pixel(x, y)[3]])
    })
}

/// White with the symbol's coverage as alpha. The game draws these white,
/// some with a darker rim or a grey body (the lock) and dark details (its
/// keyhole): light counts as the symbol and dark as a hole, so the body
/// paints solid in the editor's ink and the rim thins the edge.
fn mask(image: &RgbaImage) -> RgbaImage {
    RgbaImage::from_fn(image.width(), image.height(), |x, y| {
        let p = image.get_pixel(x, y);
        let lum = (0.3 * f32::from(p[0]) + 0.59 * f32::from(p[1]) + 0.11 * f32::from(p[2])) / 255.;
        let t = ((lum - 0.3) / 0.35).clamp(0., 1.);
        let light = t * t * (3. - 2. * t);
        Rgba([255, 255, 255, (f32::from(p[3]) * light).round() as u8])
    })
}
