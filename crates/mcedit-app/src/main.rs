#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod editor;
mod external_api;
mod jobs;
mod keybinds;
#[cfg(target_os = "macos")]
mod macos_url;
mod streaming;
mod tools;
mod ui;
mod uuid_resolver;
#[cfg(target_os = "linux")]
mod wayland_dnd;

use std::path::PathBuf;

pub enum LaunchTarget {
    /// Direct filesystem world path passed manually on the command line.
    DirectPath(PathBuf),
    /// External URL (`mcedit://...` or `file://...`) subject to External API guardrails.
    ExternalUrl(String),
}

fn main() {
    tracing_subscriber::fmt().init();

    let mut new_window = false;
    let mut raw_target: Option<String> = None;
    for arg in std::env::args().skip(1) {
        if arg == "--new-window" {
            new_window = true;
        } else if raw_target.is_none() && !arg.starts_with("-psn_") {
            // Ignore macOS LaunchServices legacy `-psn_*` process serial number args
            raw_target = Some(arg);
        }
    }

    if let Some(target) = &raw_target
        && !new_window
        && external_api::try_forward_to_running_instance(target)
    {
        return;
    }

    let launch = raw_target.map(|arg| {
        if external_api::is_url_like(&arg) {
            LaunchTarget::ExternalUrl(arg)
        } else {
            LaunchTarget::DirectPath(PathBuf::from(arg))
        }
    });

    if let Err(err) = app::McEditApp::run(launch) {
        eprintln!("MCEdit failed to start: {err}");
        std::process::exit(1);
    }
}
