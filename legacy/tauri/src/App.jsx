import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import {
  scanPorts,
  loadDetail,
  killProcess,
  isAdmin,
  restartAsAdmin,
  ownPid,
} from "./api";

const INTERVALS = [
  { label: "1s", ms: 1000 },
  { label: "2s", ms: 2000 },
  { label: "5s", ms: 5000 },
  { label: "10s", ms: 10000 },
];

const STATUS_OPTIONS = ["全部", "监听中", "已建立", "TIME WAIT", "—"];
const PROTO_OPTIONS = ["全部", "TCP", "UDP"];

const DEFAULT_COL_WIDTHS = {
  port: 80,
  protocol: 70,
  status: 100,
  pid: 80,
  processName: 160,
  localAddr: 200,
  remoteAddr: 200,
};

const COLUMNS = [
  { key: "port", label: "端口", cls: "col-port", min: 56 },
  { key: "protocol", label: "协议", cls: "col-proto", min: 56 },
  { key: "status", label: "状态", cls: "col-status", min: 72 },
  { key: "pid", label: "PID", cls: "col-pid", min: 56 },
  { key: "processName", label: "进程名", cls: "col-name", min: 100 },
  { key: "localAddr", label: "本地地址", cls: "col-laddr", min: 120 },
  { key: "remoteAddr", label: "远程地址", cls: "col-raddr", min: 120 },
];

function statusBadgeClass(status) {
  if (status === "监听中") return "badge badge-listen";
  if (status === "已建立") return "badge badge-estab";
  if (status.includes("WAIT") || status.includes("等待")) return "badge badge-wait";
  if (status === "—" || !status) return "badge badge-none";
  return "badge badge-none";
}

function formatTime() {
  return new Date().toLocaleTimeString("zh-CN", { hour12: false });
}

/** Stable identity without status so status flips don't remount rows. */
function rowStableKey(row) {
  return `${row.protocol}|${row.localAddr}|${row.remoteAddr || ""}|${row.pid ?? ""}`;
}

function rowsEqual(a, b) {
  if (a === b) return true;
  if (!a || !b || a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const x = a[i];
    const y = b[i];
    if (
      x.port !== y.port ||
      x.protocol !== y.protocol ||
      x.status !== y.status ||
      x.pid !== y.pid ||
      x.processName !== y.processName ||
      x.localAddr !== y.localAddr ||
      x.remoteAddr !== y.remoteAddr
    ) {
      return false;
    }
  }
  return true;
}

export default function App() {
  const [rows, setRows] = useState([]);
  const [admin, setAdmin] = useState(true);
  const [selfPid, setSelfPid] = useState(0);
  const [search, setSearch] = useState("");
  const [portOnly, setPortOnly] = useState(false);
  const [proto, setProto] = useState("全部");
  const [status, setStatus] = useState("全部");
  const [autoRefresh, setAutoRefresh] = useState(false); // 默认关闭，避免频闪干扰
  const [intervalIdx, setIntervalIdx] = useState(1); // 2s
  const [manualScanning, setManualScanning] = useState(false);
  const [lastUpdate, setLastUpdate] = useState("—");
  const [selectedKey, setSelectedKey] = useState(null);
  const [sortCol, setSortCol] = useState("port");
  const [sortAsc, setSortAsc] = useState(true);
  const [colWidths, setColWidths] = useState(DEFAULT_COL_WIDTHS);

  const [detail, setDetail] = useState(null);
  const [detailPid, setDetailPid] = useState(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [detailHeight, setDetailHeight] = useState(180);

  const [toast, setToast] = useState(null);
  const toastTimer = useRef(null);

  const [menu, setMenu] = useState(null);
  const [confirm, setConfirm] = useState(null);

  const gateRef = useRef(0);
  const scanningRef = useRef(false);
  const detailPidRef = useRef(null);
  const resizeRef = useRef(null);
  const panelResizeRef = useRef(null);
  const menuRef = useRef(null);
  const confirmRef = useRef(null);
  const mainSplitRef = useRef(null);

  menuRef.current = menu;
  confirmRef.current = confirm;

  const showToast = useCallback((message, level = "info", duration = 3000) => {
    setToast({ message, level });
    if (toastTimer.current) clearTimeout(toastTimer.current);
    toastTimer.current = setTimeout(() => setToast(null), duration);
  }, []);

  const blockGate = () => {
    gateRef.current += 1;
  };
  const unblockGate = () => {
    if (gateRef.current > 0) gateRef.current -= 1;
  };

  const doScan = useCallback(
    async (manual) => {
      if (scanningRef.current) {
        if (manual) showToast("上一次扫描仍在进行中，请稍候", "warning");
        return;
      }
      scanningRef.current = true;
      // 仅手动刷新改按钮文案，自动刷新不触发 toolbar 重绘
      if (manual) setManualScanning(true);
      try {
        const data = await scanPorts();
        const next = Array.isArray(data) ? data : [];
        setRows((prev) => (rowsEqual(prev, next) ? prev : next));
        setLastUpdate(formatTime());
      } catch (e) {
        console.error(e);
        showToast("扫描失败: " + (e?.message || e), "error");
      } finally {
        scanningRef.current = false;
        if (manual) setManualScanning(false);
      }
    },
    [showToast]
  );

  useEffect(() => {
    isAdmin().then(setAdmin).catch(() => setAdmin(false));
    ownPid().then(setSelfPid).catch(() => {});
    doScan(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (!autoRefresh) return;
    const ms = INTERVALS[intervalIdx].ms;
    const id = setInterval(() => {
      if (gateRef.current > 0) return;
      doScan(false);
    }, ms);
    return () => clearInterval(id);
  }, [autoRefresh, intervalIdx, doScan]);

  useEffect(() => {
    const onKey = (e) => {
      if (e.key === "F5") {
        e.preventDefault();
        doScan(true);
      }
      if (e.key === "Delete" && selectedKey) {
        const row = rows.find((r) => rowStableKey(r) === selectedKey);
        if (row?.pid && row.pid !== selfPid) openKillConfirm(row);
      }
      if (e.key === "Escape") {
        if (menuRef.current) unblockGate();
        if (confirmRef.current) unblockGate();
        setMenu(null);
        setConfirm(null);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  useEffect(() => {
    if (!menu) return;
    const close = () => {
      setMenu(null);
      unblockGate();
    };
    window.addEventListener("click", close);
    return () => window.removeEventListener("click", close);
  }, [menu]);

  // 列宽拖拽 + 详情面板高度拖拽
  useEffect(() => {
    const onMove = (e) => {
      const col = resizeRef.current;
      if (col) {
        const delta = e.clientX - col.startX;
        const next = Math.max(col.min, col.startW + delta);
        setColWidths((w) =>
          w[col.key] === next ? w : { ...w, [col.key]: next }
        );
        return;
      }

      const panel = panelResizeRef.current;
      if (!panel) return;
      // 向上拖 = 增高，向下拖 = 变矮
      const delta = panel.startY - e.clientY;
      let next = panel.startH + delta;
      const minH = 100;
      let maxH = Math.floor(window.innerHeight * 0.7);
      if (mainSplitRef.current) {
        const splitH = mainSplitRef.current.clientHeight;
        maxH = Math.max(minH, splitH - 120);
      }
      next = Math.min(maxH, Math.max(minH, next));
      setDetailHeight((h) => (h === next ? h : next));
    };
    const onUp = () => {
      if (resizeRef.current) {
        resizeRef.current = null;
        document.body.classList.remove("col-resizing");
      }
      if (panelResizeRef.current) {
        panelResizeRef.current = null;
        document.body.classList.remove("panel-resizing");
      }
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  }, []);

  const startResize = (e, key, min) => {
    e.preventDefault();
    e.stopPropagation();
    resizeRef.current = {
      key,
      min,
      startX: e.clientX,
      startW: colWidths[key] ?? DEFAULT_COL_WIDTHS[key] ?? 80,
    };
    document.body.classList.add("col-resizing");
  };

  const startPanelResize = (e) => {
    e.preventDefault();
    e.stopPropagation();
    panelResizeRef.current = {
      startY: e.clientY,
      startH: detailHeight,
    };
    document.body.classList.add("panel-resizing");
  };

  const filtered = useMemo(() => {
    let list = rows;
    const needle = search.trim().toLowerCase();
    if (needle) {
      if (portOnly) {
        list = list.filter((r) => String(r.port).includes(needle));
      } else {
        list = list.filter(
          (r) =>
            String(r.port).includes(needle) ||
            String(r.pid ?? "").includes(needle) ||
            r.protocol.toLowerCase().includes(needle) ||
            (r.processName || "").toLowerCase().includes(needle) ||
            (r.localAddr || "").toLowerCase().includes(needle) ||
            (r.remoteAddr || "").toLowerCase().includes(needle)
        );
      }
    }
    if (proto !== "全部") list = list.filter((r) => r.protocol === proto);
    if (status !== "全部") list = list.filter((r) => r.status === status);

    const col = sortCol;
    const dir = sortAsc ? 1 : -1;
    list = [...list].sort((a, b) => {
      let va = a[col];
      let vb = b[col];
      if (col === "port" || col === "pid") {
        va = va ?? -1;
        vb = vb ?? -1;
        return (va - vb) * dir;
      }
      va = String(va ?? "").toLowerCase();
      vb = String(vb ?? "").toLowerCase();
      return va < vb ? -dir : va > vb ? dir : 0;
    });
    return list;
  }, [rows, search, portOnly, proto, status, sortCol, sortAsc]);

  const tableWidth = useMemo(
    () => COLUMNS.reduce((sum, c) => sum + (colWidths[c.key] || 80), 0),
    [colWidths]
  );

  const onHeaderClick = (key) => {
    if (resizeRef.current) return;
    if (sortCol === key) setSortAsc(!sortAsc);
    else {
      setSortCol(key);
      setSortAsc(true);
    }
  };

  const openDetail = async (pid) => {
    if (!pid) {
      showToast("该连接无关联进程信息", "info");
      return;
    }
    detailPidRef.current = pid;
    setDetailPid(pid);
    setDetailLoading(true);
    setDetail(null);
    try {
      const info = await loadDetail(pid);
      if (detailPidRef.current !== pid) return;
      setDetail(info);
    } catch {
      showToast("加载进程详情失败", "error");
    } finally {
      setDetailLoading(false);
    }
  };

  const closeDetail = () => {
    setDetailPid(null);
    setDetail(null);
    detailPidRef.current = null;
  };

  const openKillConfirm = (row) => {
    if (!row?.pid) return;
    blockGate();
    setConfirm({
      pid: row.pid,
      name: row.processName || `PID ${row.pid}`,
      warning: null,
    });
  };

  const doKill = async () => {
    if (!confirm) return;
    const { pid, name } = confirm;
    setConfirm(null);
    unblockGate();
    try {
      const result = await killProcess(pid);
      if (result.success) {
        showToast(
          `✓ 已结束 ${result.processName || name} (PID ${result.pid})`,
          "success"
        );
      } else {
        showToast(`✗ ${result.reason}`, "error");
      }
      doScan(false);
    } catch (e) {
      showToast("结束进程失败: " + (e?.message || e), "error");
    }
  };

  const onContextMenu = (e, row) => {
    e.preventDefault();
    setSelectedKey(rowStableKey(row));
    blockGate();
    setMenu({ x: e.clientX, y: e.clientY, row });
  };

  const onDoubleClick = (row) => {
    if (row.pid) openDetail(row.pid);
  };

  const onRestartAdmin = async () => {
    try {
      await restartAsAdmin();
    } catch (e) {
      showToast("提权失败: " + (e?.message || e), "error");
    }
  };

  const confirmKillNative = async (row) => {
    if (!row?.pid) return;
    blockGate();
    try {
      const confirmed = await ask(
        `进程: ${row.processName || "—"}\nPID: ${row.pid}\n\n确定要结束此进程吗？`,
        {
          title: "确认结束进程",
          kind: "warning",
          okLabel: "结束",
          cancelLabel: "取消",
        }
      );
      if (confirmed) {
        const result = await killProcess(row.pid);
        if (result.success) {
          showToast(
            `✓ 已结束 ${result.processName || row.processName} (PID ${result.pid})`,
            "success"
          );
        } else {
          showToast(`✗ ${result.reason}`, "error");
        }
        doScan(false);
      }
    } catch {
      openKillConfirm(row);
      return;
    } finally {
      unblockGate();
    }
  };

  const hasRows = rows.length > 0;

  return (
    <div className="app">
      {!admin && (
        <div className="admin-bar">
          <span>
            ⚠ 当前以普通权限运行，部分进程信息可能不可见，且无法结束受保护进程
          </span>
          <button type="button" onClick={onRestartAdmin}>
            以管理员身份重启
          </button>
        </div>
      )}

      <div className="toolbar">
        <div className="search-wrap">
          <span aria-hidden>🔍</span>
          <input
            type="search"
            placeholder={
              portOnly
                ? "仅按端口号过滤..."
                : "过滤端口 / PID / 进程名 / 协议..."
            }
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
        </div>

        <label className="check-label" title="勾选后搜索只匹配端口号">
          <input
            type="checkbox"
            checked={portOnly}
            onChange={(e) => setPortOnly(e.target.checked)}
          />
          仅端口
        </label>

        <label>协议</label>
        <select value={proto} onChange={(e) => setProto(e.target.value)}>
          {PROTO_OPTIONS.map((p) => (
            <option key={p} value={p}>
              {p}
            </option>
          ))}
        </select>

        <label>状态</label>
        <select value={status} onChange={(e) => setStatus(e.target.value)}>
          {STATUS_OPTIONS.map((s) => (
            <option key={s} value={s}>
              {s}
            </option>
          ))}
        </select>

        <div className="toolbar-spacer" />

        <label>自动</label>
        <button
          type="button"
          className={`toggle ${autoRefresh ? "on" : ""}`}
          title="切换自动刷新（默认关闭）"
          onClick={() => setAutoRefresh((v) => !v)}
          aria-pressed={autoRefresh}
        />

        <select
          value={intervalIdx}
          onChange={(e) => setIntervalIdx(Number(e.target.value))}
          style={{ minWidth: 55 }}
        >
          {INTERVALS.map((it, i) => (
            <option key={it.label} value={i}>
              {it.label}
            </option>
          ))}
        </select>

        <button
          type="button"
          className="btn btn-primary"
          onClick={() => doScan(true)}
          disabled={manualScanning}
        >
          {manualScanning ? (
            <>
              <span className="scanning-dot" />
              扫描中...
            </>
          ) : (
            "刷新查找 (F5)"
          )}
        </button>
      </div>

      <div className="main-split" ref={mainSplitRef}>
        <div className="table-wrap">
          {!hasRows && filtered.length === 0 ? (
            <div className="empty-state">
              <div className="icon">📡</div>
              <div>{manualScanning ? "正在扫描端口..." : "没有匹配的连接"}</div>
            </div>
          ) : (
            <table style={{ width: tableWidth, minWidth: "100%" }}>
              <colgroup>
                {COLUMNS.map((c) => (
                  <col
                    key={c.key}
                    style={{ width: colWidths[c.key] || DEFAULT_COL_WIDTHS[c.key] }}
                  />
                ))}
              </colgroup>
              <thead>
                <tr>
                  {COLUMNS.map((c) => (
                    <th
                      key={c.key}
                      className={`${c.cls} ${sortCol === c.key ? "sorted" : ""}`}
                      onClick={() => onHeaderClick(c.key)}
                      style={{ width: colWidths[c.key] }}
                    >
                      <span className="th-label">
                        {c.label}
                        <span className="sort-icon">
                          {sortCol === c.key ? (sortAsc ? "▲" : "▼") : "↕"}
                        </span>
                      </span>
                      <span
                        className="col-resizer"
                        onMouseDown={(e) => startResize(e, c.key, c.min)}
                        onClick={(e) => e.stopPropagation()}
                        title="拖动调整列宽"
                      />
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {filtered.length === 0 ? (
                  <tr className="empty-row">
                    <td colSpan={COLUMNS.length}>没有匹配的连接</td>
                  </tr>
                ) : (
                  filtered.map((row) => {
                    const sk = rowStableKey(row);
                    return (
                      <tr
                        key={sk}
                        className={selectedKey === sk ? "selected" : ""}
                        onClick={() => setSelectedKey(sk)}
                        onDoubleClick={() => onDoubleClick(row)}
                        onContextMenu={(e) => onContextMenu(e, row)}
                      >
                        <td className="col-port">{row.port}</td>
                        <td className="col-proto">
                          <span
                            className={
                              row.protocol === "TCP"
                                ? "badge badge-tcp"
                                : "badge badge-udp"
                            }
                          >
                            {row.protocol}
                          </span>
                        </td>
                        <td className="col-status">
                          <span className={statusBadgeClass(row.status)}>
                            {row.status}
                          </span>
                        </td>
                        <td className="col-pid">{row.pid ?? "—"}</td>
                        <td className="col-name" title={row.processName}>
                          {row.processName}
                        </td>
                        <td className="col-laddr" title={row.localAddr}>
                          {row.localAddr}
                        </td>
                        <td className="col-raddr" title={row.remoteAddr}>
                          {row.remoteAddr || "—"}
                        </td>
                      </tr>
                    );
                  })
                )}
              </tbody>
            </table>
          )}
        </div>

        {detailPid != null && (
          <div className="detail-panel" style={{ height: detailHeight }}>
            <div
              className="panel-resizer"
              onMouseDown={startPanelResize}
              title="拖动调整详情面板高度"
            >
              <span className="panel-resizer-grip" />
            </div>
            <div className="detail-header">
              <h3>
                进程详情 —{" "}
                {detailLoading
                  ? `PID ${detailPid} (加载中...)`
                  : `${detail?.name || "—"} (PID ${detailPid})`}
              </h3>
              <button type="button" className="close-btn" onClick={closeDetail}>
                ✕
              </button>
            </div>
            <div className="detail-body">
              {detailLoading
                ? "正在加载进程信息..."
                : [
                    `进程名称:  ${detail?.name || "—"}`,
                    `PID:       ${detailPid}`,
                    `完整路径:  ${detail?.exe || "—"}`,
                    `命令行:    ${detail?.cmdline || "—"}`,
                    `启动时间:  ${detail?.createTime || "—"}`,
                    `CPU:       ${
                      detail?.cpuPct != null ? `${detail.cpuPct}%` : "—"
                    }`,
                    `内存:      ${
                      detail?.memoryMb != null ? `${detail.memoryMb} MB` : "—"
                    }`,
                  ].join("\n")}
            </div>
          </div>
        )}
      </div>

      <div className="status-bar">
        <span className="count">共 {filtered.length} 个连接</span>
        {toast && <span className={`toast ${toast.level}`}>{toast.message}</span>}
        <span className="last-update">最后更新: {lastUpdate}</span>
      </div>

      {menu && (
        <div
          className="context-menu"
          style={{ left: menu.x, top: menu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            disabled={!menu.row.pid}
            onClick={() => {
              setMenu(null);
              unblockGate();
              openDetail(menu.row.pid);
            }}
          >
            查看详情
          </button>
          <div className="sep" />
          <button
            type="button"
            className="danger"
            disabled={!menu.row.pid || menu.row.pid === selfPid}
            onClick={() => {
              setMenu(null);
              unblockGate();
              confirmKillNative(menu.row);
            }}
          >
            结束进程
          </button>
        </div>
      )}

      {confirm && (
        <div
          className="modal-overlay"
          onClick={() => {
            setConfirm(null);
            unblockGate();
          }}
        >
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <h2>确认结束进程</h2>
            <p>确定要结束此进程吗？</p>
            <p>
              进程: {confirm.name}
              {"\n"}PID: {confirm.pid}
            </p>
            {confirm.warning && (
              <p className="warn-text">⚠ {confirm.warning}</p>
            )}
            <div className="modal-actions">
              <button
                type="button"
                className="btn btn-ghost"
                onClick={() => {
                  setConfirm(null);
                  unblockGate();
                }}
              >
                取消
              </button>
              <button type="button" className="btn btn-danger" onClick={doKill}>
                结束
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
