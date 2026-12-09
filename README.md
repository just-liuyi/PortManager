# PortManager

Windows 端口监控与进程管理工具 — 基于 **Rust + GPUI** 的原生桌面应用。

[![Release](https://img.shields.io/github/v/release/just-liuyi/PortManager?style=flat-square)](https://github.com/just-liuyi/PortManager/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg?style=flat-square)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11-0078D4?style=flat-square)](https://www.microsoft.com/windows)
[![Rust](https://img.shields.io/badge/Rust-stable-000000?style=flat-square&logo=rust)](https://www.rust-lang.org/)

> 单文件原生 GUI，无 Electron、无 WebView、无终端窗口。启动时自动检查单例，重复启动会恢复并聚焦已有窗口。

![PortManager 界面预览](screenshot.png)

## 功能

- **实时端口扫描** — TCP / UDP、IPv4 / IPv6，基于 `netstat2` + `sysinfo`
- **连接表格** — 端口、协议、状态、PID、进程名、本地地址、远程地址
- **搜索与过滤** — 全文搜索、仅端口模式、协议过滤、状态过滤
- **表格交互** — 列排序、列宽拖拽、详情面板高度拖拽、行选中
- **进程详情** — 双击或右键查看完整路径、命令行、CPU、内存、启动时间
- **结束进程** — 右键菜单 / Delete 快捷键，二次确认，保护系统关键进程
- **权限适配** — 管理员检测，普通权限可查看，一键 UAC 提权重启
- **自动刷新** — 1s / 2s / 5s / 10s 可选，默认关闭
- **单例运行** — 重复启动自动聚焦已有窗口，不会产生多个托盘/窗口实例

## 下载

前往 [Latest Release](https://github.com/just-liuyi/PortManager/releases/latest) 下载 Windows 便携版：

| 文件 | 说明 |
|---|---|
| `PortManager_0.3.0_x64-portable.zip` | 便携版压缩包，解压后直接运行 |
| `PortManager_0.3.0_x64.exe` | 单文件便携版，双击运行 |

> 程序未做代码签名，Windows SmartScreen 可能提示安全警告。查看或结束部分系统进程需要管理员权限。

## 从源码运行

### 环境要求

- Windows 10 / 11 x64
- Rust stable（MSVC toolchain）
- Visual Studio Build Tools（“使用 C++ 的桌面开发”工作负载，含 Windows SDK）

### 启动开发版

```bash
cargo run --release
```

### 生产构建

```bash
cargo build --release
# 产物：target/release/portmanager.exe
```

## 使用说明

- 点击列标题右侧的排序图标切换升序 / 降序
- 双击行打开底部进程详情面板；拖动面板上方分隔条可调整高度
- 右键行打开上下文菜单，可查看详情或结束进程
- `F5` 刷新，`Delete` 结束当前选中进程，`Enter` 查看详情
- 自动刷新默认关闭；需要在工具栏手动打开

## 项目结构

```text
PortManager/
├── src/
│   ├── main.rs            # 应用入口、窗口、快捷键
│   ├── app.rs             # 主界面与交互
│   ├── table.rs           # 表格 delegate（过滤 / 排序 / 右键菜单）
│   ├── scanner.rs         # TCP/UDP 端口扫描
│   ├── process.rs         # 进程详情、结束进程与系统保护
│   ├── admin.rs           # 管理员检测与 UAC 提权
│   ├── single_instance.rs # 单例互斥与窗口聚焦
│   └── model.rs           # 公共数据类型
├── vendor/
│   ├── gpui-pre-0.3.16/          # GPUI 快照（stable Rust 兼容补丁）
│   └── gpui-pre-macros-0.3.16/
├── legacy/                # 历史版本归档（Python / Tauri）
├── screenshot.png
├── Cargo.toml
└── LICENSE
```

## 技术栈

| 模块 | 技术 |
|---|---|
| UI | [GPUI](https://github.com/zed-industries/zed) + [gpui-component](https://github.com/longbridge/gpui-kit)（通过 `gpui-kit` 统一依赖） |
| 端口扫描 | `netstat2` |
| 进程信息 | `sysinfo` + Windows API（PEB 命令行读取） |
| 提权 | `windows-sys`（`GetTokenInformation` / `ShellExecuteW`） |
| 单例 | Windows 命名 Mutex |

## 已知说明

- `gpui-pre 0.3.16` 为上游 GPUI 的预发布快照，使用了 stable Rust 1.99 尚未稳定的
  `std::mem::DropGuard` 与 `str::trim_prefix`。项目在 `vendor/` 中保留了最小兼容补丁，
  待上游修复后可移除 `Cargo.toml` 中的 `[patch.crates-io]`。
- 程序使用 `windows_subsystem = "windows"` 构建，从启动到退出不会出现终端窗口。
- `legacy/` 目录保留旧版 Python + PySide6（v0.1.0）和 Rust + Tauri（v0.2.0）实现，仅作历史参考。

## License

本项目采用 [MIT](LICENSE) 许可证。
