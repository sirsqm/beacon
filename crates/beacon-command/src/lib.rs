//! Structured editing commands and editor session state.
//!
//! The command layer is the contract between user interfaces, automation, and
//! the project model. It is deliberately independent of any UI toolkit and
//! serializable so the same operations can be driven by an MCP server.

#![forbid(unsafe_code)]

mod command;
mod editor;
mod error;
mod result;

pub use command::{COMMAND_NAMES, Command};
pub use editor::{Editor, EditorHistory, HistoryEntry, MAX_UNDO_DEPTH};
pub use error::CommandError;
pub use result::{CommandBatchResult, CommandResult, EntityRef};
