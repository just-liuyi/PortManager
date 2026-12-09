import { invoke } from "@tauri-apps/api/core";

export async function scanPorts() {
  return invoke("cmd_scan_ports");
}

export async function loadDetail(pid) {
  return invoke("cmd_load_detail", { pid });
}

export async function killProcess(pid) {
  return invoke("cmd_kill_process", { pid });
}

export async function isAdmin() {
  return invoke("cmd_is_admin");
}

export async function restartAsAdmin() {
  return invoke("cmd_restart_as_admin");
}

export async function ownPid() {
  return invoke("cmd_own_pid");
}
