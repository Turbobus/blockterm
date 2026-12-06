//! blockterm: a shell with blocks and a real input box, inside any terminal (see DESIGN.md).
//!
//! The binary is a thin wrapper around [`cli::run`].

pub mod cli;

mod app;
mod blocks;
mod clipboard;
mod event;
mod file_tree;
mod git;
mod herdr;
mod herdr_layout;
mod inbox;
mod input;
mod keymap;
mod platform;
mod resume;
mod search;
mod secrets;
mod session;
mod shell;
mod store;
mod terminal;
mod ui;
mod update;
