mod scanner;
mod process;
mod admin;

use scanner::{ConnectionInfo, scan_ports};
use process::{KillResult, ProcessDetail, kill_process, load_process_detail};
use admin::{is_admin, restart_as_admin};

#[tauri::command]
fn cmd_scan_ports() -> Result<Vec<ConnectionInfo>, String> {
    scan_ports().map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_load_detail(pid: u32) -> ProcessDetail {
    load_process_detail(pid)
}

#[tauri::command]
fn cmd_kill_process(pid: u32) -> KillResult {
    kill_process(pid)
}

#[tauri::command]
fn cmd_is_admin() -> bool {
    is_admin()
}

#[tauri::command]
fn cmd_restart_as_admin() -> Result<(), String> {
    restart_as_admin()
}

#[tauri::command]
fn cmd_own_pid() -> u32 {
    std::process::id()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            cmd_scan_ports,
            cmd_load_detail,
            cmd_kill_process,
            cmd_is_admin,
            cmd_restart_as_admin,
            cmd_own_pid,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
