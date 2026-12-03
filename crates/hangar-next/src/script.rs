//! What `--open`, `--type`, `--split`, `--theme` and `--screenshot` ask the window to do on
//! its own, so a change can be checked and photographed on a trial profile without driving
//! the desktop's mouse and keyboard, which belong to whoever sits at the machine.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Script {
    /// Opens the card with this number (1 is the first in the sidebar) once sessions arrive.
    pub open: Option<usize>,
    /// Opens the session with this id once sessions arrive, whatever its place in the
    /// sidebar, which moves as sessions change state.
    pub open_session: Option<String>,
    /// Typed into the opened session once it is attached; `\n` is Enter.
    pub typed: Option<String>,
    /// Splits the main area beside before opening, so two panes show.
    pub split: bool,
    /// Presses the leader at start and opens its guide at once.
    pub leader: bool,
    /// Opens a view once sessions arrive: options, palette, bandeja, away, list, menu, hover.
    pub view: Option<String>,
    /// Saves a picture of the window here after this many seconds, then closes it.
    pub screenshot: Option<(PathBuf, u64)>,
    /// Draws the window in this theme of the brand tokens, `dark` or `light`, instead of the
    /// tokens' default, so a picture can show either.
    pub theme: Option<String>,
    /// Said in the window's notice line at start: why it opened as it did after a crash.
    /// Set by `main`, never by an argument.
    pub notice: Option<String>,
}

impl Script {
    /// Reads the script options among the arguments, leaving the rest in `rest`.
    pub fn parse(args: &[String], rest: &mut Vec<String>) -> Result<Script, String> {
        let mut script = Script::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value =
                |name: &str| args.next().cloned().ok_or_else(|| format!("{name} needs a value"));
            match arg.as_str() {
                "--open" => {
                    let n = value("--open")?;
                    let n = n.parse().map_err(|_| format!("--open {n:?} is not a number"))?;
                    script.open = Some(n);
                }
                "--open-session" => script.open_session = Some(value("--open-session")?),
                "--type" => script.typed = Some(value("--type")?.replace("\\n", "\n")),
                "--split" => script.split = true,
                "--leader" => script.leader = true,
                "--view" => script.view = Some(value("--view")?),
                "--theme" => {
                    let theme = value("--theme")?;
                    if theme != "dark" && theme != "light" {
                        return Err(format!("--theme {theme:?} is not dark or light"));
                    }
                    script.theme = Some(theme);
                }
                "--screenshot" => {
                    let path = PathBuf::from(value("--screenshot")?);
                    let seconds = value("--screenshot")?;
                    let seconds = seconds
                        .parse()
                        .map_err(|_| format!("--screenshot seconds {seconds:?} is not a number"))?;
                    script.screenshot = Some((path, seconds));
                }
                _ => rest.push(arg.clone()),
            }
        }
        Ok(script)
    }
}

/// Writes straight RGBA pixels as a PNG.
pub fn save_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())
}

/// Reads a PNG as straight RGBA with its width and height; `None` for anything else.
pub fn decode_png(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer).ok()?;
    buffer.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buffer,
        png::ColorType::Rgb => buffer.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        _ => return None,
    };
    Some((rgba, info.width, info.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn script_options_are_read_and_the_rest_left_alone() {
        let mut rest = Vec::new();
        let args = strings(&[
            "--profile",
            "p",
            "--open",
            "2",
            "--type",
            "ls\\n",
            "--split",
            "--leader",
            "--screenshot",
            "a.png",
            "4",
        ]);
        let script = Script::parse(&args, &mut rest).unwrap();
        assert_eq!(rest, strings(&["--profile", "p"]));
        assert_eq!(script.open, Some(2));
        assert_eq!(script.typed.as_deref(), Some("ls\n"));
        assert!(script.split && script.leader);
        assert_eq!(script.screenshot, Some((PathBuf::from("a.png"), 4)));
        assert!(Script::parse(&strings(&["--open", "x"]), &mut rest).is_err());
        assert!(Script::parse(&strings(&["--screenshot", "a.png"]), &mut rest).is_err());
    }

    #[test]
    fn the_theme_is_dark_or_light_and_nothing_else() {
        let mut rest = Vec::new();
        let light = Script::parse(&strings(&["--theme", "light"]), &mut rest).unwrap();
        assert_eq!(light.theme.as_deref(), Some("light"));
        assert!(rest.is_empty());
        assert_eq!(Script::parse(&[], &mut rest).unwrap().theme, None);
        assert!(Script::parse(&strings(&["--theme", "blue"]), &mut rest).is_err());
        assert!(Script::parse(&strings(&["--theme"]), &mut rest).is_err());
    }

    #[test]
    fn a_session_is_opened_by_its_id() {
        let mut rest = Vec::new();
        let script = Script::parse(&strings(&["--open-session", "a1"]), &mut rest).unwrap();
        assert_eq!(script.open_session.as_deref(), Some("a1"));
        assert_eq!(script.open, None);
        assert!(Script::parse(&strings(&["--open-session"]), &mut rest).is_err());
    }

    #[test]
    fn the_bundled_icon_decodes_at_256_pixels() {
        let (rgba, w, h) = decode_png(include_bytes!("../assets/icon-256.png")).unwrap();
        assert_eq!((w, h, rgba.len()), (256, 256, 256 * 256 * 4));
        assert!(iced::window::icon::from_rgba(rgba, w, h).is_ok());
        assert_eq!(decode_png(b"nope"), None);
    }

    #[test]
    fn a_picture_is_written_as_a_png() {
        let dir = std::env::temp_dir().join(format!("hangar-next-png-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("one.png");
        save_png(&path, 2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
