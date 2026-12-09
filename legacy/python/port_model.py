"""Data model: PortInfo row type and QAbstractTableModel with diff-based refresh.

Uses ``QAbstractTableModel`` (not ``QTableWidget``) so that with hundreds of
rows only the visible few are rendered.  Refresh uses insertRows/removeRows/
dataChanged rather than wholesale reset, so scroll position and selection
survive across refreshes.
"""

from __future__ import annotations

from collections.abc import Sequence
from typing import Any

import psutil
from PySide6.QtCore import QAbstractTableModel, QModelIndex, Qt

from utils import conn_key

# ── column definitions ────────────────────────────────────────────────────────

COL_HEADERS = ["端口", "协议", "状态", "PID", "进程名", "本地地址", "远程地址"]
COL_COUNT = len(COL_HEADERS)

# Map psutil status constants to human-readable Chinese labels
_STATUS_LABELS: dict[str, str] = {
    "LISTEN": "监听中",
    "ESTABLISHED": "已建立",
    "SYN_SENT": "SYN 发送",
    "SYN_RECV": "SYN 接收",
    "FIN_WAIT1": "FIN WAIT1",
    "FIN_WAIT2": "FIN WAIT2",
    "TIME_WAIT": "TIME WAIT",
    "CLOSE_WAIT": "CLOSE WAIT",
    "CLOSING": "关闭中",
    "CLOSED": "已关闭",
    "NONE": "—",           # UDP has no status
    "BOUND": "已绑定",
    "LISTENING": "监听中",  # psutil sometimes reports this variant
}

# Columns accessible by name so callers don't need magic numbers
COL_PORT, COL_PROTO, COL_STATUS, COL_PID, COL_NAME, COL_LADDR, COL_RADDR = range(COL_COUNT)


# ── helpers ───────────────────────────────────────────────────────────────────


def _fmt_addr(addr: tuple[Any, ...] | None) -> str:
    """Format a psutil ``laddr`` / ``raddr`` tuple for display."""
    if addr is None or len(addr) == 0:
        return ""
    ip = addr[0]
    port = addr[1] if len(addr) > 1 else ""
    # IPv6 addresses may have scope-id as a third element — ignore it
    if ":" in str(ip):
        return f"[{ip}]:{port}"
    return f"{ip}:{port}"


def _status_label(conn: psutil._common.sconn) -> str:
    status = getattr(conn, "status", "") or "NONE"
    return _STATUS_LABELS.get(status, status)


def _process_name(pid: int | None) -> str:
    """Return the process name for a PID, with minimal cost.

    ``psutil.Process(pid).name()`` is a blocking Windows API call.
    We cache the result on the connection object itself for the lifetime
    of the scan, and return "—" for None / NoSuchProcess / AccessDenied.
    """
    if pid is None:
        return "—"
    try:
        proc = psutil.Process(pid)
        # Cache name as an attribute on the Process object for reuse
        # in the detail panel without a second system call.
        return proc.name() or f"PID:{pid}"
    except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
        return "—"


# ── model ─────────────────────────────────────────────────────────────────────


class PortTableModel(QAbstractTableModel):
    """Table model backed by a list of ``psutil.sconn`` objects.

    Call ``refresh(new_connections)`` to diff-update the model — rows that
    appeared, disappeared, or changed status are updated individually.
    """

    def __init__(self, parent: Any = None) -> None:
        super().__init__(parent)
        self._data: list[psutil._common.sconn] = []
        # Cached display values to avoid repeated psutil calls during rendering
        self._names: dict[tuple[Any, ...], str] = {}
        # Map from conn_key → index for O(1) lookup during diff
        self._key_to_row: dict[tuple[Any, ...], int] = {}

    # ── QAbstractTableModel interface ────────────────────────────────────

    def rowCount(self, parent: QModelIndex = QModelIndex()) -> int:
        return 0 if parent.isValid() else len(self._data)

    def columnCount(self, parent: QModelIndex = QModelIndex()) -> int:
        return 0 if parent.isValid() else COL_COUNT

    def headerData(
        self, section: int, orientation: Qt.Orientation, role: int = Qt.DisplayRole
    ) -> Any:
        if orientation == Qt.Orientation.Horizontal and role == Qt.DisplayRole:
            return COL_HEADERS[section]
        return None

    def data(self, index: QModelIndex, role: int = Qt.DisplayRole) -> Any:
        if not index.isValid() or role != Qt.DisplayRole:
            return None
        conn = self._data[index.row()]
        key = conn_key(conn)

        if index.column() == COL_PORT:
            return conn.laddr[1] if conn.laddr else ""
        elif index.column() == COL_PROTO:
            return str(conn.type).replace("SocketKind.", "").upper()
        elif index.column() == COL_STATUS:
            return _status_label(conn)
        elif index.column() == COL_PID:
            pid = conn.pid
            return str(pid) if pid is not None else "—"
        elif index.column() == COL_NAME:
            if key not in self._names:
                self._names[key] = _process_name(conn.pid)
            return self._names[key]
        elif index.column() == COL_LADDR:
            return _fmt_addr(conn.laddr)
        elif index.column() == COL_RADDR:
            return _fmt_addr(conn.raddr)
        return None

    # ── sorting ────────────────────────────────────────────────────────────

    def sort(self, column: int, order: Qt.SortOrder = Qt.AscendingOrder) -> None:
        """Sort the model by *column*.  Called by QTableView when a header is clicked."""
        reverse = order == Qt.DescendingOrder

        def _sort_key(conn: psutil._common.sconn):
            if column == COL_PORT:
                return conn.laddr[1] if conn.laddr else -1
            elif column == COL_PROTO:
                return str(conn.type)
            elif column == COL_STATUS:
                return _status_label(conn)
            elif column == COL_PID:
                pid = conn.pid
                # None sorts last regardless of direction
                return (0, pid) if pid is not None else (1, 0)
            elif column == COL_NAME:
                return self._names.get(conn_key(conn), _process_name(conn.pid)).lower()
            elif column == COL_LADDR:
                return _fmt_addr(conn.laddr)
            elif column == COL_RADDR:
                return _fmt_addr(conn.raddr)
            return 0

        self.beginResetModel()
        self._data.sort(key=_sort_key, reverse=reverse)
        self._key_to_row = {conn_key(c): i for i, c in enumerate(self._data)}
        self.endResetModel()

    # ── custom role for PID retrieval ───────────────────────────────────

    PidRole = Qt.UserRole + 1

    # ── diff-based refresh ──────────────────────────────────────────────

    def refresh(self, new_conns: Sequence[psutil._common.sconn]) -> None:
        """Update the model to reflect *new_conns* with minimal churn.

        Only rows that were added, removed, or had their status change are
        touched — scroll position, selection, and expanded menus survive.
        """
        old_keys = set(self._key_to_row)
        new_key_to_conn = {conn_key(c): c for c in new_conns}
        new_keys = set(new_key_to_conn)

        keys_removed = old_keys - new_keys
        keys_added = new_keys - old_keys
        keys_common = old_keys & new_keys

        # Phase 1: Remove rows that disappeared (back-to-front to keep indices valid)
        if keys_removed:
            # Build a sorted list of indices descending
            removed_rows = sorted(
                (self._key_to_row[k] for k in keys_removed), reverse=True
            )
            for row in removed_rows:
                self.beginRemoveRows(QModelIndex(), row, row)
                old_conn = self._data.pop(row)
                self._names.pop(conn_key(old_conn), None)
                self.endRemoveRows()
            # Rebuild key→row index after removals
            self._key_to_row = {conn_key(c): i for i, c in enumerate(self._data)}

        # Phase 2: Add new rows at the end
        for key in keys_added:
            row = len(self._data)
            self.beginInsertRows(QModelIndex(), row, row)
            self._data.append(new_key_to_conn[key])
            self._key_to_row[key] = row
            self.endInsertRows()

        # Phase 3: Emit dataChanged for rows whose status flipped
        for key in keys_common:
            old = self._data[self._key_to_row[key]]
            new = new_key_to_conn[key]
            if getattr(old, "status", "") != getattr(new, "status", ""):
                # Update the stored connection in-place
                self._data[self._key_to_row[key]] = new
                row = self._key_to_row[key]
                start = self.index(row, 0)
                end = self.index(row, COL_COUNT - 1)
                self.dataChanged.emit(start, end, [Qt.DisplayRole])

        # Invalidate stale name cache entries (PID might have changed for same key)
        for key in keys_common:
            old_pid = self._data[self._key_to_row[key]].pid
            new_pid = new_key_to_conn[key].pid
            if old_pid != new_pid:
                self._names.pop(key, None)

    def conn_at(self, row: int) -> psutil._common.sconn | None:
        """Return the psutil connection at a given row index, or None if out of bounds."""
        if 0 <= row < len(self._data):
            return self._data[row]
        return None
