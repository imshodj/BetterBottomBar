//! Settings, dates, files and how the islands are laid out. Nothing here knows about the desktop.
pub mod config;
pub mod date;
pub mod layout;
pub mod store;

pub use bbb_shapes::{color, geom, rect, Rect};
