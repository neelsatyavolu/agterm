//! Ink (dark) and Paper (light), with the colors of `Sources/AgTermCore/ThemeCatalog.swift` and
//! the derived UI colors of `Sources/AgTerm/Theme.swift`.

use egui::Color32;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const fn hex(v: u32) -> Rgb {
        Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }

    /// `self` moved `amount` (0...1) of the way toward `other`.
    pub fn mixed(self, other: Rgb, amount: f32) -> Rgb {
        let lerp = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * amount).round() as u8;
        Rgb(lerp(self.0, other.0), lerp(self.1, other.1), lerp(self.2, other.2))
    }

    pub fn color(self) -> Color32 {
        Color32::from_rgb(self.0, self.1, self.2)
    }

    /// The color at `alpha` over `bg`, as an opaque color (egui blends in gamma space otherwise).
    pub fn over(self, bg: Rgb, alpha: f32) -> Color32 {
        bg.mixed(self, alpha).color()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeId {
    #[default]
    Ink,
    Paper,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub id: ThemeId,
    pub name: &'static str,
    pub is_dark: bool,
    pub bg: Rgb,
    pub fg: Rgb,
    pub accent: Rgb,
    pub ok: Rgb,
    pub danger: Rgb,
    /// ANSI 0–15.
    pub ansi: [Rgb; 16],
}

const fn ansi(v: [u32; 16]) -> [Rgb; 16] {
    let mut out = [Rgb(0, 0, 0); 16];
    let mut i = 0;
    while i < 16 {
        out[i] = Rgb::hex(v[i]);
        i += 1;
    }
    out
}

pub const INK: Palette = Palette {
    id: ThemeId::Ink,
    name: "Ink",
    is_dark: true,
    bg: Rgb::hex(0x0E0E0D),
    fg: Rgb::hex(0xF2F0EA),
    accent: Rgb::hex(0x4C8DFF),
    ok: Rgb::hex(0x4FBF85),
    danger: Rgb::hex(0xE5483A),
    ansi: ansi([0x1E1E1C, 0xE56252, 0x6FC28B, 0xE3B867, 0x6B9EFF, 0xC493E0, 0x63C3C9, 0xD9D6CE,
                0x6E6C66, 0xF07D6D, 0x8AD6A3, 0xF0CD85, 0x8DB5FF, 0xD4AEEC, 0x85D6DB, 0xF2F0EA]),
};

pub const PAPER: Palette = Palette {
    id: ThemeId::Paper,
    name: "Paper",
    is_dark: false,
    bg: Rgb::hex(0xF7F5EF),
    fg: Rgb::hex(0x16161A),
    accent: Rgb::hex(0x2F6FE0),
    ok: Rgb::hex(0x2E8B57),
    danger: Rgb::hex(0xC8352A),
    ansi: ansi([0x2B2B29, 0xC8352A, 0x2E7D4F, 0x8C6100, 0x2F6FE0, 0x8A4FB8, 0x1F7F84, 0xBDBAB2,
                0x6E6C66, 0xD9483C, 0x3B9A63, 0xA87700, 0x4C8DFF, 0xA267D1, 0x2A9AA0, 0x16161A]),
};

pub fn palette(id: ThemeId) -> &'static Palette {
    match id {
        ThemeId::Ink => &INK,
        ThemeId::Paper => &PAPER,
    }
}

impl Palette {
    /// Title bar and tab strip: the background nudged toward the text color.
    pub fn chrome(&self) -> Rgb {
        self.bg.mixed(self.fg, 0.045)
    }
    pub fn fg2(&self) -> Color32 {
        self.fg.over(self.bg, 0.68)
    }
    pub fn fg3(&self) -> Color32 {
        self.fg.over(self.bg, 0.45)
    }
    pub fn border(&self) -> Color32 {
        self.fg.over(self.chrome(), 0.10)
    }
    pub fn hover(&self) -> Color32 {
        self.fg.over(self.chrome(), 0.06)
    }
    /// The palette's yellow (ANSI 3): something waits on you.
    pub fn warn(&self) -> Rgb {
        self.ansi[3]
    }
    pub fn selection(&self) -> Color32 {
        self.accent.over(self.bg, 0.35)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_mac_catalog() {
        assert_eq!(INK.bg, Rgb(0x0E, 0x0E, 0x0D));
        assert_eq!(PAPER.fg, Rgb(0x16, 0x16, 0x1A));
        assert_eq!(INK.ansi[3], Rgb::hex(0xE3B867));
        assert_eq!(PAPER.ansi[15], Rgb::hex(0x16161A));
    }

    #[test]
    fn chrome_mixes_toward_text() {
        // 14 + (242 - 14) * 0.045 = 24.3 → 24
        assert_eq!(INK.chrome(), Rgb(24, 24, 23));
        assert!(PAPER.chrome().0 < PAPER.bg.0);
        assert_eq!(palette(ThemeId::Paper).name, "Paper");
    }
}
