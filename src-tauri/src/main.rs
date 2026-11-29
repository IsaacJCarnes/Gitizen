// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// Starts Gitizen (see `gitizen_lib::run`).
fn main() {
    gitizen_lib::run()
}
