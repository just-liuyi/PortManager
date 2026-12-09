// 始终隐藏控制台窗口，避免开发/提权时弹出 CMD 黑窗
#![windows_subsystem = "windows"]

fn main() {
    portmanager_lib::run()
}
