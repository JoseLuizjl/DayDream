//! Local MCP server for DayDream.
//!
//! The server listens on the loopback interface only, requires a bearer token
//! and rejects requests from web pages. Its tools edit the same [`Session`] as
//! the desktop interface and reach the disk only through named files in the
//! projects folder.

mod files;
mod host;
mod server;
mod tools;

pub use files::{check_name, list_projects};
pub use host::{CaptureRequest, Host, MAX_CAPTURE};
pub use server::{Server, valid_token};

pub use daydream_core::Session;
