#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

#[path = "../backend/build_info.rs"]
pub mod build_info;
#[path = "../backend/helper.rs"]
pub mod helper;
#[path = "../backend/win_util.rs"]
pub mod win_util;

fn main() {
    if let Some(code) = helper::try_run_cli() {
        std::process::exit(code);
    }
    std::process::exit(2);
}
