//! The part of Hangar that needs no window: config and saved sessions, agent status, the
//! control files the CLI and hooks write, transcripts, git, and the terminal session that runs
//! a child on a PTY. The GTK app and the session daemon both build on it.

pub mod accounts;
pub mod agent;
pub mod artifacts;
pub mod awake;
pub mod browser;
pub mod chat;
pub mod chats;
pub mod clock;
pub mod config;
pub mod context;
pub mod control;
pub mod files;
pub mod git;
pub mod ids;
pub mod link_details;
pub mod links;
pub mod logo;
pub mod notify;
pub mod pairing;
pub mod palette;
pub mod pane;
pub mod phone;
pub mod platform;
pub mod portless;
pub mod pr;
pub mod runs;
pub mod search;
pub mod session_links;
pub mod settings;
pub mod shell_integration;
pub mod speech;
pub mod status;
pub mod symbols;
pub mod tailscale;
pub mod terminal;
pub mod theme;
pub mod turn;
pub mod usage;
pub mod vcs;
pub mod view;
