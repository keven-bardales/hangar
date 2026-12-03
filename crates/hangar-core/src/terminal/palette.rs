//! The colors of every terminal, as `0xRRGGBB`. The GTK app turns them into `gdk::RGBA`.

pub const FOREGROUND: u32 = 0xD4D4D8;
pub const BACKGROUND: u32 = 0x141518;
pub const SELECTION: u32 = 0x3A4A66;

pub const BASE: [u32; 16] = [
    0x1E1F24, 0xF28B82, 0x8CD09A, 0xE5C07B, 0x82AAF0, 0xD39BE8, 0x6CCBD3, 0xB8B8C0, 0x5C606B,
    0xF6A59E, 0xA6DEB1, 0xF0D39A, 0xA3C2F6, 0xE2B5F0, 0x8EDBE2, 0xF0F0F3,
];

pub use own::{dim, indexed, resolve, unpack};

mod own {
    use alacritty_terminal::term::color::Colors;
    use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

    use super::{BACKGROUND, BASE, FOREGROUND};

    fn pack(rgb: Rgb) -> u32 {
        (rgb.r as u32) << 16 | (rgb.g as u32) << 8 | rgb.b as u32
    }

    pub fn unpack(rgb: u32) -> Rgb {
        Rgb { r: (rgb >> 16) as u8, g: (rgb >> 8) as u8, b: rgb as u8 }
    }

    /// `index` is a palette number or a `NamedColor` (256 foreground, 257 background, 258 cursor).
    pub fn indexed(index: usize) -> u32 {
        match index {
            0..=15 => BASE[index],
            16..=231 => {
                let n = index - 16;
                let step = |v: usize| if v == 0 { 0 } else { 55 + 40 * v as u32 };
                step(n / 36) << 16 | step(n / 6 % 6) << 8 | step(n % 6)
            }
            232..=255 => (8 + 10 * (index as u32 - 232)) * 0x010101,
            257 => BACKGROUND,
            // NamedColor::DimBlack to DimWhite.
            259..=266 => dim(BASE[index - 259]),
            _ => FOREGROUND,
        }
    }

    pub fn dim(rgb: u32) -> u32 {
        let part = |shift: u32| ((rgb >> shift & 0xff) * 2 / 3) << shift;
        part(16) | part(8) | part(0)
    }

    pub fn resolve(color: Color, overrides: &Colors, bold: bool) -> u32 {
        let index = match color {
            Color::Spec(rgb) => return pack(rgb),
            Color::Indexed(i) => i as usize,
            Color::Named(name) => {
                let i = name as usize;
                if bold && i < NamedColor::BrightBlack as usize { i + 8 } else { i }
            }
        };
        overrides[index].map(pack).unwrap_or_else(|| indexed(index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_color_cube_and_the_grey_ramp_match_xterm() {
        assert_eq!(indexed(16), 0x000000);
        assert_eq!(indexed(21), 0x0000ff);
        assert_eq!(indexed(196), 0xff0000);
        assert_eq!(indexed(231), 0xffffff);
        assert_eq!(indexed(232), 0x080808);
        assert_eq!(indexed(255), 0xeeeeee);
    }
}
