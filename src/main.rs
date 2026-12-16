#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod functions;

pub use functions::{
    app, controller, icons, notify, qbit, selfinstall, state, tray, winapi, window, winget,
};

use anyhow::Result;

fn main() -> Result<()> {
    app::run()
}
