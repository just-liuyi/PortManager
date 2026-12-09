//! Main application view: toolbar, connection table, detail panel, status bar.

use std::time::Duration;

use gpui_kit::component::{
    ActiveTheme as _, IndexPath, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    resizable::{resizable_panel, v_resizable},
    select::{SearchableVec, Select, SelectEvent, SelectState},
    switch::Switch,
    table::{DataTable, TableEvent, TableState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::model::{ConnectionInfo, ProcessDetail};
use crate::table::PortTableDelegate;

actions!(portmanager, [Refresh, DeleteSelected, ViewSelected]);

const PROTOCOL_OPTIONS: [&str; 3] = ["全部", "TCP", "UDP"];
const STATUS_OPTIONS: [&str; 5] = ["全部", "监听中", "已建立", "TIME WAIT", "—"];
const INTERVAL_OPTIONS: [&str; 4] = ["1s", "2s", "5s", "10s"];
const INTERVAL_MS: [u64; 4] = [1000, 2000, 5000, 10000];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToastLevel {
    Info,
    Success,
    Warning,
    Error,
}

struct Toast {
    message: String,
    level: ToastLevel,
}

struct DetailState {
    pid: u32,
    loading: bool,
    info: Option<ProcessDetail>,
}

pub struct PortApp {
    table: Entity<TableState<PortTableDelegate>>,
    search: Entity<InputState>,
    protocol_select: Entity<SelectState<SearchableVec<&'static str>>>,
    status_select: Entity<SelectState<SearchableVec<&'static str>>>,
    interval_select: Entity<SelectState<SearchableVec<&'static str>>>,
    port_only: bool,
    auto_refresh: bool,
    interval_idx: usize,
    admin: bool,
    self_pid: u32,
    scanning: bool,
    last_update: String,
    toast: Option<Toast>,
    toast_ix: u64,
    detail: Option<DetailState>,
    auto_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl PortApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx
            .new(|cx| InputState::new(window, cx).placeholder("过滤端口 / PID / 进程名 / 协议..."));
        let protocol_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(PROTOCOL_OPTIONS.to_vec()),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        let status_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(STATUS_OPTIONS.to_vec()),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        let interval_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(INTERVAL_OPTIONS.to_vec()),
                Some(IndexPath::new(1)),
                window,
                cx,
            )
        });

        let weak_app = cx.entity().downgrade();
        let table = cx.new(|cx| {
            TableState::new(PortTableDelegate::new(weak_app), window, cx)
                .row_selectable(true)
                .col_resizable(true)
                .sortable(true)
        });

        let mut subscriptions = Vec::new();

        // Search box: live filtering.
        subscriptions.push(cx.subscribe(&search, |this, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().to_string();
                this.table.update(cx, |state, cx| {
                    state.delegate_mut().set_search(query);
                    state.refresh(cx);
                });
            }
        }));

        // Protocol filter.
        subscriptions.push(cx.subscribe(&protocol_select, |this, _select, event, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                this.table.update(cx, |state, cx| {
                    state.delegate_mut().set_protocol((*value).to_string());
                    state.refresh(cx);
                });
                cx.notify();
            }
        }));

        // Status filter.
        subscriptions.push(cx.subscribe(&status_select, |this, _select, event, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                this.table.update(cx, |state, cx| {
                    state.delegate_mut().set_status((*value).to_string());
                    state.refresh(cx);
                });
                cx.notify();
            }
        }));

        // Auto refresh interval.
        subscriptions.push(cx.subscribe(&interval_select, |this, _select, event, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                let idx = INTERVAL_OPTIONS
                    .iter()
                    .position(|v| *v == *value)
                    .unwrap_or(1);
                if this.interval_idx != idx {
                    this.interval_idx = idx;
                    if this.auto_refresh {
                        this.start_auto_task(cx);
                    }
                }
            }
        }));

        // Double-click a row opens the process detail panel.
        subscriptions.push(
            cx.subscribe_in(&table, window, |this, table, event, window, cx| {
                if let TableEvent::DoubleClickedRow(row_ix) = *event {
                    let conn = table.read(cx).delegate().connection_at(row_ix);
                    if let Some(conn) = conn {
                        if let Some(pid) = conn.pid {
                            this.show_detail(pid, window, cx);
                        } else {
                            this.show_toast("该连接无关联进程信息", ToastLevel::Info, cx);
                        }
                    }
                }
            }),
        );

        let mut app = Self {
            table,
            search,
            protocol_select,
            status_select,
            interval_select,
            port_only: false,
            auto_refresh: false,
            interval_idx: 1,
            admin: crate::admin::is_admin(),
            self_pid: std::process::id(),
            scanning: false,
            last_update: "—".into(),
            toast: None,
            toast_ix: 0,
            detail: None,
            auto_task: None,
            _subscriptions: subscriptions,
        };

        app.start_scan(false, cx);
        app
    }

    fn interval_ms(&self) -> u64 {
        INTERVAL_MS[self.interval_idx.min(INTERVAL_MS.len() - 1)]
    }

    fn start_scan(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.scanning {
            if manual {
                self.show_toast("上一次扫描仍在进行中，请稍候", ToastLevel::Warning, cx);
            }
            return;
        }
        self.scanning = true;
        cx.notify();

        // Preserve the selected row across the refresh when its key still exists.
        let selected_key = {
            let state = self.table.read(cx);
            state
                .selected_row()
                .and_then(|row| state.delegate().connection_at(row))
                .map(|conn| conn.key)
        };

        let task = cx
            .background_executor()
            .spawn(async move { crate::scanner::scan_ports() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.scanning = false;
                match result {
                    Ok(rows) => {
                        this.table.update(cx, |state, cx| {
                            state.delegate_mut().set_data(rows);
                            state.refresh(cx);
                            if let Some(key) = selected_key.as_deref() {
                                if let Some(row) = state.delegate().row_for_key(key) {
                                    state.set_selected_row(row, cx);
                                } else {
                                    state.clear_selection(cx);
                                }
                            }
                        });
                        this.last_update = now_time();
                    }
                    Err(err) => {
                        this.toast = Some(Toast {
                            message: format!("扫描失败: {err}"),
                            level: ToastLevel::Error,
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show_toast(
        &mut self,
        message: impl Into<String>,
        level: ToastLevel,
        cx: &mut Context<Self>,
    ) {
        self.toast_ix = self.toast_ix.wrapping_add(1);
        let ix = self.toast_ix;
        self.toast = Some(Toast {
            message: message.into(),
            level,
        });
        cx.notify();

        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |this, cx| {
                if this.toast_ix == ix {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn show_detail(&mut self, pid: u32, _window: &mut Window, cx: &mut Context<Self>) {
        self.detail = Some(DetailState {
            pid,
            loading: true,
            info: None,
        });
        cx.notify();

        let task = cx
            .background_executor()
            .spawn(async move { crate::process::load_process_detail(pid) });
        cx.spawn(async move |this, cx| {
            let info = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(detail) = &mut this.detail
                    && detail.pid == pid
                {
                    detail.loading = false;
                    detail.info = Some(info);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn selected_connection(&self, cx: &App) -> Option<ConnectionInfo> {
        let row = self.table.read(cx).selected_row()?;
        self.table.read(cx).delegate().connection_at(row)
    }

    pub fn confirm_kill(
        &mut self,
        pid: u32,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let warning = crate::process::check_protected(pid);
        let weak = cx.entity().downgrade();

        window.open_alert_dialog(cx, move |alert, _window, _cx| {
            let weak_ok = weak.clone();
            let warning = warning.clone();
            let name = name.clone();
            let description = v_flex()
                .gap_2()
                .child(format!("进程: {name}"))
                .child(format!("PID: {pid}"))
                .when_some(warning, |this, warning| {
                    this.child(
                        div()
                            .text_color(_cx.theme().warning)
                            .child(format!("⚠ {warning}")),
                    )
                });

            alert
                .title("确认结束进程")
                .description(description)
                .show_cancel(true)
                .ok_text("结束")
                .cancel_text("取消")
                .ok_variant(gpui_kit::component::button::ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    if let Some(app) = weak_ok.upgrade() {
                        app.update(cx, |app, cx| app.kill_process(pid, window, cx));
                    }
                    true
                })
        });
    }

    fn kill_process(&mut self, pid: u32, _window: &mut Window, cx: &mut Context<Self>) {
        let task = cx
            .background_executor()
            .spawn(async move { crate::process::kill_process(pid) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if result.success {
                    this.show_toast(
                        format!("✓ 已结束 {} (PID {})", result.process_name, result.pid),
                        ToastLevel::Success,
                        cx,
                    );
                } else {
                    this.show_toast(format!("✗ {}", result.reason), ToastLevel::Error, cx);
                }
                this.start_scan(false, cx);
            });
        })
        .detach();
    }

    fn start_auto_task(&mut self, cx: &mut Context<Self>) {
        self.auto_task.take();
        let weak = cx.entity().downgrade();
        self.auto_task = Some(cx.spawn(async move |_, cx| {
            loop {
                let (enabled, interval) = weak
                    .read_with(cx, |this, _| (this.auto_refresh, this.interval_ms()))
                    .unwrap_or((false, 2000));
                if !enabled {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(interval))
                    .await;
                let should_scan = weak
                    .read_with(cx, |this, _| this.auto_refresh && !this.scanning)
                    .unwrap_or(false);
                if should_scan {
                    let _ = weak.update(cx, |this, cx| this.start_scan(false, cx));
                }
            }
        }));
    }

    fn toggle_auto(&mut self, cx: &mut Context<Self>) {
        self.auto_refresh = !self.auto_refresh;
        if self.auto_refresh {
            self.start_auto_task(cx);
        } else {
            self.auto_task.take();
        }
        cx.notify();
    }

    fn restart_as_admin(&mut self, cx: &mut Context<Self>) {
        if let Err(err) = crate::admin::restart_as_admin() {
            self.show_toast(format!("提权失败: {err}"), ToastLevel::Error, cx);
        }
    }
}

impl Render for PortApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (visible_count, total_count) = {
            let state = self.table.read(cx);
            let delegate = state.delegate();
            (delegate.visible_count(), delegate.total_count())
        };

        let detail_lines: Option<(u32, String, Vec<String>)> = self.detail.as_ref().map(|d| {
            let title = if d.loading {
                format!("PID {} (加载中...)", d.pid)
            } else {
                format!(
                    "{} (PID {})",
                    d.info
                        .as_ref()
                        .and_then(|i| i.name.clone())
                        .unwrap_or_else(|| "—".into()),
                    d.pid
                )
            };
            let lines = if let Some(info) = &d.info {
                vec![
                    format!(
                        "进程名称:  {}",
                        info.name.clone().unwrap_or_else(|| "—".into())
                    ),
                    format!("PID:       {}", d.pid),
                    format!(
                        "完整路径:  {}",
                        info.exe.clone().unwrap_or_else(|| "—".into())
                    ),
                    format!(
                        "命令行:    {}",
                        info.cmdline.clone().unwrap_or_else(|| "—".into())
                    ),
                    format!(
                        "启动时间:  {}",
                        info.create_time.clone().unwrap_or_else(|| "—".into())
                    ),
                    format!(
                        "CPU:       {}",
                        info.cpu_pct
                            .map(|v| format!("{v}%"))
                            .unwrap_or_else(|| "—".into())
                    ),
                    format!(
                        "内存:      {}",
                        info.memory_mb
                            .map(|v| format!("{v} MB"))
                            .unwrap_or_else(|| "—".into())
                    ),
                ]
            } else {
                vec!["正在加载进程信息...".to_string()]
            };
            (d.pid, title, lines)
        });

        let toast = self.toast.as_ref().map(|t| {
            let color = match t.level {
                ToastLevel::Success => cx.theme().success,
                ToastLevel::Error => cx.theme().danger,
                ToastLevel::Warning => cx.theme().warning,
                ToastLevel::Info => cx.theme().muted_foreground,
            };
            div()
                .text_color(color)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(t.message.clone())
        });

        // The detail panel lives in a vertical resizable group so the divider
        // above it can be dragged like the original Qt/Tauri versions.
        let detail_panel = detail_lines.map(|(_pid, title, lines)| {
            v_flex()
                .size_full()
                .bg(cx.theme().tokens.table_head)
                .child(
                    h_flex()
                        .px_3()
                        .py_2()
                        .gap_2()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(
                            div()
                                .flex_1()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(format!("进程详情 — {title}")),
                        )
                        .child(
                            Button::new("close-detail")
                                .ghost()
                                .xsmall()
                                .label("✕")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.detail = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    v_flex()
                        .p_3()
                        .gap_1()
                        .text_xs()
                        .font_family(cx.theme().mono_font_family.clone())
                        .children(lines.into_iter().map(|line| div().child(line))),
                )
                .into_any_element()
        });

        v_flex()
            .id("portmanager-root")
            .key_context("PortManager")
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &Refresh, _window, cx| {
                this.start_scan(true, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteSelected, window, cx| {
                if let Some(conn) = this.selected_connection(cx)
                    && let Some(pid) = conn.pid
                    && pid != this.self_pid
                {
                    this.confirm_kill(pid, conn.process_name.clone(), window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ViewSelected, window, cx| {
                if let Some(conn) = this.selected_connection(cx) {
                    if let Some(pid) = conn.pid {
                        this.show_detail(pid, window, cx);
                    } else {
                        this.show_toast("该连接无关联进程信息", ToastLevel::Info, cx);
                    }
                }
            }))
            .when(!self.admin, |this| {
                this.child(
                    h_flex()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .bg(cx.theme().warning.opacity(0.16))
                        .border_b_1()
                        .border_color(cx.theme().warning)
                        .child(div().flex_1().text_color(cx.theme().warning).child(
                            "⚠ 当前以普通权限运行，部分进程信息可能不可见，且无法结束受保护进程",
                        ))
                        .child(
                            Button::new("restart-admin")
                                .warning()
                                .small()
                                .label("以管理员身份重启")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.restart_as_admin(cx);
                                })),
                        ),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .w(px(250.))
                            .child(Input::new(&self.search).small().cleanable(true)),
                    )
                    .child(
                        Checkbox::new("port-only")
                            .label("仅端口")
                            .checked(self.port_only)
                            .on_click(cx.listener(|this, checked, _, cx| {
                                this.port_only = *checked;
                                this.table.update(cx, |state, cx| {
                                    state.delegate_mut().set_port_only(*checked);
                                    state.refresh(cx);
                                });
                                cx.notify();
                            })),
                    )
                    .child(
                        div().w(px(120.)).child(
                            Select::new(&self.protocol_select)
                                .small()
                                .title_prefix("协议: "),
                        ),
                    )
                    .child(
                        div().w(px(150.)).child(
                            Select::new(&self.status_select)
                                .small()
                                .title_prefix("状态: "),
                        ),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("自动"),
                    )
                    .child(
                        Switch::new("auto-refresh")
                            .checked(self.auto_refresh)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_auto(cx);
                            })),
                    )
                    .child(
                        div()
                            .w(px(78.))
                            .child(Select::new(&self.interval_select).small()),
                    )
                    .child(
                        Button::new("refresh")
                            .primary()
                            .small()
                            .label(if self.scanning {
                                "扫描中..."
                            } else {
                                "刷新查找 (F5)"
                            })
                            .loading(self.scanning)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.start_scan(true, cx);
                            })),
                    ),
            )
            .child(
                div().flex_1().min_h_0().child(
                    v_resizable("portmanager-main-split")
                        .child(
                            resizable_panel().child(
                                div()
                                    .size_full()
                                    .p_2()
                                    .child(DataTable::new(&self.table).stripe(true).bordered(true)),
                            ),
                        )
                        .when_some(detail_panel, |this, panel| {
                            this.child(resizable_panel().size(px(210.)).flex_none().child(panel))
                        }),
                ),
            )
            .child(
                h_flex()
                    .px_3()
                    .py_1p5()
                    .gap_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("共 {visible_count} 个连接"))
                    .when(visible_count != total_count, |this| {
                        this.child(format!("(总计 {total_count})"))
                    })
                    .when_some(toast, |this, toast| this.child(toast))
                    .child(div().flex_1())
                    .child(format!("最后更新: {}", self.last_update)),
            )
    }
}

fn now_time() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}
