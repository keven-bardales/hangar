//! Smaller copies of the pictures the phone shows. A screenshot is a few megabytes and the phone
//! draws it as a square of a few centimeters, so it gets one of its own size.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

/// The widths served, in pixels: one in a list, and one filling a phone's screen. Only these,
/// so an address cannot fill the memory with copies of one picture.
const WIDTHS: [u32; 2] = [480, 1600];
/// The most memory the copies kept may take.
const KEEP: usize = 48 * 1024 * 1024;
/// The most memory decoding one picture may take.
const MAX_DECODED: u64 = 256 * 1024 * 1024;
const QUALITY: u8 = 82;

struct Copy {
    path: PathBuf,
    modified: SystemTime,
    width: u32,
    /// `None` when the picture is better sent as it is.
    made: Option<(Vec<u8>, &'static str)>,
}

/// The copies made, the last used at the end.
static KEPT: Mutex<Vec<Copy>> = Mutex::new(Vec::new());
/// A list asks for a dozen at once; two at a time leave the computer to the agents.
static TURNS: [Mutex<()>; 2] = [Mutex::new(()), Mutex::new(())];
static NEXT: AtomicUsize = AtomicUsize::new(0);

/// The width served for the one asked for: the smallest that is enough.
fn width_for(asked: u32) -> u32 {
    WIDTHS.into_iter().find(|width| *width >= asked).unwrap_or(WIDTHS[1])
}

/// The picture at `path`, at most about `asked` pixels wide, and its content type. `None` when
/// it is small already, or a kind this does not draw: the file itself is what to send then.
pub fn smaller(path: &Path, asked: u32) -> Option<(Vec<u8>, &'static str)> {
    let width = width_for(asked);
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    if let Some(held) = kept(path, modified, width) {
        return held;
    }
    let turn = NEXT.fetch_add(1, Ordering::Relaxed) % TURNS.len();
    let _turn = TURNS[turn].lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    // Another request may have made it while this one waited.
    if let Some(held) = kept(path, modified, width) {
        return held;
    }
    let made = std::fs::read(path).ok().and_then(|bytes| shrink(&bytes, width));
    let mut copies = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    copies.retain(|copy| !(copy.path == path && copy.width == width));
    copies.push(Copy { path: path.to_path_buf(), modified, width, made: made.clone() });
    let size = |copy: &Copy| copy.made.as_ref().map_or(0, |(bytes, _)| bytes.len()) + 256;
    let mut total: usize = copies.iter().map(size).sum();
    while total > KEEP && copies.len() > 1 {
        total -= size(&copies.remove(0));
    }
    made
}

#[allow(clippy::type_complexity)] // An answer kept, which may be "send the file itself".
fn kept(path: &Path, modified: SystemTime, width: u32) -> Option<Option<(Vec<u8>, &'static str)>> {
    let mut copies = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let at =
        copies.iter().position(|c| c.path == path && c.modified == modified && c.width == width)?;
    let copy = copies.remove(at);
    let made = copy.made.clone();
    copies.push(copy);
    Some(made)
}

fn shrink(bytes: &[u8], width: u32) -> Option<(Vec<u8>, &'static str)> {
    let format = match crate::phone::image_kind(bytes)? {
        "png" => ImageFormat::Png,
        "jpg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::WebP,
        // A GIF may move, and a HEIC has no decoder here.
        _ => return None,
    };
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODED);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    // A camera writes the picture lying down and says how to turn it.
    let turned = decoder.orientation().ok()?;
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(turned);
    if picture.width() > width {
        let height = u64::from(picture.height()) * u64::from(width) / u64::from(picture.width());
        picture = picture.thumbnail_exact(width, u32::try_from(height).ok()?.max(1));
    }
    let see_through =
        picture.color().has_alpha() && picture.to_rgba8().pixels().any(|pixel| pixel[3] < 255);
    let mut out = Vec::new();
    let kind = if see_through {
        picture.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).ok()?;
        "image/png"
    } else {
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, QUALITY);
        picture.to_rgb8().write_with_encoder(encoder).ok()?;
        "image/jpeg"
    };
    (out.len() < bytes.len()).then_some((out, kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32, alpha: u8) -> Vec<u8> {
        // Noise, which no format makes small on its own.
        let picture = image::RgbaImage::from_fn(width, height, |x, y| {
            let mix = x.wrapping_mul(7919) ^ y.wrapping_mul(104_729);
            image::Rgba([mix as u8, (mix >> 3) as u8, (mix >> 5) as u8, alpha])
        });
        let mut out = Vec::new();
        picture.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn a_screenshot_is_sent_at_the_size_it_is_drawn() {
        let whole = png(2000, 1000, 255);
        let (small, kind) = shrink(&whole, width_for(200)).unwrap();
        assert_eq!(kind, "image/jpeg");
        assert!(small.len() * 10 < whole.len(), "{} of {}", small.len(), whole.len());
        let drawn = image::load_from_memory(&small).unwrap();
        assert_eq!((drawn.width(), drawn.height()), (480, 240));
    }

    #[test]
    fn a_picture_with_transparency_keeps_it() {
        let (small, kind) = shrink(&png(900, 900, 100), 480).unwrap();
        assert_eq!(kind, "image/png");
        assert!(image::load_from_memory(&small).unwrap().to_rgba8().pixels().all(|p| p[3] < 255));
    }

    #[test]
    fn a_small_picture_or_something_else_goes_as_it_is() {
        let mut flat = Vec::new();
        let picture = image::RgbImage::new(8, 8);
        picture.write_to(&mut Cursor::new(&mut flat), ImageFormat::Png).unwrap();
        assert!(shrink(&flat, 480).is_none(), "the copy would weigh more");
        assert!(shrink(b"GIF89a....", 480).is_none());
        assert!(shrink(&[0x89, b'P', b'N', b'G', 13, 10, 26, 10], 480).is_none(), "a broken file");
    }

    #[test]
    fn a_picture_that_changed_gets_a_new_copy() {
        let path = std::env::temp_dir().join(format!("hangar-thumb-{}.png", crate::ids::now_ms()));
        std::fs::write(&path, png(1000, 500, 255)).unwrap();
        let first = smaller(&path, 480).unwrap().0;
        assert_eq!(smaller(&path, 480).unwrap().0, first);
        std::fs::write(&path, png(1000, 1000, 255)).unwrap();
        let later = SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(later).unwrap();
        let second = image::load_from_memory(&smaller(&path, 480).unwrap().0).unwrap();
        assert_eq!(second.height(), 480);
        std::fs::remove_file(&path).unwrap();
    }
}
