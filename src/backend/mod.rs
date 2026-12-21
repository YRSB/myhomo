pub mod api;
pub mod build_info;
pub mod config;
pub mod file_dialog;
pub mod helper;
pub mod kernel;
pub mod system_proxy;
pub mod touch;
pub mod tray;

pub fn shutdown() {
    kernel::stop_global();
    system_proxy::restore_if_applied();
}
