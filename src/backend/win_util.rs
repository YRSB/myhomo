//! Windows 平台共享工具：宽字符串转换与关闭即杀子进程的 Job Object。
//! 同时编入 myhomo 与 myhomo-helper 两个二进制，位置由各自的 crate 根决定。

#[cfg(windows)]
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 把子进程放进 KILL_ON_JOB_CLOSE 的 Job，使主程序退出、崩溃或被强杀时
/// 系统会随进程句柄关闭一并终止它，避免遗留占用端口的孤儿进程。
#[cfg(windows)]
pub fn attach_kill_on_close_job(
    child: &std::process::Child,
) -> Option<std::os::windows::io::OwnedHandle> {
    use std::ffi::c_void;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let configured = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast::<c_void>(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        let assigned = AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE);
        if configured == 0 || assigned == 0 {
            CloseHandle(job);
            return None;
        }
        Some(OwnedHandle::from_raw_handle(job as _))
    }
}

#[cfg(not(windows))]
pub fn attach_kill_on_close_job(_child: &std::process::Child) -> Option<()> {
    None
}
