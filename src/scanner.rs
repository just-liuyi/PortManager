//! Port / connection scanner using netstat2 + sysinfo for process names.

use netstat2::{AddressFamilyFlags, ProtocolFlags, ProtocolSocketInfo, TcpState, get_sockets_info};
use once_cell::sync::Lazy;
use std::collections::HashMap;
use std::sync::Mutex;
use sysinfo::{Pid, ProcessesToUpdate, System};

use crate::model::ConnectionInfo;

/// Cached system process list — refreshed before each scan.
static SYSTEM: Lazy<Mutex<System>> = Lazy::new(|| Mutex::new(System::new()));

fn status_label(state: &TcpState) -> &'static str {
    match state {
        TcpState::Listen => "监听中",
        TcpState::Established => "已建立",
        TcpState::SynSent => "SYN 发送",
        TcpState::SynReceived => "SYN 接收",
        TcpState::FinWait1 => "FIN WAIT1",
        TcpState::FinWait2 => "FIN WAIT2",
        TcpState::TimeWait => "TIME WAIT",
        TcpState::CloseWait => "CLOSE WAIT",
        TcpState::Closing => "关闭中",
        TcpState::Closed => "已关闭",
        TcpState::LastAck => "LAST ACK",
        TcpState::DeleteTcb => "DELETE TCB",
        _ => "—",
    }
}

fn fmt_ip_port(ip: &std::net::IpAddr, port: u16) -> String {
    match ip {
        std::net::IpAddr::V6(v6) => format!("[{}]:{}", v6, port),
        std::net::IpAddr::V4(v4) => format!("{}:{}", v4, port),
    }
}

fn process_name_for(sys: &System, pid: Option<u32>) -> String {
    let Some(pid) = pid else {
        return "—".into();
    };
    match sys.process(Pid::from_u32(pid)) {
        Some(p) => {
            let name = p.name().to_string_lossy();
            if name.is_empty() {
                format!("PID:{}", pid)
            } else {
                name.into_owned()
            }
        }
        None => "—".into(),
    }
}

/// Scan all TCP/UDP sockets (IPv4 + IPv6) and return display rows.
pub fn scan_ports() -> Result<Vec<ConnectionInfo>, String> {
    let mut sys = SYSTEM.lock().map_err(|e| format!("进程列表锁失败: {e}"))?;
    sys.refresh_processes(ProcessesToUpdate::All, true);

    let af = AddressFamilyFlags::IPV4 | AddressFamilyFlags::IPV6;
    let proto = ProtocolFlags::TCP | ProtocolFlags::UDP;

    let sockets = get_sockets_info(af, proto).map_err(|e| e.to_string())?;

    // Deduplicate by key while building results.
    let mut seen: HashMap<String, ConnectionInfo> = HashMap::new();

    for si in sockets {
        let pid = si.associated_pids.first().copied();

        let (protocol, port, status, local_addr, remote_addr) = match &si.protocol_socket_info {
            ProtocolSocketInfo::Tcp(tcp) => {
                let local = fmt_ip_port(&tcp.local_addr, tcp.local_port);
                let remote = if tcp.remote_port == 0 {
                    String::new()
                } else {
                    fmt_ip_port(&tcp.remote_addr, tcp.remote_port)
                };
                (
                    "TCP".to_string(),
                    tcp.local_port,
                    status_label(&tcp.state).to_string(),
                    local,
                    remote,
                )
            }
            ProtocolSocketInfo::Udp(udp) => (
                "UDP".to_string(),
                udp.local_port,
                "—".to_string(),
                fmt_ip_port(&udp.local_addr, udp.local_port),
                String::new(),
            ),
        };

        let process_name = process_name_for(&sys, pid);
        let key = format!(
            "{}|{}|{}|{}|{}",
            protocol,
            local_addr,
            remote_addr,
            pid.map(|p| p.to_string()).unwrap_or_default(),
            status
        );

        seen.entry(key.clone()).or_insert(ConnectionInfo {
            key,
            port,
            protocol,
            status,
            pid,
            process_name,
            local_addr,
            remote_addr,
        });
    }

    let mut list: Vec<ConnectionInfo> = seen.into_values().collect();
    list.sort_by(|a, b| a.port.cmp(&b.port).then(a.protocol.cmp(&b.protocol)));
    Ok(list)
}
