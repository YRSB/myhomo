#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]
// The shared helper module also contains GUI-side client functions.
#![allow(dead_code)]

//! Standalone Helper binary installed alongside the GUI. Keeping it separate
//! from the GPUI application makes the service executable small and avoids
//! shipping the full desktop binary twice.

mod backend {
    #[path = "../../backend/build_info.rs"]
    pub mod build_info;
    #[path = "../../backend/helper.rs"]
    pub mod helper;
}

fn main() {
    if let Some(code) = backend::helper::try_run_cli() {
        std::process::exit(code);
    }
    std::process::exit(2);
}
