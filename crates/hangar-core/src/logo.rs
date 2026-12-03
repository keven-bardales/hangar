//! A project logo the user picks himself: any PNG, JPEG, WebP or SVG of up to [`MAX_BYTES`],
//! kept in the config folder as a square PNG of at most [`MAX_SIDE`] pixels.
//!
//! The picture lives under `<config>/logos/`, which survives a cache cleanup, and `config.json`
//! maps each repository to its file in `logos`. Both clients and the daemon set it through
//! [`install`], so a logo is checked and re-encoded the same way whoever sets it.

use std::io::Cursor;
use std::path::{Path, PathBuf};

/// The largest file taken as a logo.
pub const MAX_BYTES: u64 = 1024 * 1024;

/// The side of the square a logo is drawn into, at most: twice the largest size a card shows.
pub const MAX_SIDE: u32 = 128;

/// The longest side, in pixels, of a raster picture the daemon agrees to decode.
const MAX_DECODED_SIDE: u32 = 4096;

/// What a file that cannot be a logo gets.
pub const REFUSED: &str = "esa imagen no sirve: solo PNG, JPEG, WebP o SVG de hasta 1 MB";

/// Where logos are kept.
pub fn dir() -> PathBuf {
    crate::config::config_dir().join("logos")
}

/// The formats a logo may come in, told by the file's first bytes, never by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Webp,
    Svg,
}

/// What `bytes` hold, when it is one of the formats a logo may be.
pub fn kind(bytes: &[u8]) -> Option<Kind> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Some(Kind::Png);
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(Kind::Jpeg);
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(Kind::Webp);
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_lowercase();
    let head = head.trim_start_matches('\u{feff}').trim_start();
    let markup = head.starts_with("<svg") || head.starts_with("<?xml") || head.starts_with("<!");
    (markup && head.contains("<svg")).then_some(Kind::Svg)
}

/// The square PNG a logo is kept as: the picture fitted inside at most [`MAX_SIDE`] pixels,
/// centered on a transparent square so a wide logo is not cut.
pub fn square_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(REFUSED.into());
    }
    let picture = match kind(bytes).ok_or(REFUSED)? {
        Kind::Svg => rasterize(bytes)?,
        format => {
            let format = match format {
                Kind::Png => image::ImageFormat::Png,
                Kind::Jpeg => image::ImageFormat::Jpeg,
                _ => image::ImageFormat::WebP,
            };
            decode(bytes, format)?
        }
    };
    let (width, height) = picture.dimensions();
    if width == 0 || height == 0 {
        return Err(REFUSED.into());
    }
    let picture = match width.max(height) > MAX_SIDE {
        true => {
            let scale = MAX_SIDE as f64 / width.max(height) as f64;
            let fit = |side: u32| ((side as f64 * scale).round() as u32).clamp(1, MAX_SIDE);
            image::imageops::resize(
                &picture,
                fit(width),
                fit(height),
                image::imageops::FilterType::Lanczos3,
            )
        }
        false => picture,
    };
    let (width, height) = picture.dimensions();
    let side = width.max(height);
    let mut square = image::RgbaImage::new(side, side);
    let (x, y) = ((side - width) / 2, (side - height) / 2);
    image::imageops::overlay(&mut square, &picture, x as i64, y as i64);
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(square)
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| format!("no pude guardar el logo: {e}"))?;
    Ok(out)
}

/// Decodes a raster picture, refusing one whose declared size would take more than
/// [`MAX_DECODED_SIDE`] pixels a side, so a small file cannot make the daemon allocate hundreds
/// of megabytes.
fn decode(bytes: &[u8], format: image::ImageFormat) -> Result<image::RgbaImage, String> {
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DECODED_SIDE);
    limits.max_image_height = Some(MAX_DECODED_SIDE);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map(|picture| picture.to_rgba8()).map_err(|_| REFUSED.to_string())
}

/// Draws an SVG at the largest size that fits [`MAX_SIDE`], keeping its proportions.
fn rasterize(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    // An SVG must never make the daemon read a local file it names in an `<image href>`.
    let mut options = resvg::usvg::Options::default();
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let tree = resvg::usvg::Tree::from_data(bytes, &options).map_err(|_| REFUSED.to_string())?;
    let size = tree.size();
    let longest = size.width().max(size.height());
    if !(longest.is_finite() && longest > 0.0) {
        return Err(REFUSED.into());
    }
    let scale = MAX_SIDE as f32 / longest;
    let width = ((size.width() * scale).round() as u32).clamp(1, MAX_SIDE);
    let height = ((size.height() * scale).round() as u32).clamp(1, MAX_SIDE);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height).ok_or(REFUSED)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for pixel in pixmap.pixels() {
        let color = pixel.demultiply();
        rgba.extend_from_slice(&[color.red(), color.green(), color.blue(), color.alpha()]);
    }
    image::RgbaImage::from_raw(width, height, rgba).ok_or_else(|| REFUSED.to_string())
}

/// The file a repository's logo is kept in: its name and a short hash of its path, so two
/// projects with the same folder name never share one.
pub fn file_for(dir: &Path, repo: &Path) -> PathBuf {
    // FNV-1a: the name must not change between builds, which `DefaultHasher` does not promise.
    let mut hash: u32 = 0x811c_9dc5;
    for byte in repo.to_string_lossy().bytes() {
        hash = (hash ^ byte as u32).wrapping_mul(0x0100_0193);
    }
    let name: String = crate::git::repo_name(repo)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    dir.join(format!("{name}-{hash:08x}.png"))
}

/// Reads `source`, checks it is a logo, and writes it for `repo` under the logos folder,
/// whole and then renamed. Answers the file written.
pub fn install(repo: &Path, source: &Path) -> Result<PathBuf, String> {
    install_into(&dir(), repo, source)
}

pub fn install_into(dir: &Path, repo: &Path, source: &Path) -> Result<PathBuf, String> {
    let size = std::fs::metadata(source).map_err(|_| REFUSED.to_string())?.len();
    if size > MAX_BYTES || !source.is_file() {
        return Err(REFUSED.into());
    }
    let bytes = std::fs::read(source).map_err(|_| REFUSED.to_string())?;
    let png = square_png(&bytes)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("no pude preparar {}: {e}", dir.display()))?;
    let target = file_for(dir, repo);
    let partial = target.with_extension("png.part");
    std::fs::write(&partial, png)
        .and_then(|_| std::fs::rename(&partial, &target))
        .map_err(|e| format!("no pude guardar el logo: {e}"))?;
    Ok(target)
}

/// Deletes a logo file Hangar wrote; a file outside the logos folder is never touched.
pub fn remove(dir: &Path, file: &Path) {
    if file.parent() == Some(dir) {
        let _ = std::fs::remove_file(file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hangar-logo-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let picture = image::RgbaImage::from_pixel(width, height, image::Rgba([200, 30, 30, 255]));
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(picture)
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    fn decoded(bytes: &[u8]) -> image::RgbaImage {
        image::load_from_memory_with_format(bytes, image::ImageFormat::Png).unwrap().to_rgba8()
    }

    #[test]
    fn a_wide_png_becomes_a_transparent_square_of_at_most_128_px() {
        let out = decoded(&square_png(&png(400, 100)).unwrap());
        assert_eq!(out.dimensions(), (128, 128));
        assert_eq!(out.get_pixel(64, 0)[3], 0, "the band above the logo is transparent");
        assert_eq!(out.get_pixel(64, 64).0, [200, 30, 30, 255], "the logo itself is kept");
        let small = decoded(&square_png(&png(20, 10)).unwrap());
        assert_eq!(small.dimensions(), (20, 20), "a small logo is not blown up");
    }

    #[test]
    fn an_svg_is_drawn_into_the_square() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
            <rect width="10" height="10" fill="#00ff00"/></svg>"##;
        assert_eq!(kind(svg), Some(Kind::Svg));
        let out = decoded(&square_png(svg).unwrap());
        assert_eq!(out.dimensions(), (128, 128));
        assert_eq!(out.get_pixel(64, 64).0, [0, 255, 0, 255]);
    }

    #[test]
    fn other_files_and_large_ones_are_refused_with_the_reason() {
        assert_eq!(square_png(b"GIF89a....").unwrap_err(), REFUSED);
        assert_eq!(square_png(b"just text").unwrap_err(), REFUSED);
        let mut big = png(4, 4);
        big.resize(MAX_BYTES as usize + 1, 0);
        assert_eq!(square_png(&big).unwrap_err(), REFUSED);
        assert_eq!(kind(b"RIFF\0\0\0\0WEBPVP8 "), Some(Kind::Webp));
        assert_eq!(kind(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(Kind::Jpeg));
    }

    #[test]
    fn install_writes_the_logo_beside_the_others_and_remove_deletes_only_its_own() {
        let root = scratch("install");
        let (logos, source) = (root.join("logos"), root.join("mine.png"));
        std::fs::write(&source, png(300, 300)).unwrap();
        let repo = Path::new("/w/hangar");
        let file = install_into(&logos, repo, &source).unwrap();
        assert_eq!(file, file_for(&logos, repo));
        assert!(file.starts_with(&logos) && file.extension().is_some_and(|e| e == "png"));
        assert_eq!(decoded(&std::fs::read(&file).unwrap()).dimensions(), (128, 128));
        assert_ne!(file_for(&logos, repo), file_for(&logos, Path::new("/x/hangar")));
        std::fs::write(root.join("big.svg"), vec![b' '; MAX_BYTES as usize + 1]).unwrap();
        assert_eq!(install_into(&logos, repo, &root.join("big.svg")).unwrap_err(), REFUSED);
        assert_eq!(install_into(&logos, repo, &root.join("gone.png")).unwrap_err(), REFUSED);
        remove(&logos, &source);
        assert!(source.is_file(), "a file outside the logos folder stays");
        remove(&logos, &file);
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
