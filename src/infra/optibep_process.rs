use std::path::Path;

pub fn executable_is_running(executable: &Path) -> Result<bool, std::io::Error> {
    #[cfg(windows)]
    {
        windows::executable_is_running(executable)
    }
    #[cfg(not(windows))]
    {
        let _ = executable;
        Ok(false)
    }
}

#[cfg(any(windows, test))]
pub(crate) fn same_executable_path(left: &str, right: &str) -> bool {
    fn normalize(path: &str) -> String {
        let path = path.strip_prefix("\\\\?\\").unwrap_or(path);
        path.replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    }
    normalize(left) == normalize(right)
}

#[cfg(windows)]
mod windows {
    use super::same_executable_path;
    use std::path::Path;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    struct Handle(windows_sys::Win32::Foundation::HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    pub(super) fn executable_is_running(executable: &Path) -> Result<bool, std::io::Error> {
        let target = std::fs::canonicalize(executable)?;
        let target_name = executable
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        let snapshot = Handle(snapshot);
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if unsafe { Process32FirstW(snapshot.0, &mut entry) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        loop {
            let name = String::from_utf16_lossy(
                &entry.szExeFile[..entry
                    .szExeFile
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(entry.szExeFile.len())],
            );
            if name.to_lowercase() == target_name {
                let process = unsafe {
                    OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID)
                };
                if process.is_null() {
                    return Err(std::io::Error::last_os_error());
                }
                let process = Handle(process);
                let mut buffer = vec![0u16; 32768];
                let mut length = buffer.len() as u32;
                if unsafe {
                    QueryFullProcessImageNameW(process.0, 0, buffer.as_mut_ptr(), &mut length)
                } == 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                let image = String::from_utf16_lossy(&buffer[..length as usize]);
                if same_executable_path(&image, &target.to_string_lossy()) {
                    return Ok(true);
                }
            }
            if unsafe { Process32NextW(snapshot.0, &mut entry) } == 0 {
                if unsafe { GetLastError() } == 18 {
                    break;
                }
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::same_executable_path;

    #[test]
    fn executable_path_comparison_is_case_and_prefix_insensitive() {
        assert!(same_executable_path(
            r"C:\Games\Demo\Game.exe",
            r"c:\games\demo\GAME.EXE"
        ));
        assert!(same_executable_path(
            r"\\?\C:\Games\Demo\Game.exe",
            r"C:\Games\Demo\Game.exe"
        ));
        assert!(!same_executable_path(
            r"C:\Games\One\Game.exe",
            r"C:\Games\Two\Game.exe"
        ));
    }
}
