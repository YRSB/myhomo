use std::path::PathBuf;

/// 弹出系统的打开文件对话框；取消时返回 `None`。
///
/// 对话框会运行自己的模态消息循环，必须放在后台线程上调用：在 GPUI 主线程
/// 上直接调用会重入事件循环并触发借用 panic。`owner` 是主窗口的 HWND，
/// 让对话框保持属于主窗口（0 表示没有所有者）。
#[cfg(windows)]
fn pick_file(owner: isize, title: &str, filter: &str) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    let initialized = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        ) >= 0
    };
    let mut buffer = vec![0u16; 32768];
    let filter: Vec<u16> = filter.encode_utf16().collect();
    let title: Vec<u16> = format!("{title}\0").encode_utf16().collect();
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner as *mut core::ffi::c_void;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = buffer.as_mut_ptr();
    ofn.nMaxFile = buffer.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_EXPLORER
        | OFN_FILEMUSTEXIST
        | OFN_PATHMUSTEXIST
        | OFN_NOCHANGEDIR
        | OFN_HIDEREADONLY;
    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if initialized {
        unsafe { CoUninitialize() };
    }
    if ok == 0 {
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(0);
    Some(PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len])))
}

/// 弹出系统的保存文件对话框；取消时返回 `None`。
#[cfg(windows)]
fn save_file(
    owner: isize,
    title: &str,
    filter: &str,
    default_name: &str,
    default_ext: &str,
) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetSaveFileNameW, OFN_EXPLORER, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    let initialized = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        ) >= 0
    };
    let mut buffer = vec![0u16; 32768];
    let name: Vec<u16> = default_name.encode_utf16().collect();
    buffer[..name.len()].copy_from_slice(&name);
    let filter: Vec<u16> = filter.encode_utf16().collect();
    let title: Vec<u16> = format!("{title}\0").encode_utf16().collect();
    let ext: Vec<u16> = format!("{default_ext}\0").encode_utf16().collect();
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner as *mut core::ffi::c_void;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = buffer.as_mut_ptr();
    ofn.nMaxFile = buffer.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.lpstrDefExt = ext.as_ptr();
    ofn.Flags = OFN_EXPLORER
        | OFN_PATHMUSTEXIST
        | OFN_OVERWRITEPROMPT
        | OFN_NOCHANGEDIR
        | OFN_HIDEREADONLY;
    let ok = unsafe { GetSaveFileNameW(&mut ofn) };
    if initialized {
        unsafe { CoUninitialize() };
    }
    if ok == 0 {
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(0);
    Some(PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len])))
}

/// 选择一个 YAML 配置文件；取消时返回 `None`。
pub fn pick_yaml_file(owner: isize) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        pick_file(
            owner,
            "选择本地配置文件",
            "YAML 配置 (*.yaml;*.yml)\0*.yaml;*.yml\0所有文件 (*.*)\0*.*\0\0",
        )
    }
    #[cfg(not(windows))]
    {
        let _ = owner;
        None
    }
}

/// 选择一个 myhomo 备份文件；取消时返回 `None`。
pub fn pick_backup_file(owner: isize) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        pick_file(
            owner,
            "选择备份文件",
            "myhomo 备份 (*.json)\0*.json\0所有文件 (*.*)\0*.*\0\0",
        )
    }
    #[cfg(not(windows))]
    {
        let _ = owner;
        None
    }
}

/// 选择备份的保存位置；取消时返回 `None`。
pub fn save_backup_file(owner: isize, default_name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        save_file(
            owner,
            "导出备份",
            "myhomo 备份 (*.json)\0*.json\0\0",
            default_name,
            "json",
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (owner, default_name);
        None
    }
}

/// 选择日志导出的保存位置；取消时返回 `None`。
pub fn save_log_file(owner: isize, default_name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        save_file(
            owner,
            "导出日志",
            "文本文件 (*.txt)\0*.txt\0所有文件 (*.*)\0*.*\0\0",
            default_name,
            "txt",
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (owner, default_name);
        None
    }
}
