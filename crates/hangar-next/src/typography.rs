//! The type scale every view picks from, after T3 Code's: one sans family (Inter) for the
//! interface on every system, JetBrains Mono only for code, paths, the terminal and the editor.
//! `docs/typography.md` lists where each step is used and the numbers it was taken from.

use iced::widget::text::LineHeight;
use iced::{Element, Font, font};

/// The interface font, bundled so Windows and Linux draw the same letters.
pub const UI: Font = Font::with_name("Inter");
pub const UI_MEDIUM: Font = Font { weight: font::Weight::Medium, ..UI };
pub const UI_STRONG: Font = Font { weight: font::Weight::Semibold, ..UI };

/// Every font the window loads at startup: Inter in the weights the views use, JetBrains Mono
/// for code and terminals, Noto Sans Symbols 2 for the state glyphs, Lucide for the icons.
pub const FONTS: [&[u8]; 9] = [
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Inter-Italic.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../assets/fonts/NotoSansSymbols2-Regular.ttf"),
    crate::icons::BYTES,
];

/// Badges and the digit before a chip (T3's `text-3xs`).
pub const TINY: f32 = 10.0;
/// Metadata, counters, key hints and section labels (T3's `text-2xs`).
pub const MICRO: f32 = 11.0;
/// Secondary lines, buttons, branches and tooltips (T3's `text-xs`, its most used size).
pub const SMALL: f32 = 12.0;
/// Default interface text and code (T3's code size).
pub const BODY: f32 = 13.0;
/// Prose and the titles of cards and dialogs (T3's `text-sm`, the chat's size).
pub const READ: f32 = 14.0;
/// Headings of panels and overlays (T3's `text-base`).
pub const HEADING: f32 = 16.0;
/// The largest title (T3's `text-xl`).
pub const TITLE: f32 = 20.0;

/// Single lines of interface text.
pub const UI_LINE: LineHeight = LineHeight::Relative(1.4);
/// Text read as paragraphs: tooltips, notes, the hover card (T3's `leading-relaxed` is 1.625).
pub const READ_LINE: LineHeight = LineHeight::Relative(1.625);
/// Headings, which sit tighter than the text under them (T3's markdown headings: 1.3).
pub const HEADING_LINE: LineHeight = LineHeight::Relative(1.3);

/// A link outside the conversation, as T3 draws them: the accent color, underlined only while
/// the pointer is on it. The caller wraps it in the button or mouse area that opens it.
pub fn link<'a, M: 'a>(label: String, size: f32, accent: iced::Color) -> Element<'a, M> {
    use iced::widget::{hover, rich_text, span, text};
    let plain = text(label.clone()).size(size).color(accent).wrapping(text::Wrapping::None);
    let underlined =
        rich_text::<(), M, _, _>([span::<(), Font>(label).underline(true).color(accent)])
            .size(size)
            .wrapping(text::Wrapping::None);
    hover(plain, underlined)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::graphics::text::cosmic_text::fontdb;
    use iced::advanced::graphics::text::font_system;

    fn load() {
        let mut system = font_system().write().expect("the font system");
        for bytes in FONTS {
            system.load_font(std::borrow::Cow::Borrowed(bytes));
        }
    }

    /// The face fontdb picks for Inter at `weight` and `style`, as (weight, italic).
    fn picked(weight: u16, style: fontdb::Style) -> Option<(u16, bool)> {
        load();
        let mut system = font_system().write().expect("the font system");
        let db = system.raw().db();
        let query = fontdb::Query {
            families: &[fontdb::Family::Name("Inter")],
            weight: fontdb::Weight(weight),
            style,
            ..fontdb::Query::default()
        };
        let id = db.query(&query)?;
        let face = db.face(id)?;
        let named_inter = face.families.iter().any(|(name, _)| name == "Inter");
        named_inter.then_some((face.weight.0, face.style == fontdb::Style::Italic))
    }

    /// Text glued to a code chip keeps its own face, and the chip keeps the mono one: one
    /// all-ASCII word used to be shaped with the font of its first span.
    #[test]
    fn text_glued_to_a_code_chip_keeps_its_own_face() {
        use iced::advanced::graphics::text::cosmic_text::{
            Attrs, Buffer, Family, Metrics, Shaping, Weight,
        };
        load();
        let mut system = font_system().write().expect("the font system");
        let fs = system.raw();
        let inter = Attrs::new().family(Family::Name("Inter")).weight(Weight::SEMIBOLD);
        let mono = Attrs::new().family(Family::Name("JetBrains Mono"));
        let pieces = crate::chat::markup::pieces("<b>en (<tt>ship</tt>):</b>");
        let spans: Vec<(String, Attrs)> = pieces
            .iter()
            .enumerate()
            .map(|(at, piece)| {
                let attrs = if piece.code { mono.clone() } else { inter.clone() };
                (piece.drawn(), attrs.metadata(at))
            })
            .collect();
        let mut buffer = Buffer::new(fs, Metrics::new(15.0, 24.0));
        buffer.set_size(fs, Some(800.0), None);
        buffer.set_rich_text(
            fs,
            spans.iter().map(|(said, attrs)| (said.as_str(), attrs.clone())),
            &inter,
            Shaping::Advanced,
            None,
        );
        buffer.shape_until_scroll(fs, false);
        let glyphs: Vec<_> = buffer.layout_runs().flat_map(|run| run.glyphs.iter()).collect();
        let face = |span: usize| -> Vec<_> {
            glyphs.iter().filter(|g| g.metadata == span && g.w > 0.0).map(|g| g.font_id).collect()
        };
        let before = face(0);
        assert!(face(2).iter().all(|id| *id == before[0]), "the brackets after the chip");
        assert!(face(1).iter().all(|id| *id != before[0]), "the chip itself");
    }

    #[test]
    fn inter_is_bundled_in_every_weight_the_views_ask_for() {
        assert_eq!(picked(400, fontdb::Style::Normal), Some((400, false)));
        assert_eq!(picked(500, fontdb::Style::Normal), Some((500, false)), "UI_MEDIUM");
        assert_eq!(picked(600, fontdb::Style::Normal), Some((600, false)), "UI_STRONG");
        assert_eq!(
            picked(400, fontdb::Style::Italic),
            Some((400, true)),
            "italic, which the conversation asks for"
        );
    }

    #[test]
    fn the_scale_climbs_and_reading_lines_are_looser_than_interface_lines() {
        let scale = [TINY, MICRO, SMALL, BODY, READ, HEADING, TITLE];
        assert!(scale.windows(2).all(|w| w[0] < w[1]), "{scale:?}");
        let relative = |l: LineHeight| match l {
            LineHeight::Relative(r) => r,
            LineHeight::Absolute(_) => panic!("relative heights scale with the size"),
        };
        assert!(relative(HEADING_LINE) < relative(UI_LINE));
        assert!((1.6..=1.7).contains(&relative(READ_LINE)));
    }
}
