//! App chrome, including the native title bar. Preference is independent of saves.
use gpui::{Window, WindowAppearance};
use std::{fs, path::PathBuf};

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "システム",
            Self::Light => "ライト",
            Self::Dark => "ダーク",
        }
    }

    fn file() -> Option<PathBuf> {
        pal_edit::home::dir().map(|p| p.join("theme.txt"))
    }

    pub fn load() -> Self {
        let value = Self::file().and_then(|path| fs::read_to_string(path).ok());
        match value.as_deref().map(str::trim) {
            Some("light") => Self::Light,
            Some("dark") => Self::Dark,
            _ => Self::System,
        }
    }

    fn is_dark(self, appearance: WindowAppearance) -> bool {
        match self {
            Self::System => matches!(
                appearance,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
            Self::Light => false,
            Self::Dark => true,
        }
    }

    pub fn apply(self, window: &Window) -> Palette {
        let dark = self.is_dark(window.appearance());
        #[cfg(windows)]
        set_title_bar(window, dark);
        if dark { DARK } else { LIGHT }
    }
}

#[cfg(windows)]
fn set_title_bar(window: &Window, dark: bool) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return;
    };
    let value = i32::from(dark);
    // SAFETY: GPUI owns this live HWND. DWM reads one BOOL synchronously.
    // Older Windows versions may keep the system title bar.
    unsafe {
        DwmSetWindowAttribute(
            raw.hwnd.get() as _,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            std::ptr::from_ref(&value).cast(),
            size_of_val(&value) as u32,
        );
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub fg: u32,
    pub dim: u32,
    pub disabled: u32,
    pub surface: u32,
    pub base: u32,
    pub hover: u32,
    pub drop_bg: u32,
    pub soft: u32,
    pub primary_hover: u32,
    pub line: u32,
    pub border: u32,
    pub border_hover: u32,
    /// The outline of an empty slot or other place that is only its
    /// outline: 3:1 against the base, as a control's edge must be.
    pub slot_line: u32,
    pub ring: u32,
    pub avatar: u32,
    pub gold: u32,
    pub warn_bg: u32,
    pub warn_border: u32,
    pub success: u32,
    pub success_bg: u32,
    pub blue: u32,
    /// A figure that helps the pal (the game's blue) and one that hurts it
    /// (red). Both reach 4.5:1 on the surface and on the hover glass.
    pub up: u32,
    pub down: u32,
}

impl Palette {
    /// The colours `k` of the way from these to `to`, for a theme change.
    pub fn toward(&self, to: &Palette, k: f32) -> Palette {
        fn mix(a: u32, b: u32, k: f32) -> u32 {
            let mut out = 0;
            for shift in [16, 8, 0] {
                let x = ((a >> shift) & 0xff) as f32;
                let y = ((b >> shift) & 0xff) as f32;
                out |= ((x + (y - x) * k).round() as u32 & 0xff) << shift;
            }
            out
        }
        Palette {
            fg: mix(self.fg, to.fg, k),
            dim: mix(self.dim, to.dim, k),
            disabled: mix(self.disabled, to.disabled, k),
            surface: mix(self.surface, to.surface, k),
            base: mix(self.base, to.base, k),
            hover: mix(self.hover, to.hover, k),
            drop_bg: mix(self.drop_bg, to.drop_bg, k),
            soft: mix(self.soft, to.soft, k),
            primary_hover: mix(self.primary_hover, to.primary_hover, k),
            line: mix(self.line, to.line, k),
            border: mix(self.border, to.border, k),
            border_hover: mix(self.border_hover, to.border_hover, k),
            slot_line: mix(self.slot_line, to.slot_line, k),
            ring: mix(self.ring, to.ring, k),
            avatar: mix(self.avatar, to.avatar, k),
            gold: mix(self.gold, to.gold, k),
            warn_bg: mix(self.warn_bg, to.warn_bg, k),
            warn_border: mix(self.warn_border, to.warn_border, k),
            success: mix(self.success, to.success, k),
            success_bg: mix(self.success_bg, to.success_bg, k),
            blue: mix(self.blue, to.blue, k),
            up: mix(self.up, to.up, k),
            down: mix(self.down, to.down, k),
        }
    }
    /// The light theme's colours, for text and controls on a pale ground
    /// whatever the theme, such as a move of no element's plate.
    pub const fn light() -> Self {
        LIGHT
    }
}

const LIGHT: Palette = Palette {
    fg: 0x171717,
    dim: 0x666666,
    disabled: 0x636363,
    surface: 0xffffff,
    base: 0xf8f9fb,
    hover: 0xf2f5f9,
    drop_bg: 0xd8e7fc,
    soft: 0xe9eff6,
    primary_hover: 0x373737,
    line: 0xe5e5e5,
    border: 0xdadada,
    border_hover: 0x808080,
    slot_line: 0x8c8c8c,
    ring: 0xc9c9c9,
    avatar: 0xf5f5f5,
    gold: 0x935100,
    warn_bg: 0xfff8ec,
    warn_border: 0xdadada,
    success: 0x303030,
    success_bg: 0xeeeeee,
    blue: 0x383838,
    up: 0x1559c8,
    down: 0xc0262d,
};

const DARK: Palette = Palette {
    fg: 0xededed,
    dim: 0xa1a1a1,
    disabled: 0xa5a5a5,
    surface: 0x000000,
    base: 0x0c0e12,
    hover: 0x16191f,
    drop_bg: 0x243950,
    soft: 0x1d232c,
    primary_hover: 0xcccccc,
    line: 0x2e2e2e,
    border: 0x383838,
    border_hover: 0x787878,
    slot_line: 0x666666,
    ring: 0x555555,
    avatar: 0x252525,
    gold: 0xe9b76d,
    warn_bg: 0x211c16,
    warn_border: 0x383838,
    success: 0xe0e0e0,
    success_bg: 0x222222,
    blue: 0xdadada,
    up: 0x6cb2ff,
    down: 0xff7a7a,
};

#[cfg(test)]
mod tests {
    fn luminance(c: u32) -> f64 {
        let linear = |shift: u32| {
            let x = f64::from((c >> shift) & 255) / 255.;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
    }
    #[test]
    fn readable_controls_on_both_themes() {
        for t in [super::LIGHT, super::DARK] {
            for bg in [t.base, t.surface, t.soft, t.hover] {
                for fg in [
                    t.fg,
                    t.dim,
                    t.disabled,
                    t.gold,
                    t.up,
                    t.down,
                    t.border_hover,
                ] {
                    let (a, b) = (luminance(fg), luminance(bg));
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(
                        ratio >= if fg == t.border_hover { 3. } else { 4.5 },
                        "{fg:06x} on {bg:06x}: {ratio}"
                    );
                }
            }
        }
    }
}
