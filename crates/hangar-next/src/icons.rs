//! The window's icons: Lucide's line icons (ISC license, `assets/fonts/Lucide-ISC.txt`), the set
//! T3 Code draws. They come as a font cut down to the icons below, so an icon is a text that takes
//! its button's color and size and lines up with the words beside it. Emoji he or an agent writes
//! stay emoji; only the window's own icons come from here. `docs/ui.md` says which icon means what.

use iced::widget::text::{self, LineHeight};
use iced::{Color, Font, alignment};

/// The bundled subset of Lucide's `lucide.ttf`, loaded with the interface fonts.
pub const BYTES: &[u8] = include_bytes!("../assets/fonts/Lucide.ttf");
pub const FONT: Font = Font::with_name("lucide");
/// The size of an icon in buttons, rows and headers (T3's `size-4`).
pub const SIZE: f32 = 16.0;
/// The size beside small text: chips, counters, row metadata (T3's `size-3.5`).
pub const SMALL: f32 = 14.0;
/// The size inside 11 and 12 px text: disclosure chevrons, a branch before its name.
pub const TINY: f32 = 12.0;

/// Every icon the window draws, named for what it stands for; `lucide()` gives Lucide's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Close,
    ChevronDown,
    ChevronRight,
    Bell,
    Image,
    Pin,
    Paperclip,
    MapPin,
    Coffee,
    Focus,
    Globe,
    PanelRight,
    Keyboard,
    Terminal,
    Message,
    FolderTree,
    Diff,
    History,
    Branch,
    Search,
    External,
    Refresh,
    FolderPlus,
    FilePlus,
    Mic,
    Stop,
    Check,
    Play,
    Clock,
    Attention,
    ArrowUp,
    Plus,
    Quote,
    Archive,
    File,
    Folder,
    Filter,
    Minimize,
    Sliders,
    Sparkles,
    Alert,
    Failed,
    ArrowDown,
    ArrowLeft,
    Menu,
    PanelLeftClose,
    PanelLeftOpen,
    FoldAll,
    UnfoldAll,
    FileText,
    Info,
    FolderOpen,
    Code,
    More,
    Columns,
    Commit,
    PullRequest,
}

impl Icon {
    #[cfg(test)]
    pub const ALL: [Icon; 57] = [
        Icon::Close,
        Icon::ChevronDown,
        Icon::ChevronRight,
        Icon::Bell,
        Icon::Image,
        Icon::Pin,
        Icon::Paperclip,
        Icon::MapPin,
        Icon::Coffee,
        Icon::Focus,
        Icon::Globe,
        Icon::PanelRight,
        Icon::Keyboard,
        Icon::Terminal,
        Icon::Message,
        Icon::FolderTree,
        Icon::Diff,
        Icon::History,
        Icon::Branch,
        Icon::Search,
        Icon::External,
        Icon::Refresh,
        Icon::FolderPlus,
        Icon::FilePlus,
        Icon::Mic,
        Icon::Stop,
        Icon::Check,
        Icon::Play,
        Icon::Clock,
        Icon::Attention,
        Icon::ArrowUp,
        Icon::Plus,
        Icon::Quote,
        Icon::Archive,
        Icon::File,
        Icon::Folder,
        Icon::Filter,
        Icon::Minimize,
        Icon::Sliders,
        Icon::Sparkles,
        Icon::Alert,
        Icon::Failed,
        Icon::ArrowDown,
        Icon::ArrowLeft,
        Icon::Menu,
        Icon::PanelLeftClose,
        Icon::PanelLeftOpen,
        Icon::FoldAll,
        Icon::UnfoldAll,
        Icon::FileText,
        Icon::Info,
        Icon::FolderOpen,
        Icon::Code,
        Icon::More,
        Icon::Columns,
        Icon::Commit,
        Icon::PullRequest,
    ];

    /// The icon's character in the bundled font and Lucide's name for it.
    const fn parts(self) -> (&'static str, &'static str) {
        match self {
            Icon::Close => ("\u{e1b2}", "x"),
            Icon::ChevronDown => ("\u{e06d}", "chevron-down"),
            Icon::ChevronRight => ("\u{e06f}", "chevron-right"),
            Icon::Bell => ("\u{e059}", "bell"),
            Icon::Image => ("\u{e0f6}", "image"),
            Icon::Pin => ("\u{e259}", "pin"),
            Icon::Paperclip => ("\u{e12d}", "paperclip"),
            Icon::MapPin => ("\u{e111}", "map-pin"),
            Icon::Coffee => ("\u{e096}", "coffee"),
            Icon::Focus => ("\u{e29e}", "focus"),
            Icon::Globe => ("\u{e0e8}", "globe"),
            Icon::PanelRight => ("\u{e431}", "panel-right"),
            Icon::Keyboard => ("\u{e284}", "keyboard"),
            Icon::Terminal => ("\u{e20a}", "square-terminal"),
            Icon::Message => ("\u{e117}", "message-square"),
            Icon::FolderTree => ("\u{e33c}", "folder-tree"),
            Icon::Diff => ("\u{e359}", "git-compare"),
            Icon::History => ("\u{e1f5}", "history"),
            Icon::Branch => ("\u{e0e2}", "git-branch"),
            Icon::Search => ("\u{e151}", "search"),
            Icon::External => ("\u{e0b9}", "external-link"),
            Icon::Refresh => ("\u{e145}", "refresh-cw"),
            Icon::FolderPlus => ("\u{e0d9}", "folder-plus"),
            Icon::FilePlus => ("\u{e0c9}", "file-plus"),
            Icon::Mic => ("\u{e118}", "mic"),
            Icon::Stop => ("\u{e167}", "square"),
            Icon::Check => ("\u{e06c}", "check"),
            Icon::Play => ("\u{e13c}", "play"),
            Icon::Clock => ("\u{e087}", "clock"),
            Icon::Attention => ("\u{e345}", "circle-dot"),
            Icon::ArrowUp => ("\u{e04a}", "arrow-up"),
            Icon::Plus => ("\u{e13d}", "plus"),
            Icon::Quote => ("\u{e239}", "quote"),
            Icon::Archive => ("\u{e041}", "archive"),
            Icon::File => ("\u{e0c0}", "file"),
            Icon::Folder => ("\u{e0d7}", "folder"),
            Icon::Filter => ("\u{e460}", "list-filter"),
            Icon::Minimize => ("\u{e11b}", "minimize-2"),
            Icon::Sliders => ("\u{e29a}", "sliders-horizontal"),
            Icon::Sparkles => ("\u{e412}", "sparkles"),
            Icon::Alert => ("\u{e077}", "circle-alert"),
            Icon::Failed => ("\u{e084}", "circle-x"),
            Icon::ArrowDown => ("\u{e042}", "arrow-down"),
            Icon::ArrowLeft => ("\u{e048}", "arrow-left"),
            Icon::Menu => ("\u{e115}", "menu"),
            Icon::PanelLeftClose => ("\u{e21c}", "panel-left-close"),
            Icon::PanelLeftOpen => ("\u{e21d}", "panel-left-open"),
            Icon::FoldAll => ("\u{e228}", "chevrons-down-up"),
            Icon::UnfoldAll => ("\u{e211}", "chevrons-up-down"),
            Icon::FileText => ("\u{e0cc}", "file-text"),
            Icon::Info => ("\u{e0f9}", "info"),
            Icon::FolderOpen => ("\u{e247}", "folder-open"),
            Icon::Code => ("\u{e206}", "code-xml"),
            Icon::More => ("\u{e0b6}", "ellipsis"),
            Icon::Columns => ("\u{e098}", "columns-2"),
            Icon::Commit => ("\u{e0e3}", "git-commit-horizontal"),
            Icon::PullRequest => ("\u{e0e5}", "git-pull-request"),
        }
    }

    /// The icon's character in the bundled font; tests find and click buttons by it.
    pub const fn glyph(self) -> &'static str {
        self.parts().0
    }

    /// Lucide's own name for the icon, to find it on lucide.dev.
    #[cfg(test)]
    pub const fn lucide(self) -> &'static str {
        self.parts().1
    }
}

/// `icon` at `size` in `color`, in a square box as tall as it is wide with the glyph centered,
/// so a row of icons and words lines up on its middle.
pub fn icon<'a>(icon: Icon, size: f32, color: Color) -> text::Text<'a> {
    text::Text::new(icon.glyph())
        .font(FONT)
        .size(size)
        .line_height(LineHeight::Absolute(size.into()))
        .width(size)
        .height(size)
        .align_x(alignment::Horizontal::Center)
        .align_y(alignment::Vertical::Center)
        .color(color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::graphics::text::cosmic_text::{self, fontdb};

    #[test]
    fn every_icon_is_in_the_bundled_font_once() {
        let mut db = fontdb::Database::new();
        db.load_font_data(BYTES.to_vec());
        let face = db.faces().next().expect("the font parses");
        let named = face.families.iter().any(|(name, _)| name == "lucide");
        assert!(named, "FONT names this family: {:?}", face.families);
        let font = cosmic_text::Font::new(&db, face.id, face.weight).expect("the font loads");
        let charmap = font.as_swash().charmap();
        let mut seen = std::collections::HashSet::new();
        for icon in Icon::ALL {
            assert_eq!(icon.glyph().chars().count(), 1, "{icon:?}");
            let c = icon.glyph().chars().next().map_or(0, u32::from);
            assert_ne!(charmap.map(c), 0, "{icon:?} ({}) is in Lucide.ttf", icon.lucide());
            assert!(seen.insert(c), "{icon:?} shares its character");
        }
    }

    #[test]
    fn icons_sit_in_the_private_use_area_so_no_text_is_drawn_as_one() {
        for icon in Icon::ALL {
            let c = icon.glyph().chars().next().map_or(0, u32::from);
            assert!((0xE000..=0xF8FF).contains(&c), "{icon:?}");
        }
    }
}
