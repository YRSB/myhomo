#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

#[path = "../backend/build_info.rs"]
pub mod build_info;
#[path = "../backend/helper.rs"]
pub mod helper;
#[cfg(windows)]
#[path = "../backend/helper_service.rs"]
mod helper_service;
#[path = "../backend/win_util.rs"]
pub mod win_util;

fn main() {
    #[cfg(windows)]
    if let Some(code) = helper_service::try_run_service() {
        std::process::exit(code);
    }
    if let Some(code) = helper::try_run_cli() {
        std::process::exit(code);
    }
    std::process::exit(2);
}
