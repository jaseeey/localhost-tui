//! An unofficial terminal interface for localhost. It drives the same daemon,
//! Projects and Services as the desktop app and `localhost mcp`.

pub mod app;
mod clipboard;
pub mod connection;
#[cfg(test)]
mod fixtures;
pub mod keep_alive;
pub mod log_view;
pub mod runtime;
pub mod session;
mod text_input;
pub mod ui;
