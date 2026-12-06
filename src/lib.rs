//! ymux: a terminal multiplexer for AI coding agents.
//!
//! Windows-first (ConPTY), cross-platform. Runs Claude Code, Codex, Gemini,
//! the Codeply harness or any CLI in split panes, shows which agent needs
//! you, lets agents message and drive each other over a local socket, and
//! measures prompt caching per pane through a local Anthropic proxy.

pub mod app;
pub mod cache;
pub mod cli;
pub mod conpty;
pub mod control;
#[cfg(feature = "gui")]
pub mod gui;
pub mod history;
pub mod hooks;
pub mod hub;
pub mod ipc;
pub mod keys;
pub mod layout;
pub mod pane;
pub mod protocol;
pub mod server;
pub mod skill;
pub mod telemetry;
pub mod tui;
pub mod web;
