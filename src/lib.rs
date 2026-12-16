//! An unofficial terminal interface for localhost. It drives the same daemon,
//! Projects and Services as the desktop app and `localhost mcp`.

pub mod app;
mod clipboard;
pub mod connection;
mod editor;
mod editor_view;
mod environment_form;
#[cfg(test)]
mod fixtures;
pub mod keep_alive;
mod keep_alive_unit;
pub mod log_view;
mod project_form;
pub mod runtime;
mod scroll_bar;
mod service_form;
pub mod session;
mod text_input;
pub mod ui;
mod variables;
