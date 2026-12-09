//! Process detail lookup and kill with system-process protection.

use serde::Serialize;
use std::path::Path;
use sysinfo::{Pid, ProcessesToUpdate, System};

/// PIDs that must never be killed (Windows kernel / idle).
const NEVER_KILL_PIDS: &[u32] = &[0, 4, 8];

/// Process names that are core to system stability (case-insensitive).
const NEVER_KILL_NAMES: &[&str] = &[
    "system",
    "system idle process",
    "svchost.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "winlogon.exe",
    "smss.exe",
    "spoolsv.exe",
];

/// Path prefixes that indicate system-critical processes.
const PROTECTED_PATHS: &[&str] = &[
    r"C:\Windows\System32",
    r"C:\Windows\SystemApps",
    r"C:\WINDOWS\System32",
    r"C:\WINDOWS\SystemApps",
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessDetail {
    pub name: Option<String>,
    pub exe: Option<String>,
    pub cmdline: Option<String>,
    pub cpu_pct: Option<f32>,
    pub memory_mb: Option<f64>,
    pub create_time: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KillResult {
    pub success: bool,
    pub pid: u32,
    pub process_name: String,
    pub reason: String,
}

fn is_protected(pid: u32, name: &str, exe: Option<&str>) -> Option<String> {
    if pid == std::process::id() {
        return Some("不能结束 PortManager 自身进程".into());
    }
    if NEVER_KILL_PIDS.contains(&pid) {
        return Some(format!("PID {pid} 是 Windows 核心系统进程，禁止结束"));
    }
    let name_lower = name.to_lowercase();
    if NEVER_KILL_NAMES.iter().any(|n| *n == name_lower) {
        return Some(format!("{name} 是系统关键进程，强行结束可能导致系统不稳定"));
    }
    if let Some(exe_path) = exe {
        let exe_lower = exe_path.to_lowercase();
        for prefix in PROTECTED_PATHS {
            if exe_lower.starts_with(&prefix.to_lowercase()) {
                return Some(format!("{exe_path} 位于系统目录，可能影响系统稳定性"));
            }
        }
    }
    None
}

/// Windows: read full command line via PEB (sysinfo often returns empty).
#[cfg(windows)]
fn windows_cmdline(pid: u32) -> Option<String> {
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
    };

    #[repr(C)]
    struct ProcessBasicInformation {
        reserved1: *mut c_void,
        peb_base_address: *mut c_void,
        reserved2: [*mut c_void; 2],
        unique_process_id: usize,
        reserved3: *mut c_void,
    }

    #[repr(C)]
    struct UnicodeString {
        length: u16,
        maximum_length: u16,
        buffer: *mut u16,
    }

    type NtQueryInformationProcess = unsafe extern "system" fn(
        process_handle: HANDLE,
        process_information_class: u32,
        process_information: *mut c_void,
        process_information_length: u32,
        return_length: *mut u32,
    ) -> i32;

    unsafe {
        let access = PROCESS_QUERY_INFORMATION | PROCESS_VM_READ;
        let mut handle = OpenProcess(access, 0, pid);
        if handle.is_null() {
            handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
        }
        if handle.is_null() {
            return None;
        }

        let ntdll = windows_sys::Win32::System::LibraryLoader::GetModuleHandleA(
            b"ntdll.dll\0".as_ptr(),
        );
        if ntdll.is_null() {
            let _ = CloseHandle(handle);
            return None;
        }
        let proc = windows_sys::Win32::System::LibraryLoader::GetProcAddress(
            ntdll,
            b"NtQueryInformationProcess\0".as_ptr(),
        );
        if proc.is_none() {
            let _ = CloseHandle(handle);
            return None;
        }
        let nt_query: NtQueryInformationProcess = std::mem::transmute(proc);

        let mut pbi: ProcessBasicInformation = zeroed();
        let mut ret_len = 0u32;
        // ProcessBasicInformation = 0
        let status = nt_query(
            handle,
            0,
            &mut pbi as *mut _ as *mut c_void,
            size_of::<ProcessBasicInformation>() as u32,
            &mut ret_len,
        );
        if status != 0 || pbi.peb_base_address.is_null() {
            let _ = CloseHandle(handle);
            return None;
        }

        // PEB.ProcessParameters is at offset 0x20 on x64
        let mut process_params: usize = 0;
        let mut read = 0usize;
        let ok = ReadProcessMemory(
            handle,
            (pbi.peb_base_address as usize + 0x20) as *const c_void,
            &mut process_params as *mut _ as *mut c_void,
            size_of::<usize>(),
            &mut read,
        );
        if ok == 0 || process_params == 0 {
            let _ = CloseHandle(handle);
            return None;
        }

        // RTL_USER_PROCESS_PARAMETERS.CommandLine is UNICODE_STRING at offset 0x70 on x64
        let mut cmd_us: UnicodeString = zeroed();
        let ok = ReadProcessMemory(
            handle,
            (process_params + 0x70) as *const c_void,
            &mut cmd_us as *mut _ as *mut c_void,
            size_of::<UnicodeString>(),
            &mut read,
        );
        if ok == 0 || cmd_us.length == 0 || cmd_us.buffer.is_null() {
            let _ = CloseHandle(handle);
            return None;
        }

        let char_count = (cmd_us.length as usize) / 2;
        if char_count == 0 || char_count > 32_768 {
            let _ = CloseHandle(handle);
            return None;
        }

        let mut buf = vec![0u16; char_count];
        let ok = ReadProcessMemory(
            handle,
            cmd_us.buffer as *const c_void,
            buf.as_mut_ptr() as *mut c_void,
            char_count * 2,
            &mut read,
        );
        let _ = CloseHandle(handle);
        if ok == 0 {
            return None;
        }

        let s = String::from_utf16_lossy(&buf).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

#[cfg(not(windows))]
fn windows_cmdline(_pid: u32) -> Option<String> {
    None
}

fn resolve_cmdline(pid: u32, sys_cmd: Option<String>, exe: Option<&str>) -> Option<String> {
    if let Some(c) = sys_cmd {
        let t = c.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    if let Some(c) = windows_cmdline(pid) {
        return Some(c);
    }
    // 最后回退为可执行路径（至少比 "—" 有用）
    exe.map(|e| e.to_string())
}

pub fn load_process_detail(pid: u32) -> ProcessDetail {
    let mut sys = System::new();
    // refresh 全部字段，尽量带上 cmd 行
    sys.refresh_processes(ProcessesToUpdate::All, true);

    let Some(proc) = sys.process(Pid::from_u32(pid)) else {
        // 进程列表没有时，仍尝试 Windows API 读 cmdline
        let cmdline = windows_cmdline(pid);
        return ProcessDetail {
            name: None,
            exe: None,
            cmdline,
            cpu_pct: None,
            memory_mb: None,
            create_time: None,
        };
    };

    let name = {
        let n = proc.name().to_string_lossy();
        if n.is_empty() {
            None
        } else {
            Some(n.into_owned())
        }
    };

    let exe = proc.exe().map(|p| p.to_string_lossy().into_owned());

    let sys_cmd = {
        let args: Vec<String> = proc
            .cmd()
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        if args.is_empty() {
            None
        } else {
            Some(args.join(" "))
        }
    };

    let cmdline = resolve_cmdline(pid, sys_cmd, exe.as_deref());

    let create_time = {
        let ts = proc.start_time();
        if ts == 0 {
            None
        } else {
            use chrono::{Local, TimeZone};
            Local
                .timestamp_opt(ts as i64, 0)
                .single()
                .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
        }
    };

    // CPU: two samples with a short gap
    let _ = proc.cpu_usage();
    std::thread::sleep(std::time::Duration::from_millis(150));
    sys.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);

    let (cpu_pct, memory_mb) = match sys.process(Pid::from_u32(pid)) {
        Some(p) => {
            let cpu = (p.cpu_usage() * 10.0).round() / 10.0;
            let mem_mb = (p.memory() as f64) / (1024.0 * 1024.0);
            let mem_mb = (mem_mb * 10.0).round() / 10.0;
            (Some(cpu), Some(mem_mb))
        }
        None => (None, None),
    };

    ProcessDetail {
        name,
        exe,
        cmdline,
        cpu_pct,
        memory_mb,
        create_time,
    }
}

pub fn kill_process(pid: u32) -> KillResult {
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);

    let (proc_name, exe_path) = match sys.process(Pid::from_u32(pid)) {
        Some(p) => {
            let name = p.name().to_string_lossy().into_owned();
            let name = if name.is_empty() {
                format!("PID {pid}")
            } else {
                name
            };
            let exe = p.exe().map(|p| p.to_string_lossy().into_owned());
            (name, exe)
        }
        None => {
            return KillResult {
                success: false,
                pid,
                process_name: format!("PID {pid}"),
                reason: "该进程已退出".into(),
            };
        }
    };

    if let Some(reason) = is_protected(pid, &proc_name, exe_path.as_deref()) {
        return KillResult {
            success: false,
            pid,
            process_name: proc_name,
            reason,
        };
    }

    let Some(p) = sys.process(Pid::from_u32(pid)) else {
        return KillResult {
            success: false,
            pid,
            process_name: proc_name,
            reason: "该进程已退出".into(),
        };
    };

    let killed = p.kill();
    if killed {
        std::thread::sleep(std::time::Duration::from_millis(300));
        sys.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);
        if sys.process(Pid::from_u32(pid)).is_none() {
            return KillResult {
                success: true,
                pid,
                process_name: proc_name,
                reason: String::new(),
            };
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let status = std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        return match status {
            Ok(s) if s.success() => KillResult {
                success: true,
                pid,
                process_name: proc_name,
                reason: String::new(),
            },
            Ok(_) => KillResult {
                success: false,
                pid,
                process_name: proc_name,
                reason: "权限不足，请以管理员身份运行".into(),
            },
            Err(e) => KillResult {
                success: false,
                pid,
                process_name: proc_name,
                reason: e.to_string(),
            },
        };
    }

    #[cfg(not(windows))]
    {
        KillResult {
            success: false,
            pid,
            process_name: proc_name,
            reason: "结束进程失败".into(),
        }
    }
}

#[allow(dead_code)]
pub fn check_protected(pid: u32) -> Option<String> {
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    match sys.process(Pid::from_u32(pid)) {
        Some(p) => {
            let name = p.name().to_string_lossy().into_owned();
            let exe = p.exe().map(|x| x.to_string_lossy().into_owned());
            is_protected(pid, &name, exe.as_deref())
        }
        None => None,
    }
}

#[allow(dead_code)]
fn _path_is_system(path: &Path) -> bool {
    let s = path.to_string_lossy().to_lowercase();
    PROTECTED_PATHS
        .iter()
        .any(|p| s.starts_with(&p.to_lowercase()))
}
