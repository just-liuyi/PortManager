// 无终端窗口：无论 debug 还是 release，双击/启动都只显示 GUI 窗口
#![windows_subsystem = "windows"]

mod admin;
mod app;
mod model;
mod process;
mod scanner;
mod single_instance;
mod table;

use app::{DeleteSelected, PortApp, Refresh, ViewSelected};
use gpui_kit::*;

fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("f5", Refresh, None),
        KeyBinding::new("delete", DeleteSelected, Some("PortManager > DataTable")),
        KeyBinding::new("enter", ViewSelected, Some("PortManager > DataTable")),
    ]);
}

fn main() {
    if !single_instance::focus_existing_or_continue() {
        return;
    }

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::set_locale("zh-CN");
            gpui_kit::component::Theme::global_mut(cx).font_family = "Microsoft YaHei".into();
            bind_keys(cx);

            let bounds = Bounds {
                origin: point(px(120.), px(120.)),
                size: size(px(1100.), px(700.)),
            };
            gpui_kit::open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("PortManager — Windows 端口监控".into()),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(900.), px(500.))),
                    is_resizable: true,
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| PortApp::new(window, cx)),
            )
            .detach_and_log_err(cx);
        });
}
