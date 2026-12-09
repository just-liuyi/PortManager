//! Administrator privilege detection and elevation restart (Windows).

#[cfg(windows)]
pub fn is_admin() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut size = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        );
        let _ = CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn is_admin() -> bool {
    false
}

/// Restart the current executable elevated via ShellExecuteW "runas".
/// Uses SW_SHOWNORMAL for the GUI app (subsystem is windows — no console).
#[cfg(windows)]
pub fn restart_as_admin() -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;

    // 开发模式下 current_exe 可能是带控制台子系统的 debug 二进制；
    // 已通过 #![windows_subsystem = "windows"] 强制无控制台。
    let exe_wide: Vec<u16> = exe
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let verb: Vec<u16> = "runas\0".encode_utf16().collect();

    // 不转发 cargo/tauri 调试参数，只起纯 GUI 实例
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            exe_wide.as_ptr(),
            std::ptr::null(), // 无参数，避免带上控制台相关 flag
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };

    // ShellExecuteW returns > 32 on success
    if result as isize <= 32 {
        return Err(format!(
            "提权失败（ShellExecute 返回 {result:?}），可能已取消 UAC"
        ));
    }

    // Exit current process so only elevated instance remains
    std::process::exit(0);
}

#[cfg(not(windows))]
pub fn restart_as_admin() -> Result<(), String> {
    Err("仅 Windows 支持管理员提权".into())
}
