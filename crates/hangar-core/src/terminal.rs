//! What runs in a terminal and the session that runs it, without the widget that draws it.

use std::path::PathBuf;

pub mod drawn;
pub mod glide;
pub mod keys;
pub mod palette;
pub mod session;
pub mod shell;

/// How much history each terminal keeps. It is allocated per terminal, so the cost is paid by
/// every open session at once, visible or not, and it is walked again on every resize. Three
/// thousand lines hold well past an agent's last answer, and the whole conversation is in chat
/// mode anyway; a full one costs about 8 MB at 120 columns instead of 14.
pub const SCROLLBACK_LINES: usize = 3_000;

/// What runs in a terminal. `env` is the whole environment.
pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
}
