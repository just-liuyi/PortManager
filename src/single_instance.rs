//! Windows single-instance guard.
//!
//! A named mutex owns the "only one PortManager" promise. When a second
//! instance starts, it finds the existing main window, restores it, brings it
//! to the foreground, then exits before constructing the GPUI application.

#[cfg(windows)]
pub fn focus_existing_or_continue() -> bool {
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };

    const MUTEX_NAME: &str = "PortManager_SingleInstance_Mutex_v1";
    const WINDOW_TITLE: &str = "PortManager — Windows 端口监控";

    let name: Vec<u16> = MUTEX_NAME
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };

    if handle.is_null() {
        // If the mutex cannot be created, prefer starting the app over silently
        // refusing to launch. This is only a fallback for unusual systems.
        return true;
    }

    // Keep the handle for the process lifetime. A raw HANDLE has no Drop
    // implementation, so holding it in a binding is enough; the OS releases
    // the mutex when the process exits.
    let _mutex_handle = handle;

    unsafe {
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let title: Vec<u16> = WINDOW_TITLE
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
            if !hwnd.is_null() {
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
            return false;
        }
    }

    true
}

#[cfg(not(windows))]
pub fn focus_existing_or_continue() -> bool {
    true
}
