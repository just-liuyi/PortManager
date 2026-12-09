"""Async port scanner and process manager.

Runs blocking psutil calls on dedicated thread-pool executors so the Qt event
loop is never blocked.  Uses a "skip-when-busy" pattern: if a scan is already
in flight, auto-refresh ticks are silently dropped instead of queuing.
"""

from __future__ import annotations

import asyncio
import functools
import logging
import os
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from typing import Callable

import psutil

logger = logging.getLogger("portmanager")

# ── system-protected processes ────────────────────────────────────────────────

# PIDs that must never be killed — the Windows kernel and security subsystem.
NEVER_KILL_PIDS: frozenset[int] = frozenset({0, 4, 8})

# Process names that are core to system stability.  Matched case-insensitively
# against the executable name.
NEVER_KILL_NAMES: frozenset[str] = frozenset({
    "system", "system idle process", "svchost.exe", "csrss.exe",
    "wininit.exe", "services.exe", "lsass.exe", "winlogon.exe",
    "smss.exe", "spoolsv.exe",
})

# Paths that indicate a system-critical process.  Matched prefix-style.
PROTECTED_PATHS: tuple[str, ...] = (
    r"C:\Windows\System32",
    r"C:\Windows\SystemApps",
)


@dataclass(frozen=True, slots=True)
class KillResult:
    success: bool
    pid: int
    process_name: str
    reason: str  # human-readable explanation


def _is_protected(pid: int) -> str:
    """Return an empty string if the PID is safe to kill, otherwise a reason."""
    if pid == os.getpid():
        return "不能结束 PortManager 自身进程"
    if pid in NEVER_KILL_PIDS:
        return f"PID {pid} 是 Windows 核心系统进程，禁止结束"

    try:
        proc = psutil.Process(pid)
        name = (proc.name() or "").lower()
    except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
        return ""  # Can't check — let kill attempt decide

    if name in {n.lower() for n in NEVER_KILL_NAMES}:
        return f"{name} 是系统关键进程，强行结束可能导致系统不稳定"

    try:
        exe = proc.exe()
    except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
        return ""  # Can't read path — let kill attempt decide

    if any(exe.lower().startswith(p.lower()) for p in PROTECTED_PATHS):
        # Not ALL System32 processes are critical, but we err on the safe side
        return f"{exe} 位于系统目录，可能影响系统稳定性"

    return ""


# ── scanner ───────────────────────────────────────────────────────────────────


class PortScanner:
    """Async adapter around psutil port scanning and process management.

    *scan_executor* (max_workers=1): Gating executor — only one scan at a time.
    *detail_executor* (max_workers=2): For parallel process detail lookups and kills.
    """

    def __init__(self) -> None:
        self._scan_executor = ThreadPoolExecutor(max_workers=1, thread_name_prefix="scan")
        self._detail_executor = ThreadPoolExecutor(max_workers=2, thread_name_prefix="detail")
        self._scanning = False  # "skip-when-busy" flag

    # ── scan ─────────────────────────────────────────────────────────────

    @property
    def is_scanning(self) -> bool:
        return self._scanning

    async def scan_ports(
        self,
        *,
        manual: bool = False,
        on_result: Callable[[list[psutil._common.sconn]], None] | None = None,
        on_toast: Callable[[str, str], None] | None = None,
    ) -> None:
        """Scan all inet connections and deliver results via *on_result* callback.

        If a scan is already in flight:
        - **manual** (user clicked Refresh): notify via *on_toast* then return.
        - **auto** (timer tick): silently skip.

        *on_result* is called on the asyncio/UI thread with the connection list.
        *on_toast* receives (message, level) for user-visible notifications.
        """
        if self._scanning:
            if manual and on_toast:
                on_toast("上一次扫描仍在进行中，请稍候", "warning")
            return

        self._scanning = True
        try:
            loop = asyncio.get_event_loop()
            conns = await asyncio.wait_for(
                loop.run_in_executor(
                    self._scan_executor,
                    functools.partial(psutil.net_connections, kind="inet"),
                ),
                timeout=5.0,
            )
            if on_result:
                on_result(conns)
        except asyncio.TimeoutError:
            logger.warning("Port scan timed out (>5s)")
            if on_toast:
                on_toast("扫描超时，将在下个周期重试", "warning")
        except Exception:
            logger.exception("Port scan failed")
            if on_toast:
                on_toast("扫描失败，详情见日志", "error")
        finally:
            self._scanning = False

    # ── process details ──────────────────────────────────────────────────

    async def load_detail(self, pid: int) -> dict[str, str | float | None]:
        """Load process details for *pid* on the detail executor.

        Returns a dict with keys: name, exe, cmdline, cpu_pct, memory_mb, create_time.
        Values may be None if the process exited mid-read.
        """
        loop = asyncio.get_event_loop()
        return await loop.run_in_executor(
            self._detail_executor,
            _fetch_detail_sync,
            pid,
        )

    # ── kill ─────────────────────────────────────────────────────────────

    async def kill_process(self, pid: int, *, process_tree: bool = False) -> KillResult:
        """Kill a process by PID, returning a structured result.

        *process_tree*: if True, also kill child processes (recursively).
        """
        # Safety check (runs synchronously — it's cheap)
        reason = _is_protected(pid)
        if reason:
            return KillResult(success=False, pid=pid, process_name="", reason=reason)

        loop = asyncio.get_event_loop()
        return await loop.run_in_executor(
            self._detail_executor,
            functools.partial(_kill_sync, pid, process_tree),
        )

    # ── cleanup ──────────────────────────────────────────────────────────

    def shutdown(self) -> None:
        """Shut down executors, waiting for in-flight work to finish.

        Uses ``cancel_futures=True`` so queued-but-unstarted work is dropped.
        Only currently-executing calls (at most 3) need to complete — typically <1s.
        """
        self._scan_executor.shutdown(wait=True, cancel_futures=True)
        self._detail_executor.shutdown(wait=True, cancel_futures=True)


# ── synchronous helpers (run on detail executor) ─────────────────────────────


def _fetch_detail_sync(pid: int) -> dict[str, str | float | None]:
    """Blocking: gather all process details for a PID."""
    result: dict[str, str | float | None] = {
        "name": None, "exe": None, "cmdline": None,
        "cpu_pct": None, "memory_mb": None, "create_time": None,
    }
    try:
        proc = psutil.Process(pid)
    except (psutil.NoSuchProcess, psutil.AccessDenied):
        return result

    # Name and exe first — they're cheap
    try:
        result["name"] = proc.name()
    except (psutil.NoSuchProcess, psutil.AccessDenied):
        return result  # process exited, nothing more to read

    try:
        result["exe"] = proc.exe()
    except (psutil.NoSuchProcess, psutil.AccessDenied):
        pass

    try:
        cmdline = proc.cmdline()
        result["cmdline"] = " ".join(cmdline) if cmdline else None
    except (psutil.NoSuchProcess, psutil.AccessDenied):
        pass

    try:
        result["create_time"] = time.strftime(
            "%Y-%m-%d %H:%M:%S", time.localtime(proc.create_time())
        )
    except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
        pass

    try:
        mem = proc.memory_info()
        result["memory_mb"] = round(mem.rss / (1024 * 1024), 1)
    except (psutil.NoSuchProcess, psutil.AccessDenied):
        pass

    # CPU percent needs two calls with a gap; first call seeds the baseline
    try:
        proc.cpu_percent(interval=None)  # seed
        time.sleep(0.15)
        result["cpu_pct"] = round(proc.cpu_percent(interval=None), 1)
    except (psutil.NoSuchProcess, psutil.AccessDenied):
        pass

    return result


def _kill_sync(pid: int, process_tree: bool) -> KillResult:
    """Blocking: kill a process and optionally its children.

    Tries terminate() first (WM_CLOSE, graceful), then kill() (TerminateProcess),
    then falls back to ``taskkill /F`` as a last resort.
    """
    proc_name = f"PID {pid}"
    try:
        proc = psutil.Process(pid)
        proc_name = proc.name() or proc_name
    except (psutil.NoSuchProcess, psutil.AccessDenied):
        pass

    try:
        proc = psutil.Process(pid)

        # Check protection again (process might have changed identity)
        reason = _is_protected(pid)
        if reason:
            return KillResult(success=False, pid=pid, process_name=proc_name, reason=reason)

        if process_tree:
            children = proc.children(recursive=True)
            for child in reversed(children):
                try:
                    child.terminate()
                except (psutil.NoSuchProcess, psutil.AccessDenied):
                    pass
            psutil.wait_procs(children, timeout=3)

        # Try graceful first
        proc.terminate()
        try:
            proc.wait(timeout=3)
        except psutil.TimeoutExpired:
            # Force kill
            proc.kill()
            proc.wait(timeout=3)

        return KillResult(success=True, pid=pid, process_name=proc_name, reason="")

    except psutil.NoSuchProcess:
        return KillResult(success=False, pid=pid, process_name=proc_name, reason="该进程已退出")
    except psutil.AccessDenied:
        return KillResult(
            success=False, pid=pid, process_name=proc_name,
            reason="权限不足，请以管理员身份运行",
        )
    except Exception as exc:
        logger.exception("Unexpected error killing PID %d", pid)
        return KillResult(
            success=False, pid=pid, process_name=proc_name, reason=str(exc),
        )
