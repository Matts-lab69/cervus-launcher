#[cfg(windows)]
pub(crate) fn system_directory() -> Result<std::path::PathBuf, &'static str> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buffer = vec![0u16; 32768];
    // SAFETY: The buffer is valid for the specified number of UTF-16 units.
    let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if length == 0 || length >= buffer.len() {
        return Err("system directory unavailable");
    }
    buffer.truncate(length);
    Ok(std::ffi::OsString::from_wide(&buffer).into())
}

#[cfg(windows)]
pub(super) fn open_folder() -> Result<(), &'static str> {
    let directory = super::logs_directory().map_err(|_| "log folder unavailable")?;
    let explorer = system_directory()?
        .parent()
        .ok_or("Windows directory unavailable")?
        .join("explorer.exe");
    std::process::Command::new(explorer)
        .arg(directory)
        .spawn()
        .map_err(|_| "unable to open log folder")?;
    Ok(())
}

#[cfg(not(windows))]
pub(super) fn open_folder() -> Result<(), &'static str> {
    Err("opening logs is available on Windows")
}

#[cfg(windows)]
pub(super) fn copy_to_clipboard(text: &str) -> Result<(), &'static str> {
    use std::io::Write;
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let powershell = system_directory()?
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe");
    let mut child = std::process::Command::new(powershell)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Console]::InputEncoding = [Text.Encoding]::UTF8; [Console]::In.ReadToEnd() | Set-Clipboard",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "unable to open clipboard")?;
    let input = child.stdin.as_mut().ok_or("clipboard input unavailable")?;
    input
        .write_all(text.as_bytes())
        .map_err(|_| "unable to write clipboard input")?;
    drop(child.stdin.take());
    let status = child.wait().map_err(|_| "clipboard command failed")?;
    if status.success() {
        Ok(())
    } else {
        Err("clipboard command failed")
    }
}

#[cfg(not(windows))]
pub(super) fn copy_to_clipboard(_text: &str) -> Result<(), &'static str> {
    Err("clipboard report is available on Windows")
}
