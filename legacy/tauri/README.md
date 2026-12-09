# PortManager (Rust + Tauri)

Windows 端口监控 GUI — Python 版的 Rust + Tauri + React 重写。

## 特性

- **实时扫描** — 可调自动刷新（1s/2s/5s/10s），覆盖 TCP/UDP + IPv4/IPv6
- **一键杀进程** — 右键菜单结束占用端口的进程，含系统关键进程保护、二次确认
- **进程详情** — 双击查看进程名称、完整路径、命令行、CPU/内存、启动时间
- **搜索过滤** — 按端口 / PID / 进程名 / 协议 / 状态即时过滤
- **排序** — 点击表头按任意列排序
- **权限自适应** — 普通权限可查看；管理员权限才能结束受保护进程；一键提权重启
- **交互保护** — 右键菜单 / 确认对话框期间自动暂停刷新

## 技术栈

| 层 | 技术 |
|---|---|
| 桌面壳 | Tauri 2 |
| 后端 | Rust（netstat2 + sysinfo） |
| 前端 | React 18 + Vite + 原生 CSS |
| 打包 | Tauri bundler → MSI / NSIS |

## 环境要求

- Windows 10/11
- [Rust](https://rustup.rs/) stable（MSVC toolchain）
- [Node.js](https://nodejs.org/) ≥ 18
- Visual Studio Build Tools（C++ 桌面开发）
- WebView2（Win10/11 通常已预装）

## 快速开始

```bash
cd portmanager-rust
npm install
npm run tauri dev
```

### 生产构建

```bash
npm run tauri build
# 产物位于 src-tauri/target/release/bundle/
```

## 项目结构

```
portmanager-rust/
├── index.html              # Vite 入口 HTML
├── package.json
├── vite.config.js
├── src/
│   ├── main.jsx            # React 挂载
│   ├── App.jsx             # 主界面（表格/过滤/详情/右键菜单）
│   ├── api.js              # Tauri invoke 封装
│   └── styles.css          # 界面样式
└── src-tauri/
    ├── Cargo.toml
    ├── tauri.conf.json
    ├── capabilities/
    │   └── default.json
    ├── icons/              # 应用图标
    └── src/
        ├── main.rs
        ├── lib.rs          # Tauri commands 注册
        ├── scanner.rs      # 端口扫描
        ├── process.rs      # 进程详情 + 杀进程 + 保护名单
        └── admin.rs        # 管理员检测 / 提权重启
```

## 与 Python 版对照

| 能力 | Python (PySide6) | Rust (Tauri) |
|------|------------------|--------------|
| 端口扫描 | psutil.net_connections | netstat2 |
| 进程信息 | psutil.Process | sysinfo |
| 杀进程 | terminate → kill → taskkill | sysinfo.kill → taskkill /F |
| 系统保护 | PID/名称/路径白名单 | 同逻辑 |
| UI | Qt 表格模型 | React 表格 + CSS |
| 自动刷新 | QTimer + qasync | setInterval + invoke |
| 提权 | ShellExecute runas | ShellExecuteW runas |

## 许可证

MIT
