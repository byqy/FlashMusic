fn main() {
    // 监听预置的权威图标资产变化，确保 exe / 任务栏 / 快捷方式始终嵌入最新居中音符图标
    println!("cargo:rerun-if-changed=assets/icons/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/icons/icon.ico");
        res.set("ProductName", "FlashMusic");
        res.set("FileDescription", "FlashMusic - Windows 本地音乐播放器");
        res.set("InternalName", "xyz.byqy.flashmusic");
        res.compile().expect("编译 Windows 图标资源失败");
    }
}
