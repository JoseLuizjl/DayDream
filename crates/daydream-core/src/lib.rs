//! Character state, geometry and persistence for DayDream.
//!
//! [`Session`] is the single owner of a character. The desktop interface and
//! the MCP server are both clients of it, so they share validation, undo
//! history and geometry.

pub mod appearance;
pub mod asset;
pub mod command;
pub mod document;
pub mod error;
pub mod evaluate;
pub mod export;
pub mod expression;
pub mod groom;
pub mod model;
pub mod pick;
pub mod project;
pub mod scene;
pub mod sculpt;
pub mod session;
pub mod solver;
pub mod view;

pub use command::Command;
pub use document::{Configuration, Document};
pub use error::{Error, Result};
pub use model::Model;
pub use session::{Origin, Session};
