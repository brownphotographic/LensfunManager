// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // The doctor re-runs this executable as `__probe` to load each app's own
    // liblensfun in an isolated child process.
    if let Some(code) = lfm_core::maybe_run_probe_child() {
        std::process::exit(code);
    }
    lfm_app_lib::run();
}
