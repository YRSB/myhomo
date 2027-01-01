//! 进程专用工作集（Private Working Set）内存采样。
//! 内核可能以 SYSTEM 身份运行，句柄打不开时回退系统进程快照。

/// 批量采样进程专用工作集（字节），结果与 `pids` 一一对应；pid 为 0、进程不存在
/// 或平台不支持时对应 `None`。Windows 下句柄打不开的进程（Helper 以 SYSTEM 启动的
/// 内核）回退系统进程快照，一次快照覆盖全部未解析的 pid。
pub fn private_working_sets(pids: &[u32]) -> Vec<Option<u64>> {
    let mut results: Vec<Option<u64>> = pids
        .iter()
        .map(|&pid| {
            if pid == 0 {
                None
            } else {
                process_private_working_set(pid)
            }
        })
        .collect();
    #[cfg(all(windows, target_pointer_width = "64"))]
    {
        if pids
            .iter()
            .zip(results.iter())
            .any(|(&pid, sample)| pid != 0 && sample.is_none())
        {
            fill_from_snapshot(pids, &mut results);
        }
    }
    results
}

#[cfg(windows)]
fn process_private_working_set(pid: u32) -> Option<u64> {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION};
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryInformationProcess(
            process: *mut c_void,
            class: u32,
            buffer: *mut c_void,
            length: u32,
            returned: *mut u32,
        ) -> i32;
    }
    /// VM_COUNTERS_EX2：ProcessVmCounters 传入 112 字节缓冲区时的输出布局，
    /// 末尾两个字段分别是专用工作集与共享提交量。
    #[repr(C)]
    struct VmCountersEx2 {
        peak_virtual_size: usize,
        virtual_size: usize,
        page_fault_count: u32,
        _padding: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
        private_working_set_size: usize,
        shared_commit_usage: usize,
    }
    const PROCESS_VM_COUNTERS: u32 = 3;
    let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut counters: VmCountersEx2 = unsafe { std::mem::zeroed() };
    let mut returned = 0u32;
    let status = unsafe {
        NtQueryInformationProcess(
            handle,
            PROCESS_VM_COUNTERS,
            (&mut counters as *mut VmCountersEx2).cast(),
            std::mem::size_of::<VmCountersEx2>() as u32,
            &mut returned,
        )
    };
    unsafe { CloseHandle(handle) };
    (status >= 0).then_some(counters.private_working_set_size as u64)
}

#[cfg(target_os = "linux")]
fn process_private_working_set(pid: u32) -> Option<u64> {
    if let Ok(text) = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")) {
        let mut total = 0u64;
        let mut matched = false;
        for line in text.lines() {
            for key in ["Private_Clean:", "Private_Dirty:", "Private_Hugetlb:"] {
                if let Some(rest) = line.strip_prefix(key) {
                    if let Some(kb) = rest
                        .split_whitespace()
                        .next()
                        .and_then(|value| value.parse::<u64>().ok())
                    {
                        total += kb * 1024;
                        matched = true;
                    }
                }
            }
        }
        if matched {
            return Some(total);
        }
    }
    // smaps_rollup 不可读（内核过旧或权限不足）时退回匿名驻留页。
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("RssAnon:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb * 1024);
        }
    }
    None
}

#[cfg(not(any(windows, target_os = "linux")))]
fn process_private_working_set(_pid: u32) -> Option<u64> {
    None
}

/// TUN 模式下内核由 Helper 服务以 SYSTEM 启动，界面进程无权打开其句柄，
/// 只能从系统进程快照读专用工作集。
#[cfg(all(windows, target_pointer_width = "64"))]
fn fill_from_snapshot(pids: &[u32], results: &mut [Option<u64>]) {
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
            apply_snapshot(&buf, pids, results);
            return;
        }
        let needed = (returned as usize).max(buf.len() * 2);
        if needed <= buf.len() || needed > 64 * 1024 * 1024 {
            return;
        }
        buf.resize(needed, 0);
    }
}

/// 在 SystemProcessInformation 快照中填入未解析 pid 的专用工作集（64 位布局）：
/// NextEntryOffset @0、WorkingSetPrivateSize @8、UniqueProcessId @80。
#[cfg(all(windows, target_pointer_width = "64"))]
fn apply_snapshot(buf: &[u8], pids: &[u32], results: &mut [Option<u64>]) {
    fn read_u64(buf: &[u8], offset: usize) -> Option<u64> {
        buf.get(offset..offset + 8)
            .map(|bytes| u64::from_le_bytes(bytes.try_into().unwrap()))
    }
    debug_assert_eq!(pids.len(), results.len());
    let mut offset = 0usize;
    loop {
        let Some(next) = buf
            .get(offset..offset + 4)
            .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()) as usize)
        else {
            return;
        };
        if let Some(pid) = read_u64(buf, offset + 80) {
            if let Some(bytes) = read_u64(buf, offset + 8) {
                for (index, requested) in pids.iter().enumerate() {
                    if *requested as u64 == pid && results[index].is_none() {
                        results[index] = Some(bytes);
                    }
                }
            }
        }
        if next == 0 {
            return;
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
    fn private_working_sets_read_current_process() {
        let samples = private_working_sets(&[0, std::process::id(), 0]);
        assert_eq!(samples.len(), 3);
        assert_eq!(samples[0], None);
        assert!(samples[1].is_some_and(|bytes| bytes > 0));
        assert_eq!(samples[2], None);
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn snapshot_fills_matching_pids_only() {
        // 两条目快照，间隔 160 字节；次条目 NextEntryOffset 为 0 表示结束。
        let mut buf = vec![0u8; 320];
        let put = |buf: &mut [u8], off: usize, val: u64| {
            buf[off..off + 8].copy_from_slice(&val.to_le_bytes())
        };
        buf[0..4].copy_from_slice(&160u32.to_le_bytes());
        put(&mut buf, 8, 222_000);
        put(&mut buf, 80, 111);
        put(&mut buf, 160 + 8, 444_000);
        put(&mut buf, 160 + 80, 333);
        let pids = [111, 333, 999];
        let mut results = [None, None, Some(1)];
        apply_snapshot(&buf, &pids, &mut results);
        assert_eq!(results, [Some(222_000), Some(444_000), Some(1)]);
        let mut truncated = [None];
        apply_snapshot(&buf[..60], &[111], &mut truncated);
        assert_eq!(truncated, [None]);
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn snapshot_reads_current_process_private_working_set() {
        let mut results = [None];
        fill_from_snapshot(&[std::process::id()], &mut results);
        assert!(results[0].is_some_and(|bytes| bytes > 0));
    }

    #[cfg(windows)]
    #[test]
    fn direct_query_reads_own_private_working_set() {
        let direct = process_private_working_set(std::process::id());
        assert!(direct.is_some_and(|bytes| bytes > 0));
    }
}
