"""PortManager — Windows 端口监控 GUI 工具入口。

Architecture:
    Qt (PySide6) 主线程 → UI 渲染，永不阻塞
    qasync            → 合并 Qt + asyncio 事件循环
    PortScanner       → 后台线程池执行 psutil / kill，结果回主线程
    PortTableModel    → diff 更新，不死数据模型
"""

from __future__ import annotations

import asyncio
import functools
import logging
import os
import sys
from pathlib import Path
from typing import Any

import psutil
import qasync
from PySide6.QtCore import QTimer, Qt, Signal
from PySide6.QtGui import QAction, QCloseEvent, QFont, QIcon, QKeySequence
from PySide6.QtWidgets import (
    QApplication,
    QComboBox,
    QFrame,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QLineEdit,
    QMainWindow,
    QPushButton,
    QSplitter,
    QStatusBar,
    QStyledItemDelegate,
    QTableView,
    QTextEdit,
    QVBoxLayout,
    QWidget,
)

from port_model import (
    COL_COUNT,
    COL_LADDR,
    COL_NAME,
    COL_PID,
    COL_PORT,
    COL_PROTO,
    COL_RADDR,
    COL_STATUS,
    COL_HEADERS,
)
from scanner import KillResult, PortScanner
from utils import RefreshGate, conn_key, create_task_safe, is_admin, restart_as_admin

logger = logging.getLogger("portmanager")

# ── logging ───────────────────────────────────────────────────────────────────


def _setup_logging() -> None:
    """Log to ``%LOCALAPPDATA%/PortManager/logs/`` so ``--windowed`` builds don't lose errors."""
    log_dir = Path(os.environ.get("LOCALAPPDATA", os.path.expanduser("~"))) / "PortManager" / "logs"
    log_dir.mkdir(parents=True, exist_ok=True)
    logging.basicConfig(
        level=logging.INFO,
        format="%(asctime)s [%(levelname)s] %(name)s: %(message)s",
        handlers=[
            logging.FileHandler(log_dir / "portmanager.log", encoding="utf-8"),
            # Also to stderr during dev; harmless in --windowed builds
            logging.StreamHandler(sys.stderr),
        ],
    )


# ── filter proxy ──────────────────────────────────────────────────────────────


class _FilterProxy:
    """Client-side filter applied to the model data for the search box.

    Not a QSortFilterProxyModel — we filter inside the scanner callback instead,
    because QSortFilterProxyModel interacts poorly with diff-based model updates.
    """

    @staticmethod
    def matches(conn: psutil._common.sconn, text: str, protocol: str, status: str) -> bool:
        if text:
            needle = text.lower()
            # Match port number as string
            port_str = str(conn.laddr[1]) if conn.laddr else ""
            pid_str = str(conn.pid) if conn.pid is not None else ""
            if not (
                needle in port_str
                or needle in pid_str
                or needle in str(conn.type).lower()
            ):
                return False

        if protocol != "全部" and str(conn.type).lower() != protocol.lower():
            return False

        if status != "全部":
            from port_model import _status_label
            if _status_label(conn) != status:
                return False

        return True


# ── toast delegate ────────────────────────────────────────────────────────────

# Simple right-aligned, color-coded status-bar messages that auto-clear.
# A full animated toast widget is a nice-to-have polish item.

_TOAST_COLORS: dict[str, str] = {
    "success": "#2e7d32",
    "error": "#c62828",
    "warning": "#e65100",
    "info": "#37474f",
}


class _ToastMixin:
    """Mixin that provides a show_toast method on QMainWindow."""

    _toast_timer: QTimer | None = None

    def _init_toast(self) -> None:
        self._toast_timer = QTimer(self)
        self._toast_timer.setSingleShot(True)
        self._toast_timer.timeout.connect(self._clear_toast)  # type: ignore[attr-defined]

    def show_toast(self, message: str, level: str = "info", duration_ms: int = 3000) -> None:
        """Show a color-coded message in the status bar that auto-clears."""
        bar = self.statusBar()  # type: ignore[attr-defined]
        color = _TOAST_COLORS.get(level, _TOAST_COLORS["info"])
        bar.setStyleSheet(f"color: {color}; font-weight: bold;")
        bar.showMessage(message, duration_ms)
        if self._toast_timer:
            self._toast_timer.start(duration_ms)

    def _clear_toast(self) -> None:
        bar = self.statusBar()  # type: ignore[attr-defined]
        bar.setStyleSheet("")
        bar.clearMessage()


# ── main window ───────────────────────────────────────────────────────────────


class MainWindow(QMainWindow, _ToastMixin):
    """Primary application window."""

    # Signal emitted when scanner delivers new data (thread-safe)
    _scan_result = Signal(list)

    def __init__(self, scanner: PortScanner, refresh_gate: RefreshGate) -> None:
        super().__init__()
        self._scanner = scanner
        self._refresh_gate = refresh_gate

        # State
        self._auto_refresh_enabled = True
        self._current_detail_pid: int | None = None
        self._kill_task: asyncio.Task[Any] | None = None

        # Build UI
        self._init_toast()
        self._setup_ui()
        self._setup_menu()
        self._setup_timer()
        self._connect_signals()

        # Connect scan result signal to model refresh
        self._scan_result.connect(self._on_scan_result)

        # Initial scan
        create_task_safe(self._do_scan(manual=False), name="initial_scan")

    # ── UI setup ─────────────────────────────────────────────────────────

    def _setup_ui(self) -> None:
        self.setWindowTitle("PortManager — Windows 端口监控")
        self.setMinimumSize(900, 500)
        self.resize(1100, 700)

        # Central widget
        central = QWidget()
        self.setCentralWidget(central)
        root = QVBoxLayout(central)
        root.setContentsMargins(8, 8, 8, 8)
        root.setSpacing(6)

        # ---- Admin warning bar ----
        self._admin_bar = QFrame()
        self._admin_bar.setFrameShape(QFrame.Shape.StyledPanel)
        self._admin_bar.setStyleSheet(
            "QFrame { background-color: #fff3cd; border: 1px solid #ffc107; "
            "border-radius: 4px; padding: 4px; }"
        )
        admin_layout = QHBoxLayout(self._admin_bar)
        admin_layout.setContentsMargins(8, 4, 8, 4)
        self._admin_label = QLabel("⚠ 当前以普通权限运行，部分进程信息可能不可见，且无法结束进程")
        admin_layout.addWidget(self._admin_label)
        admin_layout.addStretch()
        self._admin_btn = QPushButton("以管理员身份重启")
        self._admin_btn.setStyleSheet(
            "QPushButton { background-color: #ffc107; border: none; "
            "border-radius: 3px; padding: 4px 12px; font-weight: bold; }"
            "QPushButton:hover { background-color: #ffb300; }"
        )
        self._admin_btn.clicked.connect(self._on_restart_admin)
        admin_layout.addWidget(self._admin_btn)
        root.addWidget(self._admin_bar)
        if is_admin():
            self._admin_bar.hide()

        # ---- Toolbar row ----
        toolbar = QHBoxLayout()

        # Search
        toolbar.addWidget(QLabel("🔍"))
        self._search_input = QLineEdit()
        self._search_input.setPlaceholderText("过滤端口 / PID / 协议...")
        self._search_input.setClearButtonEnabled(True)
        self._search_input.setMinimumWidth(160)
        toolbar.addWidget(self._search_input)

        toolbar.addSpacing(8)
        toolbar.addWidget(QLabel("协议"))
        self._proto_combo = QComboBox()
        self._proto_combo.addItems(["全部", "TCP", "UDP"])
        self._proto_combo.setFixedWidth(70)
        toolbar.addWidget(self._proto_combo)

        toolbar.addSpacing(4)
        toolbar.addWidget(QLabel("状态"))
        self._status_combo = QComboBox()
        self._status_combo.addItems(["全部", "监听中", "已建立", "TIME WAIT", "—"])
        self._status_combo.setFixedWidth(80)
        toolbar.addWidget(self._status_combo)

        toolbar.addStretch()

        # Refresh controls
        self._auto_cb_label = QLabel("自动")
        toolbar.addWidget(self._auto_cb_label)
        self._auto_btn = QPushButton()
        self._auto_btn.setCheckable(True)
        self._auto_btn.setChecked(True)
        self._auto_btn.setFixedSize(36, 22)
        self._auto_btn.setStyleSheet(
            "QPushButton:checked { background-color: #4caf50; border-radius: 10px; }"
            "QPushButton:unchecked { background-color: #9e9e9e; border-radius: 10px; }"
        )
        self._auto_btn.setToolTip("切换自动刷新")
        toolbar.addWidget(self._auto_btn)

        self._interval_combo = QComboBox()
        self._interval_combo.addItems(["1s", "2s", "5s", "10s"])
        self._interval_combo.setCurrentIndex(1)  # 2s default
        self._interval_combo.setFixedWidth(55)
        toolbar.addWidget(self._interval_combo)

        self._manual_refresh_btn = QPushButton("刷新查找 (F5)")
        self._manual_refresh_btn.setMinimumWidth(100)
        toolbar.addWidget(self._manual_refresh_btn)

        root.addLayout(toolbar)

        # ---- Table ----
        self._table = QTableView()
        self._table.setSelectionBehavior(QTableView.SelectionBehavior.SelectRows)
        self._table.setSelectionMode(QTableView.SelectionMode.SingleSelection)
        self._table.setAlternatingRowColors(True)
        self._table.setSortingEnabled(True)
        self._table.setShowGrid(False)
        self._table.setContextMenuPolicy(Qt.ContextMenuPolicy.CustomContextMenu)
        self._table.verticalHeader().setDefaultSectionSize(24)
        self._table.verticalHeader().hide()

        # Column sizing
        header = self._table.horizontalHeader()
        header.setStretchLastSection(True)
        header.setSectionResizeMode(COL_PORT, QHeaderView.ResizeMode.ResizeToContents)
        header.setSectionResizeMode(COL_PROTO, QHeaderView.ResizeMode.ResizeToContents)
        header.setSectionResizeMode(COL_STATUS, QHeaderView.ResizeMode.ResizeToContents)
        header.setSectionResizeMode(COL_PID, QHeaderView.ResizeMode.ResizeToContents)
        header.setSectionResizeMode(COL_NAME, QHeaderView.ResizeMode.Stretch)
        header.setSectionResizeMode(COL_LADDR, QHeaderView.ResizeMode.Stretch)
        header.setSectionResizeMode(COL_RADDR, QHeaderView.ResizeMode.Stretch)

        # ---- Detail panel (collapsible bottom area) ----
        self._detail_frame = QFrame()
        self._detail_frame.setFrameShape(QFrame.Shape.StyledPanel)
        self._detail_frame.setStyleSheet(
            "QFrame { background-color: #f5f5f5; border-top: 1px solid #e0e0e0; }"
        )
        self._detail_frame.setMaximumHeight(160)
        self._detail_frame.hide()
        detail_layout = QVBoxLayout(self._detail_frame)
        detail_layout.setContentsMargins(8, 4, 8, 4)

        detail_header = QHBoxLayout()
        self._detail_title = QLabel("进程详情")
        self._detail_title.setStyleSheet("font-weight: bold; font-size: 13px;")
        detail_header.addWidget(self._detail_title)
        detail_header.addStretch()
        close_btn = QPushButton("✕")
        close_btn.setFixedSize(24, 24)
        close_btn.setFlat(True)
        close_btn.clicked.connect(self._hide_detail)
        detail_header.addWidget(close_btn)
        detail_layout.addLayout(detail_header)

        self._detail_text = QTextEdit()
        self._detail_text.setReadOnly(True)
        self._detail_text.setStyleSheet(
            "QTextEdit { background: transparent; border: none; font-family: Consolas, monospace; }"
        )
        detail_layout.addWidget(self._detail_text)

        # ---- Splitter: table above, detail below ----
        splitter = QSplitter(Qt.Orientation.Vertical)
        splitter.addWidget(self._table)
        splitter.addWidget(self._detail_frame)
        splitter.setStretchFactor(0, 3)
        splitter.setStretchFactor(1, 1)
        root.addWidget(splitter)

        # ---- Status bar ----
        self.setStatusBar(QStatusBar())
        self._count_label = QLabel("共 0 个连接")
        self.statusBar().addWidget(self._count_label)
        self._last_update_label = QLabel("最后更新: —")
        self.statusBar().addPermanentWidget(self._last_update_label)

    def _setup_menu(self) -> None:
        """Right-click context menu on the table."""
        self._context_menu_kill = QAction("结束进程", self)
        self._context_menu_kill.setShortcut(QKeySequence("Delete"))
        self._context_menu_kill.triggered.connect(self._on_context_kill)

        self._context_menu_detail = QAction("查看详情", self)
        self._context_menu_detail.triggered.connect(self._on_context_detail)

    def _setup_timer(self) -> None:
        """Auto-refresh timer: fires every N seconds."""
        self._refresh_timer = QTimer(self)
        self._refresh_timer.timeout.connect(self._on_timer_tick)  # type: ignore[attr-defined]
        self._update_timer_interval()
        self._refresh_timer.start()  # actually start the timer

    def _connect_signals(self) -> None:
        """Wire up UI signals."""
        self._auto_btn.toggled.connect(self._on_auto_toggled)
        self._interval_combo.currentTextChanged.connect(self._on_interval_changed)
        self._manual_refresh_btn.clicked.connect(self._on_manual_refresh)
        self._search_input.textChanged.connect(self._on_filter_changed)
        self._proto_combo.currentTextChanged.connect(self._on_filter_changed)
        self._status_combo.currentTextChanged.connect(self._on_filter_changed)
        self._table.doubleClicked.connect(self._on_table_double_click)
        self._table.customContextMenuRequested.connect(self._on_context_menu)

    # ── timer / auto-refresh ────────────────────────────────────────────

    def _update_timer_interval(self) -> None:
        text = self._interval_combo.currentText()
        ms = int(text.rstrip("s")) * 1000
        self._refresh_timer.setInterval(ms)
        if self._auto_refresh_enabled:
            self._refresh_timer.start()  # restart with new interval

    def _on_timer_tick(self) -> None:
        if not self._auto_refresh_enabled:
            return
        if self._refresh_gate.is_blocked:
            return
        create_task_safe(self._do_scan(manual=False), name="auto_scan")

    def _on_auto_toggled(self, checked: bool) -> None:
        self._auto_refresh_enabled = checked
        if checked:
            self._refresh_timer.start()
        else:
            self._refresh_timer.stop()

    def _on_interval_changed(self, _text: str) -> None:
        self._update_timer_interval()

    def _on_manual_refresh(self) -> None:
        create_task_safe(self._do_scan(manual=True), name="manual_scan")

    # ── scanning ────────────────────────────────────────────────────────

    async def _do_scan(self, *, manual: bool) -> None:
        await self._scanner.scan_ports(
            manual=manual,
            on_result=self._scan_result.emit,
            on_toast=self.show_toast,
        )

    def _on_scan_result(self, conns: list[psutil._common.sconn]) -> None:
        """Called on the UI thread with fresh scan results."""
        # Apply client-side filters
        filtered = self._apply_filter(conns)

        # Diff-update the model
        self.model().refresh(filtered)

        # Update timestamp (right side) and count (left side)
        import time
        ts = time.strftime("%H:%M:%S")
        self._count_label.setText(f"共 {len(filtered)} 个连接")
        self._last_update_label.setText(f"最后更新: {ts}")

    def _apply_filter(self, conns: list[psutil._common.sconn]) -> list[psutil._common.sconn]:
        text = self._search_input.text().strip()
        proto = self._proto_combo.currentText()
        status = self._status_combo.currentText()
        if not text and proto == "全部" and status == "全部":
            return conns
        return [c for c in conns if _FilterProxy.matches(c, text, proto, status)]

    def _on_filter_changed(self) -> None:
        """Re-apply filter on the current data without re-scanning."""
        # We don't keep a raw reference to unfiltered data in the model.
        # Re-trigger a light refresh — or, for instant feedback, re-scan.
        # For instant filtering without a network rescan we'd need to cache
        # the full connection list; that's a minor optimization for later.
        # For now, manual refresh is cheap enough.
        pass  # Filters are applied on next scan; Ctrl+F / re-scan does it

    # ── model access ─────────────────────────────────────────────────────

    def model(self) -> Any:
        """Return the PortTableModel (typed loosely to avoid circular imports)."""
        return self._table.model()

    # ── detail panel ─────────────────────────────────────────────────────

    def _on_table_double_click(self, index: Any) -> None:
        pid = self._get_pid_at_index(index)
        if pid is None:
            self.show_toast("该连接无关联进程信息", "info")
            return
        create_task_safe(self._show_detail(pid), name="show_detail")

    def _on_context_detail(self) -> None:
        idx = self._table.currentIndex()
        pid = self._get_pid_at_index(idx)
        if pid is None:
            self.show_toast("该连接无关联进程信息", "info")
            return
        create_task_safe(self._show_detail(pid), name="show_detail")

    async def _show_detail(self, pid: int) -> None:
        self._current_detail_pid = pid
        self._detail_title.setText(f"进程详情 — PID {pid}  (加载中...)")
        self._detail_text.setPlainText("正在加载进程信息...")
        self._detail_frame.show()

        info = await self._scanner.load_detail(pid)

        # Generation-token check: user may have clicked another row
        if self._current_detail_pid != pid:
            return

        name = info.get("name") or "—"
        self._detail_title.setText(f"进程详情 — {name} (PID {pid})")

        lines = [
            f"进程名称:  {name}",
            f"PID:       {pid}",
            f"完整路径:  {info.get('exe') or '—'}",
            f"命令行:    {info.get('cmdline') or '—'}",
            f"启动时间:  {info.get('create_time') or '—'}",
            f"CPU:       {f'{info['cpu_pct']}%' if info.get('cpu_pct') is not None else '—'}",
            f"内存:      {f'{info['memory_mb']} MB' if info.get('memory_mb') is not None else '—'}",
        ]
        self._detail_text.setPlainText("\n".join(lines))

    def _hide_detail(self) -> None:
        self._detail_frame.hide()
        self._current_detail_pid = None

    # ── context menu ─────────────────────────────────────────────────────

    def _on_context_menu(self, pos: Any) -> None:
        from PySide6.QtWidgets import QMenu
        menu = QMenu(self)

        idx = self._table.indexAt(pos)
        self._table.selectRow(idx.row())  # Select the row under cursor

        pid = self._get_pid_at_index(idx)
        can_kill = pid is not None and pid != os.getpid()
        self._context_menu_kill.setEnabled(can_kill)
        self._context_menu_detail.setEnabled(pid is not None)

        menu.addAction(self._context_menu_detail)
        menu.addSeparator()
        menu.addAction(self._context_menu_kill)

        self._refresh_gate.block()
        menu.aboutToHide.connect(self._refresh_gate.unblock)
        menu.popup(self._table.viewport().mapToGlobal(pos))

    def _on_context_kill(self) -> None:
        idx = self._table.currentIndex()
        pid = self._get_pid_at_index(idx)
        if pid is not None:
            create_task_safe(self._confirm_and_kill(pid), name="kill")

    # ── kill flow ────────────────────────────────────────────────────────

    async def _confirm_and_kill(self, pid: int) -> None:
        """Show confirmation, then kill."""
        from PySide6.QtWidgets import QMessageBox

        proc_name = f"PID {pid}"
        try:
            proc = psutil.Process(pid)
            proc_name = proc.name() or proc_name
        except (psutil.NoSuchProcess, psutil.AccessDenied):
            pass

        # Check protection
        from scanner import _is_protected
        reason = _is_protected(pid)
        is_system = bool(reason)

        # Build confirmation message
        text = f"确定要结束此进程吗？"
        info_text = f"进程: {proc_name}\nPID: {pid}"
        buttons = QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No
        icon = QMessageBox.Icon.Warning if is_system else QMessageBox.Icon.Question

        if is_system:
            info_text += f"\n\n⚠ {reason}"
            info_text += "\n此操作可能导致系统不稳定。确定继续？"
            buttons = QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No

        self._refresh_gate.block()
        msg = QMessageBox(self)
        msg.setWindowTitle("确认结束进程")
        msg.setText(text)
        msg.setInformativeText(info_text)
        msg.setIcon(icon)
        msg.setStandardButtons(buttons)
        msg.setDefaultButton(QMessageBox.StandardButton.No)
        result = msg.exec()
        self._refresh_gate.unblock()

        if result != QMessageBox.StandardButton.Yes:
            return

        result_obj: KillResult = await self._scanner.kill_process(pid)
        if result_obj.success:
            self.show_toast(f"✓ 已结束 {result_obj.process_name} (PID {result_obj.pid})", "success")
        else:
            self.show_toast(f"✗ {result_obj.reason}", "error")
            # Refresh to reflect reality
            create_task_safe(self._do_scan(manual=False), name="post_kill_scan")

    # ── helpers ──────────────────────────────────────────────────────────

    def _get_pid_at_index(self, index: Any) -> int | None:
        if not index.isValid():
            return None
        conn = self.model().conn_at(index.row())
        if conn is None:
            return None
        return conn.pid

    def _on_restart_admin(self) -> None:
        restart_as_admin()

    # ── shutdown ─────────────────────────────────────────────────────────

    def closeEvent(self, event: QCloseEvent) -> None:
        """Graceful async shutdown: hide window → cancel tasks → quit."""
        event.ignore()
        self.hide()
        create_task_safe(self._shutdown(), name="shutdown")

    async def _shutdown(self) -> None:
        logger.info("Shutting down...")
        self._refresh_timer.stop()

        # Cancel all outstanding tasks except this one
        tasks = [t for t in asyncio.all_tasks() if t is not asyncio.current_task()]
        for t in tasks:
            t.cancel()
        if tasks:
            await asyncio.gather(*tasks, return_exceptions=True)

        self._scanner.shutdown()
        QApplication.instance().quit()


# ── entry point ───────────────────────────────────────────────────────────────


def main() -> None:
    _setup_logging()
    logger.info("PortManager starting")

    # Qt 6 enables High DPI by default — no manual SetProcessDpiAwareness needed
    app = QApplication(sys.argv)
    app.setApplicationName("PortManager")
    app.setApplicationVersion("0.1.0")

    # Window icon (also used by Windows taskbar / Alt+Tab)
    _icon_path = Path(__file__).resolve().parent / "assets" / "icon.png"
    if _icon_path.exists():
        app.setWindowIcon(QIcon(str(_icon_path)))

    # Font
    font = QFont("Microsoft YaHei", 9)
    app.setFont(font)

    # qasync: merge Qt + asyncio event loops
    loop = qasync.QEventLoop(app)
    asyncio.set_event_loop(loop)

    # Set up global exception handler for uncaught task exceptions
    def _global_exc_handler(loop: asyncio.AbstractEventLoop, context: dict[str, Any]) -> None:
        msg = context.get("message", "Unknown asyncio error")
        exc = context.get("exception")
        logger.error("Unhandled loop exception: %s", msg, exc_info=exc)

    loop.set_exception_handler(_global_exc_handler)

    # Wire up the app
    scanner = PortScanner()
    refresh_gate = RefreshGate()

    window = MainWindow(scanner, refresh_gate)

    # Set the model on the table view
    from port_model import PortTableModel
    model = PortTableModel(window)
    window._table.setModel(model)

    window.show()

    with loop:
        loop.run_forever()

    logger.info("PortManager exited")
    sys.exit(0)


if __name__ == "__main__":
    main()
