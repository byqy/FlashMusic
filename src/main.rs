#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! FlashMusic 主程序入口（Iced 0.13.1 守护进程模式）

use flash_music::services::single_instance::{self, InstanceAcquireResult};
use flash_music::storage;
use flash_music::ui::theme;
use flash_music::ui::App;
use flash_music::win;

pub fn main() -> iced::Result {
    // 1. 单实例互斥锁检查：若已有实例运行，则将外部打开的音频或 .fmplugin 路径转发给主实例后退出
    let args: Vec<String> = std::env::args().collect();
    let (_instance_guard, ipc_rx) = match single_instance::acquire_or_forward(&args) {
        InstanceAcquireResult::Primary { guard, rx } => (guard, rx),
        InstanceAcquireResult::SecondaryForwarded => return Ok(()),
    };
    single_instance::set_startup_context(single_instance::openable_paths_from_args(&args), ipc_rx);

    // 2. 主线程初始化 COM STA（供 ITaskbarList3 与 rfd 原生对话框复用）
    win::init_com_sta();

    // 3. 读取持久化自定义字体并启动 Iced 守护进程
    let initial_font = storage::load_state().font_family;
    theme::set_active_font(initial_font.as_deref());

    let mut daemon = iced::daemon("FlashMusic", App::update, App::view)
        .subscription(App::subscription)
        .theme(App::theme)
        .default_font(theme::font_regular());

    for font_bytes in win::load_windows_system_fonts() {
        daemon = daemon.font(font_bytes);
    }

    daemon.run_with(App::new)
}
