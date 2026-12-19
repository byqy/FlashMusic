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

    // 3. 单次读取持久化状态与字体配置，复用 cosmic-text 系统字体路径索引（避免预加载 ~39MB 字体字节常驻内存）
    let persisted = storage::load_state();
    theme::set_active_font(persisted.font_family.as_deref());

    let daemon = iced::daemon("FlashMusic", App::update, App::view)
        .subscription(App::subscription)
        .theme(App::theme)
        .default_font(theme::font_regular());

    daemon.run_with(move || App::new_with_state(persisted))
}
