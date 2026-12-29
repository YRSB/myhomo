pub mod api;
pub mod autolaunch;
pub mod build_info;
pub mod config;
pub mod file_dialog;
pub mod geo;
pub mod helper;
pub mod hotkeys;
pub mod kernel;
pub mod net;
pub mod system_proxy;
pub mod touch;
pub mod tray;
pub mod update;
pub mod usage;

pub fn shutdown() {
    kernel::stop_global();
    hotkeys::shutdown();
    system_proxy::restore_if_applied();
}
