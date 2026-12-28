//! 构建时把图标与版本信息嵌入 exe（需要 Windows SDK 的 rc.exe）

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");

    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/app.ico");
    res.set("ProductName", "SunPlug Monitor");
    res.set("FileDescription", "向日葵智能插座状态监测");
    res.set("CompanyName", "sunplug-monitor");
    res.set("FileVersion", env!("CARGO_PKG_VERSION"));
    res.set("ProductVersion", env!("CARGO_PKG_VERSION"));
    res.set("LegalCopyright", "MIT License");

    if let Err(e) = res.compile() {
        // 缺少 rc.exe 时不阻断构建，仅提示（exe 将没有文件图标）
        println!("cargo:warning=嵌入 exe 图标失败: {e}");
    }
}
