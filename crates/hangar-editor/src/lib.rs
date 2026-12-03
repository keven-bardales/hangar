//! The code editor and diff views of hangar-next.
//!
//! The host owns an [`Editor`] per open file, feeds it the messages [`view`] produces and
//! calls [`Editor::poll`] while [`Editor::busy`]. Language features come through the
//! [`LanguageHost`] trait the host implements over the daemon. A review is a [`DiffView`]
//! drawn by [`diff_view::view`].

pub mod buffer;
pub mod diff;
pub mod diff_view;
pub mod editor;
pub mod find;
pub mod glide;
pub mod glue;
pub mod highlight;
pub mod keymap;
pub mod language;
pub mod layout;
pub mod ops;
pub mod placed;
pub mod theme;
pub mod view;

pub use diff::DiffView;
pub use editor::{Editor, Message, Outcome};
pub use glue::{LanguageHost, NoLanguage};
pub use theme::Theme;
pub use view::view;
