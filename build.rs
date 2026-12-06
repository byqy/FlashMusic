fn main() {
    // 监听预置的权威图标资产与包版本变化，确保 exe / 任务栏 / 快捷方式始终嵌入最新图标与版本信息
    println!("cargo:rerun-if-changed=assets/icons/icon.ico");
    println!("cargo:rerun-if-changed=Cargo.toml");
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let version = env!("CARGO_PKG_VERSION");
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/icons/icon.ico");
        res.set("ProductName", "FlashMusic");
        res.set("FileDescription", "FlashMusic - Windows 本地音乐播放器");
        res.set("InternalName", "xyz.byqy.flashmusic");
        res.set("ProductVersion", version);
        res.set("FileVersion", version);
        res.compile().expect("编译 Windows 图标资源失败");
    }
}
