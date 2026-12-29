//! 进程工作集内存采样。内核可能以 SYSTEM 身份运行，句柄打不开时回退系统进程快照。

/// 进程工作集内存（字节）。进程不存在或平台不支持时为 `None`。
/// Windows 下 OpenProcess 被拒（Helper 以 SYSTEM 启动的内核）时回退系统进程快照。
pub fn process_memory_bytes(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::ProcessStatus::{PROCESS_MEMORY_COUNTERS, GetProcessMemoryInfo};
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
        let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid) };
        if handle.is_null() {
            return process_memory_fallback(pid);
        }
        let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
        counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let ok = unsafe {
            GetProcessMemoryInfo(
                handle,
                &mut counters,
                std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            )
        };
        unsafe { CloseHandle(handle) };
        if ok != 0 {
            return Some(counters.WorkingSetSize as u64);
        }
        return process_memory_fallback(pid);
    }
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
                return Some(kb * 1024);
            }
        }
        return None;
    }
    #[allow(unreachable_code)]
    None
}

/// TUN 模式下内核由 Helper 服务以 SYSTEM 启动，界面进程无权打开其句柄，
/// 只能从系统进程快照读工作集。
#[cfg(all(windows, target_pointer_width = "64"))]
fn process_memory_fallback(pid: u32) -> Option<u64> {
    process_memory_snapshot(pid)
}

#[cfg(all(windows, not(target_pointer_width = "64")))]
fn process_memory_fallback(_pid: u32) -> Option<u64> {
    None
}

#[cfg(all(windows, target_pointer_width = "64"))]
fn process_memory_snapshot(pid: u32) -> Option<u64> {
    use std::ffi::c_void;
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQuerySystemInformation(
            class: u32,
            buffer: *mut c_void,
            length: u32,
            returned: *mut u32,
        ) -> i32;
    }
    // SystemProcessInformation
    const SYSTEM_PROCESS_INFORMATION: u32 = 5;
    let mut buf = vec![0u8; 512 * 1024];
    loop {
        let mut returned: u32 = 0;
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_PROCESS_INFORMATION,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut returned,
            )
        };
        if status == 0 {
            return working_set_in_snapshot(&buf, pid);
        }
        let needed = (returned as usize).max(buf.len() * 2);
        if needed <= buf.len() || needed > 64 * 1024 * 1024 {
            return None;
        }
        buf.resize(needed, 0);
    }
}

/// 在 SystemProcessInformation 快照中按 pid 找工作集（64 位布局）：
/// NextEntryOffset @0、UniqueProcessId @80、WorkingSetSize @144。
#[cfg(all(windows, target_pointer_width = "64"))]
fn working_set_in_snapshot(buf: &[u8], pid: u32) -> Option<u64> {
    fn read_u64(buf: &[u8], offset: usize) -> Option<u64> {
        buf.get(offset..offset + 8)
            .map(|bytes| u64::from_le_bytes(bytes.try_into().unwrap()))
    }
    let mut offset = 0usize;
    loop {
        let next = buf
            .get(offset..offset + 4)
            .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()))? as usize;
        if read_u64(buf, offset + 80) == Some(pid as u64) {
            return read_u64(buf, offset + 144);
        }
        if next == 0 {
            return None;
        }
        offset += next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The glob import of `gpui` shadows the built-in `#[test]`.
    use core::prelude::v1::test;

    #[test]
    fn process_memory_reads_current_process() {
        assert_eq!(process_memory_bytes(0), None);
        let bytes = process_memory_bytes(std::process::id()).expect("当前进程应可采样");
        assert!(bytes > 0);
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn working_set_snapshot_walks_entries() {
        // 两条目快照，间隔 160 字节；次条目 NextEntryOffset 为 0 表示结束。
        let mut buf = vec![0u8; 320];
        let put = |buf: &mut [u8], off: usize, val: u64| {
            buf[off..off + 8].copy_from_slice(&val.to_le_bytes())
        };
        buf[0..4].copy_from_slice(&160u32.to_le_bytes());
        put(&mut buf, 80, 111);
        put(&mut buf, 144, 222_000);
        put(&mut buf, 160 + 80, 333);
        put(&mut buf, 160 + 144, 444_000);
        assert_eq!(working_set_in_snapshot(&buf, 111), Some(222_000));
        assert_eq!(working_set_in_snapshot(&buf, 333), Some(444_000));
        assert_eq!(working_set_in_snapshot(&buf, 999), None);
        assert_eq!(working_set_in_snapshot(&buf[..100], 111), None);
    }
}
