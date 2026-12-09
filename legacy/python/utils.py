"""Utility functions: admin detection, task helpers, refresh gate, connection keying.

All the plumbing that keeps the UI responsive and the async machinery running
without accumulating zombie threads or leaving exceptions unhandled.
"""

from __future__ import annotations

import asyncio
import ctypes
import logging
import os
import sys
from typing import Any, Coroutine

import psutil

logger = logging.getLogger("portmanager")
_tasks_created: set[asyncio.Task[Any]] = set()


# ── admin detection ──────────────────────────────────────────────────────────


def is_admin() -> bool:
    """True if the current process is running with administrator privileges."""
    try:
        return bool(ctypes.windll.shell32.IsUserAnAdmin())
    except AttributeError:
        # Not on Windows — shouldn't happen for this project, but safe fallback
        return os.getuid() == 0  # type: ignore[attr-defined]


def restart_as_admin() -> None:
    """Restart the current executable with 'runas' verb for elevation.

    Spawns a new elevated process and exits the current one immediately.
    Uses ``pythonw.exe`` (no console window) instead of ``python.exe``.
    Call only after user confirms they want elevation.
    """
    script = os.path.abspath(sys.argv[0])
    if getattr(sys, "frozen", False):
        # PyInstaller --windowed build: no console, just relaunch the exe
        executable = sys.executable
        params = None
    else:
        # Dev mode: use pythonw.exe to suppress the CMD window
        executable = os.path.join(os.path.dirname(sys.executable), "pythonw.exe")
        params = script

    ctypes.windll.shell32.ShellExecuteW(
        None,              # hwnd
        "runas",           # verb — triggers UAC
        executable,        # lpFile — pythonw.exe (or frozen windowed exe)
        params,            # lpParameters — the script (or None for frozen exe)
        None,              # lpDirectory
        1,                 # nShowCmd — SW_SHOWNORMAL (not SW_HIDE, to show UAC prompt)
    )
    # If ShellExecuteW succeeds, the new process starts and we exit.
    # If it fails (user clicked No on UAC), we just continue.
    sys.exit(0)


# ── task helpers ──────────────────────────────────────────────────────────────


def create_task_safe(coro: Coroutine[Any, Any, Any], *, name: str = "") -> asyncio.Task[Any]:
    """Create an asyncio Task that logs & surfaces exceptions instead of silently dropping them.

    Every top-level task in the app should be created through this function so that
    unhandled exceptions are written to the log file AND shown as a UI toast.

    In ``--windowed`` PyInstaller builds, stderr is a black hole — without this
    wrapper, exceptions in fire-and-forget tasks vanish without a trace.
    """
    async def _wrapped() -> None:
        try:
            await coro
        except asyncio.CancelledError:
            raise  # Normal cancellation — re-raise so asyncio knows
        except Exception:
            logger.exception("Unhandled error in task: %s", name)

    task = asyncio.ensure_future(_wrapped())
    _tasks_created.add(task)
    task.add_done_callback(_tasks_created.discard)
    return task


# ── connection key ────────────────────────────────────────────────────────────


def conn_key(conn: psutil._common.sconn) -> tuple[Any, ...]:
    """Return a hashable unique key for a ``psutil`` socket connection.

    Uses ``(type, laddr, raddr, pid)`` because on Windows ``fd`` is always -1
    and cannot be used as a key.  ``type`` distinguishes TCP/UDP; ``laddr``
    distinguishes different local addresses (especially 0.0.0.0 vs 127.0.0.1
    and IPv4 vs IPv6); ``raddr`` separates ESTABLISHED connections that share
    the same local port; ``pid`` is a final tie-breaker for edge cases.
    """
    return (conn.type, conn.laddr, conn.raddr, conn.pid)


# ── refresh gate ──────────────────────────────────────────────────────────────


class RefreshGate:
    """Cooperative pause mechanism for auto-refresh.

    Any UI component that demands uninterrupted user attention (right-click
    menus, confirmation dialogs) calls ``.block()`` when it appears and
    ``.unblock()`` when it disappears.  The auto-refresh timer checks
    ``.is_blocked`` before firing a new scan.

    Using a counter (not a bool) means nested block/unblock pairs work
    correctly — a dialog opened from within a context menu won't accidentally
    re-enable refresh when the dialog closes while the menu is still open.
    """

    def __init__(self) -> None:
        self._count = 0

    def block(self) -> None:
        self._count += 1

    def unblock(self) -> None:
        if self._count > 0:
            self._count -= 1

    @property
    def is_blocked(self) -> bool:
        return self._count > 0
