//! Data table delegate for port / connection rows.

use gpui_kit::component::{
    ActiveTheme as _, h_flex,
    menu::PopupMenuItem,
    table::{Column, ColumnSort, TableDelegate, TableState},
};
use gpui_kit::*;

use crate::app::PortApp;
use crate::model::ConnectionInfo;

/// Column indices — keep in sync with `PortTableDelegate::column`.
pub const COL_PORT: usize = 0;
pub const COL_PROTOCOL: usize = 1;
pub const COL_STATUS: usize = 2;
pub const COL_PID: usize = 3;
pub const COL_NAME: usize = 4;
pub const COL_LOCAL: usize = 5;
pub const COL_REMOTE: usize = 6;

/// Table delegate owning the connection data plus the current filter/sort state.
pub struct PortTableDelegate {
    all: Vec<ConnectionInfo>,
    /// Indices into `all`, filtered and sorted for display.
    rows: Vec<usize>,
    search: String,
    port_only: bool,
    protocol: String,
    status: String,
    sort_col: Option<usize>,
    sort_asc: bool,
    app: WeakEntity<PortApp>,
}

impl PortTableDelegate {
    pub fn new(app: WeakEntity<PortApp>) -> Self {
        Self {
            all: Vec::new(),
            rows: Vec::new(),
            search: String::new(),
            port_only: false,
            protocol: "全部".into(),
            status: "全部".into(),
            sort_col: None,
            sort_asc: true,
            app,
        }
    }

    pub fn set_data(&mut self, data: Vec<ConnectionInfo>) {
        self.all = data;
        self.rebuild();
    }

    pub fn set_search(&mut self, search: String) {
        self.search = search;
        self.rebuild();
    }

    pub fn set_port_only(&mut self, port_only: bool) {
        self.port_only = port_only;
        self.rebuild();
    }

    pub fn set_protocol(&mut self, protocol: String) {
        self.protocol = protocol;
        self.rebuild();
    }

    pub fn set_status(&mut self, status: String) {
        self.status = status;
        self.rebuild();
    }

    pub fn visible_count(&self) -> usize {
        self.rows.len()
    }

    pub fn total_count(&self) -> usize {
        self.all.len()
    }

    pub fn connection_at(&self, row_ix: usize) -> Option<ConnectionInfo> {
        self.rows
            .get(row_ix)
            .and_then(|ix| self.all.get(*ix))
            .cloned()
    }

    /// Find the visible row index for a stable connection key.
    pub fn row_for_key(&self, key: &str) -> Option<usize> {
        self.rows
            .iter()
            .position(|ix| self.all.get(*ix).is_some_and(|c| c.key == key))
    }

    fn rebuild(&mut self) {
        let needle = self.search.trim().to_lowercase();

        let mut rows: Vec<usize> = self
            .all
            .iter()
            .enumerate()
            .filter(|(_, conn)| {
                if !needle.is_empty() {
                    let matched = if self.port_only {
                        conn.port.to_string().contains(&needle)
                    } else {
                        conn.port.to_string().contains(&needle)
                            || conn
                                .pid
                                .map(|p| p.to_string().contains(&needle))
                                .unwrap_or(false)
                            || conn.protocol.to_lowercase().contains(&needle)
                            || conn.process_name.to_lowercase().contains(&needle)
                            || conn.local_addr.to_lowercase().contains(&needle)
                            || conn.remote_addr.to_lowercase().contains(&needle)
                    };
                    if !matched {
                        return false;
                    }
                }
                if self.protocol != "全部" && conn.protocol != self.protocol {
                    return false;
                }
                if self.status != "全部" && conn.status != self.status {
                    return false;
                }
                true
            })
            .map(|(ix, _)| ix)
            .collect();

        if let Some(col) = self.sort_col {
            let asc = self.sort_asc;
            rows.sort_by(|a, b| {
                let x = &self.all[*a];
                let y = &self.all[*b];
                let ord = match col {
                    COL_PORT => x.port.cmp(&y.port),
                    COL_PROTOCOL => x.protocol.cmp(&y.protocol),
                    COL_STATUS => x.status.cmp(&y.status),
                    COL_PID => x.pid.unwrap_or(u32::MAX).cmp(&y.pid.unwrap_or(u32::MAX)),
                    COL_NAME => x
                        .process_name
                        .to_lowercase()
                        .cmp(&y.process_name.to_lowercase()),
                    COL_LOCAL => x.local_addr.cmp(&y.local_addr),
                    COL_REMOTE => x.remote_addr.cmp(&y.remote_addr),
                    _ => std::cmp::Ordering::Equal,
                };
                if asc { ord } else { ord.reverse() }
            });
        }

        self.rows = rows;
    }

    fn cell_text(&self, conn: &ConnectionInfo, col_ix: usize) -> SharedString {
        match col_ix {
            COL_PORT => conn.port.to_string().into(),
            COL_PROTOCOL => conn.protocol.clone().into(),
            COL_STATUS => conn.status.clone().into(),
            COL_PID => conn
                .pid
                .map(|p| p.to_string())
                .unwrap_or_else(|| "—".into())
                .into(),
            COL_NAME => conn.process_name.clone().into(),
            COL_LOCAL => conn.local_addr.clone().into(),
            COL_REMOTE => {
                if conn.remote_addr.is_empty() {
                    "—".into()
                } else {
                    conn.remote_addr.clone().into()
                }
            }
            _ => "".into(),
        }
    }
}

impl TableDelegate for PortTableDelegate {
    fn columns_count(&self, _: &App) -> usize {
        7
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        match col_ix {
            COL_PORT => Column::new("port", "端口")
                .width(px(80.))
                .text_right()
                .sortable(),
            COL_PROTOCOL => Column::new("protocol", "协议").width(px(72.)).sortable(),
            COL_STATUS => Column::new("status", "状态").width(px(104.)).sortable(),
            COL_PID => Column::new("pid", "PID")
                .width(px(80.))
                .text_right()
                .sortable(),
            COL_NAME => Column::new("name", "进程名").width(px(170.)).sortable(),
            COL_LOCAL => Column::new("local", "本地地址").width(px(210.)).sortable(),
            _ => Column::new("remote", "远程地址").width(px(210.)).sortable(),
        }
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        self.sort_col = match sort {
            ColumnSort::Default => None,
            _ => Some(col_ix),
        };
        self.sort_asc = !matches!(sort, ColumnSort::Descending);
        self.rebuild();
        cx.notify();
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, _: &App) -> Option<SharedString> {
        self.connection_at(row_ix)
            .map(|conn| self.cell_text(&conn, col_ix))
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(conn) = self.connection_at(row_ix) else {
            return div().into_any_element();
        };

        match col_ix {
            COL_PROTOCOL => {
                let (bg, fg) = if conn.protocol == "TCP" {
                    (cx.theme().blue.opacity(0.12), cx.theme().blue)
                } else {
                    (cx.theme().magenta.opacity(0.12), cx.theme().magenta)
                };
                div()
                    .px_2()
                    .py_0p5()
                    .rounded(px(4.))
                    .bg(bg)
                    .text_color(fg)
                    .text_xs()
                    .child(conn.protocol)
                    .into_any_element()
            }
            COL_STATUS => {
                let color = match conn.status.as_str() {
                    "监听中" => cx.theme().primary,
                    "已建立" => cx.theme().success,
                    "TIME WAIT" | "FIN WAIT1" | "FIN WAIT2" | "CLOSE WAIT" => cx.theme().warning,
                    "—" => cx.theme().muted_foreground,
                    _ => cx.theme().foreground,
                };
                div()
                    .text_color(color)
                    .child(conn.status)
                    .into_any_element()
            }
            COL_PID => div()
                .text_color(if conn.pid.is_some() {
                    cx.theme().foreground
                } else {
                    cx.theme().muted_foreground
                })
                .child(self.cell_text(&conn, col_ix))
                .into_any_element(),
            COL_NAME | COL_LOCAL | COL_REMOTE => div()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(self.cell_text(&conn, col_ix))
                .into_any_element(),
            _ => div()
                .child(self.cell_text(&conn, col_ix))
                .into_any_element(),
        }
    }

    fn render_empty(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        h_flex()
            .size_full()
            .justify_center()
            .text_color(cx.theme().muted_foreground)
            .child("没有匹配的连接")
    }

    fn context_menu(
        &mut self,
        row_ix: usize,
        menu: gpui_kit::component::menu::PopupMenu,
        _window: &mut Window,
        _cx: &mut Context<TableState<Self>>,
    ) -> gpui_kit::component::menu::PopupMenu {
        let Some(conn) = self.connection_at(row_ix) else {
            return menu;
        };
        let pid = conn.pid;
        let name = conn.process_name.clone();
        let app_detail = self.app.clone();
        let app_kill = self.app.clone();

        menu.item(
            PopupMenuItem::new("查看详情").on_click(move |_, window, cx| {
                if let Some(pid) = pid
                    && let Some(app) = app_detail.upgrade()
                {
                    app.update(cx, |app, cx| app.show_detail(pid, window, cx));
                }
            }),
        )
        .separator()
        .item(
            PopupMenuItem::new("结束进程")
                .danger()
                .on_click(move |_, window, cx| {
                    if let Some(pid) = pid
                        && let Some(app) = app_kill.upgrade()
                    {
                        app.update(cx, |app, cx| {
                            app.confirm_kill(pid, name.clone(), window, cx)
                        });
                    }
                }),
        )
    }
}
