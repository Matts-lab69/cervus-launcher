#[cfg(windows)]
pub fn current_process_private_mib() -> Option<u64> {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }

    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetProcessMemoryInfo(
            process: windows_sys::Win32::Foundation::HANDLE,
            counters: *mut ProcessMemoryCounters,
            size: u32,
        ) -> i32;
    }

    let mut counters: ProcessMemoryCounters = unsafe { zeroed() };
    counters.cb = size_of::<ProcessMemoryCounters>() as u32;
    let counters_size = counters.cb;
    let success =
        unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters_size) };
    (success != 0).then_some((counters.private_usage as u64) / (1024 * 1024))
}

#[cfg(not(windows))]
pub fn current_process_private_mib() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    #[cfg(not(windows))]
    #[test]
    fn non_windows_platform_reports_no_private_memory() {
        assert_eq!(super::current_process_private_mib(), None);
    }
}
