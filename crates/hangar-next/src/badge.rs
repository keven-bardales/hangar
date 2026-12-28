//! The letter a window can carry on its icon, such as "P" for one window and none on the
//! other, so their taskbar buttons and Alt+Tab entries tell them apart. The letter is drawn
//! with a small built-in pixel font into a coloured circle over the logo, and written as an
//! `.ico` file that Windows shows on the pinned button.

/// 5x7 pixel glyphs, one byte per row, the low five bits from left (bit 4) to right (bit 0).
const GLYPHS: [(char, [u8; 7]); 36] = [
    ('A', [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11]),
    ('B', [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E]),
    ('C', [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E]),
    ('D', [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E]),
    ('E', [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F]),
    ('F', [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10]),
    ('G', [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F]),
    ('H', [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11]),
    ('I', [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E]),
    ('J', [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C]),
    ('K', [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11]),
    ('L', [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F]),
    ('M', [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11]),
    ('N', [0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11]),
    ('O', [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E]),
    ('P', [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10]),
    ('Q', [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D]),
    ('R', [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11]),
    ('S', [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E]),
    ('T', [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04]),
    ('U', [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E]),
    ('V', [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04]),
    ('W', [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0A]),
    ('X', [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11]),
    ('Y', [0x11, 0x11, 0x11, 0x0A, 0x04, 0x04, 0x04]),
    ('Z', [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F]),
    ('0', [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E]),
    ('1', [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E]),
    ('2', [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F]),
    ('3', [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E]),
    ('4', [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02]),
    ('5', [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E]),
    ('6', [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E]),
    ('7', [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08]),
    ('8', [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E]),
    ('9', [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C]),
];

/// The letter a window may carry: one letter or digit, upper case; anything else is none.
pub fn letter(asked: &str) -> Option<char> {
    let mut chars = asked.trim().chars();
    let first = chars.next()?.to_ascii_uppercase();
    (chars.next().is_none() && glyph(first).is_some()).then_some(first)
}

fn glyph(c: char) -> Option<[u8; 7]> {
    GLYPHS.iter().find(|(g, _)| *g == c).map(|(_, rows)| *rows)
}

/// Draws `letter` in a `fill` circle over the lower right of a square RGBA icon.
pub fn draw(rgba: &mut [u8], size: u32, letter: char, fill: [u8; 3]) {
    let Some(rows) = glyph(letter) else { return };
    let s = size as f32;
    let radius = s * 0.30;
    let (cx, cy) = (s - radius - s * 0.02, s - radius - s * 0.02);
    // The glyph's pixel, so its 5x7 cells fill most of the circle's height.
    let cell = (radius * 1.25 / 7.0).max(1.0);
    let (left, top) = (cx - cell * 2.5, cy - cell * 3.5);
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            // A dark ring first, so the circle reads on a light or a dark taskbar.
            let colour = if d <= radius {
                let (gx, gy) = ((fx - left) / cell, (fy - top) / cell);
                let on = (0.0..5.0).contains(&gx)
                    && (0.0..7.0).contains(&gy)
                    && rows[gy as usize] & (0x10 >> gx as usize) != 0;
                if on { [255, 255, 255] } else { fill }
            } else if d <= radius + s * 0.035 {
                [20, 20, 24]
            } else {
                continue;
            };
            let at = ((y * size + x) * 4) as usize;
            if let Some(px) = rgba.get_mut(at..at + 4) {
                px.copy_from_slice(&[colour[0], colour[1], colour[2], 255]);
            }
        }
    }
}

/// A square RGBA picture as an `.ico` file holding one PNG, which Windows reads since Vista.
#[cfg(any(windows, test))]
pub fn ico(rgba: &[u8], size: u32) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, size, size);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    // 256 is written as 0 in the directory entry.
    let side = if size >= 256 { 0 } else { size as u8 };
    let mut out = vec![0, 0, 1, 0, 1, 0, side, side, 0, 0, 1, 0, 32, 0];
    out.extend_from_slice(&(png.len() as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes());
    out.extend_from_slice(&png);
    Some(out)
}

/// The colour of a letter's circle, the same for a letter every time.
pub fn colour_of(letter: char, choices: &[[u8; 3]]) -> [u8; 3] {
    match choices.len() {
        0 => [80, 120, 220],
        n => choices[letter as usize % n],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_letter_is_one_letter_or_digit_in_upper_case() {
        assert_eq!(letter("p"), Some('P'));
        assert_eq!(letter(" 7 "), Some('7'));
        for none in ["", "PO", "ñ", "#"] {
            assert_eq!(letter(none), None, "{none:?}");
        }
    }

    #[test]
    fn the_letter_goes_white_in_its_circle_at_the_lower_right_and_the_rest_stays() {
        let size = 64;
        let mut rgba = vec![0u8; (size * size * 4) as usize];
        draw(&mut rgba, size, 'P', [200, 40, 40]);
        let at = |x: u32, y: u32| {
            let i = ((y * size + x) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        assert_eq!(at(2, 2), [0, 0, 0, 0], "the upper left is the logo's");
        let white = (0..size * size).filter(|i| at(i % size, i / size) == [255, 255, 255, 255]);
        assert!(white.count() > 20, "the letter is drawn");
        assert!((0..size * size).any(|i| at(i % size, i / size) == [200, 40, 40, 255]));
    }

    #[test]
    fn an_ico_file_holds_one_png_after_its_header() {
        let rgba = vec![255u8; 16 * 16 * 4];
        let ico = ico(&rgba, 16).expect("written");
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 1, 0]);
        assert_eq!(ico[6], 16);
        assert_eq!(&ico[22..26], b"\x89PNG");
        let size = u32::from_le_bytes(ico[14..18].try_into().unwrap()) as usize;
        assert_eq!(ico.len(), 22 + size);
    }
}
