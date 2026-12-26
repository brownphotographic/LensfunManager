//! Lensfun Manager core. Everything the GUI and CLI do lives here; neither
//! front end contains logic of its own.

pub mod access;
pub mod adobe;
pub mod appimage;
pub mod apps;
pub mod contribute;
pub mod convert;
pub mod ctx;
pub mod dbscan;
pub mod detect;
pub mod doctor;
pub mod exif;
pub mod fit;
pub mod install;
pub mod lcp;
pub mod libinfo;
pub mod library;
pub mod lookup;
pub mod options;
pub mod probe;
pub mod render;
pub mod whatif;
pub mod xmldom;
pub mod xmlinspect;

/// Call first thing in `main` of any binary that embeds the core: handles
/// the hidden `__probe` child mode. Returns `Some(exit_code)` when it did.
pub fn maybe_run_probe_child() -> Option<i32> {
    (std::env::args().nth(1).as_deref() == Some("__probe")).then(probe::child_main)
}
