//! A Claude Code session's conversation, for every Hangar client.
//!
//! The GTK window, the GPU client and the phone page all show the same thing: the turns of a
//! transcript, its tool calls closed to one line, and the footer that says whether the agent
//! needs him. This crate is that, without a toolkit, so each client only draws.
//!
//! - [`preview`] counts what an edit changed and reads its hunks back when a row opens.
//! - [`reader`] follows the transcript file by byte offset: the tail first, then only what
//!   was appended, and older pages on demand.
//! - [`model`] turns lines into turns, the same turns `hangar_core::chat::parse` gives.
//! - [`window`] is what a client drives from a worker thread: a bounded window of turns with
//!   their markdown parsed, and updates that name exactly what to add or redraw.
//! - [`subagents`] reads what each subagent is doing now from its own transcript.
//! - [`crew`] follows a session's subagents: which ones work, and since when.
//! - [`tasks`] finds a session's subagents and background commands.
//! - [`harness`] reads the lines Claude Code writes under his role (task notifications,
//!   command echoes, shell mode, compactions) into kinds the clients draw as compact rows.
//! - [`media`] lists every picture, file and folder a conversation shared, for the media
//!   panel, with screenshots taken close together grouped.
//! - [`components`] reads the `hangar` fences an agent draws with: charts, flows, cards.
//! - [`md`] parses a message into blocks a client turns into widgets.
//! - [`pasted`] names a long paste by what it holds, for the box's chip and his turn's card.
//! - [`links`] names a GitHub, Linear, Jira or ClickUp link by what it points to.
//!
//! Finding a session's transcript in `~/.claude` or `~/.claude-work` is
//! [`hangar_core::chat::transcript`]; it is re-exported here so a client needs one crate.

pub mod components;
pub mod crew;
pub mod harness;
pub mod links;
pub mod md;
pub mod media;
pub mod model;
pub mod pasted;
pub mod preview;
pub mod reader;
pub mod subagents;
pub mod tasks;
pub mod window;

pub use hangar_core::chat::{Need, Speaker, Step, Tool, Turn, transcript, transcript_in};
pub use harness::{Harness, TaskNote, TaskStatus};
pub use model::{Change, Conversation, Entry, Image, TurnId};
pub use preview::{DiffLine, Mark, Preview};
pub use reader::{Line, Poll, TranscriptReader};
pub use subagents::Activity;
pub use tasks::{Background, Subagent, background_in, ending, subagents_of};
pub use window::{Follower, StepsLine, Update, View};
