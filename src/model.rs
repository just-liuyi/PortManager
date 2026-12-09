//! Shared data types for the PortManager application.

/// One socket / connection row, as displayed in the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionInfo {
    /// Stable identity used to preserve selection across refreshes.
    pub key: String,
    pub port: u16,
    pub protocol: String,
    pub status: String,
    pub pid: Option<u32>,
    pub process_name: String,
    pub local_addr: String,
    pub remote_addr: String,
}

/// Process details loaded asynchronously for the detail panel.
#[derive(Debug, Clone, Default)]
pub struct ProcessDetail {
    pub name: Option<String>,
    pub exe: Option<String>,
    pub cmdline: Option<String>,
    pub cpu_pct: Option<f32>,
    pub memory_mb: Option<f64>,
    pub create_time: Option<String>,
}

/// Result of a kill request.
#[derive(Debug, Clone)]
pub struct KillResult {
    pub success: bool,
    pub pid: u32,
    pub process_name: String,
    pub reason: String,
}
