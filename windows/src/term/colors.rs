//! Terminal colors from the theme: ANSI 0–15 from the palette, the 256-color cube and grays,
//! true color as sent. Paper keeps text at 3:1 contrast or more, as the Mac app does, because most
//! terminal programs pick colors for a dark background.

use crate::theme::{Palette, Rgb};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor};

fn cube(index: u8) -> Rgb {
    let i = index - 16;
    let level = |v: u8| if v == 0 { 0 } else { v * 40 + 55 };
    Rgb(level(i / 36), level(i / 6 % 6), level(i % 6))
}

fn gray(index: u8) -> Rgb {
    let v = (index - 232) * 10 + 8;
    Rgb(v, v, v)
}

/// Index 0–255 as the palette draws it.
pub fn indexed(p: &Palette, index: u8) -> Rgb {
    match index {
        0..=15 => p.ansi[index as usize],
        16..=231 => cube(index),
        _ => gray(index),
    }
}

/// A color the program set, overriding the palette (OSC 4 / 10 / 11), else the palette's.
pub fn resolve(p: &Palette, overrides: &Colors, color: Color, is_fg: bool) -> Rgb {
    match color {
        Color::Spec(rgb) => Rgb(rgb.r, rgb.g, rgb.b),
        Color::Indexed(i) => overrides[i as usize].map(|c| Rgb(c.r, c.g, c.b)).unwrap_or_else(|| indexed(p, i)),
        Color::Named(named) => {
            if let Some(c) = overrides[named] {
                return Rgb(c.r, c.g, c.b);
            }
            named_color(p, named, is_fg)
        }
    }
}

fn named_color(p: &Palette, named: NamedColor, is_fg: bool) -> Rgb {
    use NamedColor::*;
    match named {
        Foreground | BrightForeground | Cursor => p.fg,
        Background => p.bg,
        DimForeground => p.fg.mixed(p.bg, 0.34),
        Black => p.ansi[0],
        Red => p.ansi[1],
        Green => p.ansi[2],
        Yellow => p.ansi[3],
        Blue => p.ansi[4],
        Magenta => p.ansi[5],
        Cyan => p.ansi[6],
        White => p.ansi[7],
        BrightBlack => p.ansi[8],
        BrightRed => p.ansi[9],
        BrightGreen => p.ansi[10],
        BrightYellow => p.ansi[11],
        BrightBlue => p.ansi[12],
        BrightMagenta => p.ansi[13],
        BrightCyan => p.ansi[14],
        BrightWhite => p.ansi[15],
        DimBlack => p.ansi[0].mixed(p.bg, 0.34),
        DimRed => p.ansi[1].mixed(p.bg, 0.34),
        DimGreen => p.ansi[2].mixed(p.bg, 0.34),
        DimYellow => p.ansi[3].mixed(p.bg, 0.34),
        DimBlue => p.ansi[4].mixed(p.bg, 0.34),
        DimMagenta => p.ansi[5].mixed(p.bg, 0.34),
        DimCyan => p.ansi[6].mixed(p.bg, 0.34),
        DimWhite => p.ansi[7].mixed(p.bg, 0.34),
        #[allow(unreachable_patterns)]
        _ => if is_fg { p.fg } else { p.bg },
    }
}

/// WCAG relative luminance.
pub fn luminance(c: Rgb) -> f64 {
    let ch = |v: u8| {
        let c = v as f64 / 255.0;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(c.0) + 0.7152 * ch(c.1) + 0.0722 * ch(c.2)
}

pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// `fg` moved toward the theme's text color until it reads at `minimum` contrast on `bg`.
pub fn readable(fg: Rgb, bg: Rgb, text: Rgb, minimum: f64) -> Rgb {
    if minimum <= 1.0 || contrast(fg, bg) >= minimum {
        return fg;
    }
    let mut amount = 0.1;
    while amount < 1.0 {
        let mixed = fg.mixed(text, amount as f32);
        if contrast(mixed, bg) >= minimum {
            return mixed;
        }
        amount += 0.1;
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{INK, PAPER};

    #[test]
    fn palette_cube_and_grays() {
        assert_eq!(indexed(&INK, 1), INK.ansi[1]);
        assert_eq!(indexed(&INK, 16), Rgb(0, 0, 0));
        assert_eq!(indexed(&INK, 196), Rgb(255, 0, 0));
        assert_eq!(indexed(&INK, 232), Rgb(8, 8, 8));
        assert_eq!(indexed(&INK, 255), Rgb(238, 238, 238));
    }

    #[test]
    fn named_and_overridden() {
        let mut colors = Colors::default();
        assert_eq!(resolve(&PAPER, &colors, Color::Named(NamedColor::Background), false), PAPER.bg);
        assert_eq!(resolve(&PAPER, &colors, Color::Named(NamedColor::BrightRed), true), PAPER.ansi[9]);
        colors[2] = Some(alacritty_terminal::vte::ansi::Rgb { r: 1, g: 2, b: 3 });
        assert_eq!(resolve(&PAPER, &colors, Color::Indexed(2), true), Rgb(1, 2, 3));
    }

    #[test]
    fn paper_lifts_faint_text() {
        let yellow = Rgb::hex(0xF0CD85);
        let fixed = readable(yellow, PAPER.bg, PAPER.fg, 3.0);
        assert!(contrast(fixed, PAPER.bg) >= 3.0);
        assert_eq!(readable(yellow, INK.bg, INK.fg, 1.0), yellow);
    }
}
