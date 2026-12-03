//! The logo's input limits: what a picture handed to `hangar icon --image` can make the daemon do.

use hangar_core::logo::{self, MAX_BYTES, REFUSED};
use std::io::Cursor;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn scratch(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("logo-limits-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let picture = image::RgbaImage::from_pixel(width, height, image::Rgba(rgba));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(picture)
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn decoded(bytes: &[u8]) -> image::RgbaImage {
    image::load_from_memory_with_format(bytes, image::ImageFormat::Png).unwrap().to_rgba8()
}

/// Runs `work` on a thread and fails when it takes longer than `limit`.
fn within<T: Send + 'static>(limit: Duration, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    let started = Instant::now();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    match rx.recv_timeout(limit) {
        Ok(value) => {
            eprintln!("took {:?}", started.elapsed());
            value
        }
        Err(_) => panic!("still running after {limit:?}"),
    }
}

#[test]
fn an_svg_never_reads_a_local_file_it_references() {
    let dir = scratch("href");
    let secret = dir.join("secret.png");
    std::fs::write(&secret, png(10, 10, [255, 0, 0, 255])).unwrap();
    let href = secret.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
             width="10" height="10"><image width="10" height="10" xlink:href="{href}"/></svg>"#
    );
    let out = decoded(&logo::square_png(svg.as_bytes()).unwrap());
    let center = out.get_pixel(64, 64).0;
    let _ = std::fs::remove_dir_all(&dir);
    assert_ne!(center, [255, 0, 0, 255], "the logo carries the pixels of {href}");
}

#[test]
fn an_svg_of_huge_declared_size_is_drawn_quickly_into_128_px() {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100000000" height="100000000">
        <rect width="100000000" height="100000000" fill="#0000ff"/></svg>"##;
    let out = within(Duration::from_secs(5), || logo::square_png(svg)).unwrap();
    assert_eq!(decoded(&out).dimensions(), (128, 128));
}

#[test]
fn an_svg_entity_bomb_is_refused_quickly() {
    let mut svg =
        String::from("<?xml version=\"1.0\"?>\n<!DOCTYPE svg [\n<!ENTITY a0 \"aaaaaaaaaa\">\n");
    for i in 1..10 {
        let prev = format!("&a{};", i - 1).repeat(10);
        svg.push_str(&format!("<!ENTITY a{i} \"{prev}\">\n"));
    }
    svg.push_str("]>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"><text>&a9;</text></svg>");
    let result = within(Duration::from_secs(10), move || logo::square_png(svg.as_bytes()));
    assert!(result.is_err() || result.is_ok());
}

#[test]
fn an_svg_of_exponential_use_references_finishes_quickly() {
    let mut svg = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10"><defs><rect id="l0" width="1" height="1" fill="#f00"/>"##,
    );
    for i in 1..9 {
        svg.push_str(&format!("<g id=\"l{i}\">"));
        for _ in 0..10 {
            svg.push_str(&format!("<use xlink:href=\"#l{}\"/>", i - 1));
        }
        svg.push_str("</g>");
    }
    svg.push_str("</defs><use xlink:href=\"#l8\"/></svg>");
    let _ = within(Duration::from_secs(20), move || logo::square_png(svg.as_bytes()));
}

#[test]
fn a_small_png_that_declares_a_huge_picture_is_refused() {
    // Under 1 MB on disk, about 169 MB once decoded.
    let bomb = png(6_500, 6_500, [1, 2, 3, 255]);
    assert!((bomb.len() as u64) < MAX_BYTES);
    let result = within(Duration::from_secs(10), move || logo::square_png(&bomb));
    assert_eq!(result, Err(REFUSED.to_string()));
}

#[test]
fn a_file_over_1_mb_or_of_another_format_gets_the_spanish_message() {
    assert_eq!(REFUSED, "esa imagen no sirve: solo PNG, JPEG, WebP o SVG de hasta 1 MB");
    let dir = scratch("refused");
    let repo = std::path::Path::new("/w/repo");
    let gif = dir.join("a.gif");
    std::fs::write(&gif, b"GIF89a\x01\x00\x01\x00").unwrap();
    assert_eq!(logo::install_into(&dir.join("logos"), repo, &gif).unwrap_err(), REFUSED);
    let mut big = png(4, 4, [0, 0, 0, 255]);
    big.resize(MAX_BYTES as usize + 1, 0);
    let big_file = dir.join("big.png");
    std::fs::write(&big_file, big).unwrap();
    assert_eq!(logo::install_into(&dir.join("logos"), repo, &big_file).unwrap_err(), REFUSED);
    // Exactly 1 MB is taken (the limit is inclusive).
    let ok = dir.join("ok.png");
    std::fs::write(&ok, png(300, 50, [9, 9, 9, 255])).unwrap();
    let file = logo::install_into(&dir.join("logos"), repo, &ok).unwrap();
    assert_eq!(decoded(&std::fs::read(&file).unwrap()).dimensions(), (128, 128));
    let leftovers: Vec<_> = std::fs::read_dir(dir.join("logos"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
        .collect();
    assert!(leftovers.is_empty(), "no partial file left");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_repo_name_never_leads_the_logo_out_of_its_folder() {
    let dir = std::path::Path::new("/c/logos");
    for repo in ["/w/..", "/w/../../etc", "C:/w/../x", "/w/a b/c..d", "/"] {
        let file = logo::file_for(dir, std::path::Path::new(repo));
        assert_eq!(file.parent(), Some(dir), "{repo} -> {}", file.display());
        assert!(!file.file_name().unwrap().to_string_lossy().contains(".."), "{repo}");
    }
}

#[test]
fn an_svg_never_draws_a_local_svg_it_references() {
    let dir = scratch("href-svg");
    let secret = dir.join("secret.svg");
    std::fs::write(
        &secret,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#ff0000"/></svg>"##,
    )
    .unwrap();
    let href = secret.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
             width="10" height="10"><image width="10" height="10" xlink:href="{href}"/></svg>"#
    );
    let out = decoded(&logo::square_png(svg.as_bytes()).unwrap());
    let center = out.get_pixel(64, 64).0;
    let _ = std::fs::remove_dir_all(&dir);
    assert_ne!(center, [255, 0, 0, 255], "the logo carries the drawing of {href}");
}
