//! 开机自启动（注册表 HKCU\...\Run）

#[cfg(windows)]
pub fn set_auto_start(enable: bool) -> Result<(), String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
    use winreg::RegKey;

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let path = format!("\"{}\" --minimize", exe.display());

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
        .map_err(|e| e.to_string())?;
    // create_subkey 默认权限足够；补一次显式 SET 以兼容严格环境
    let _ = KEY_SET_VALUE;

    if enable {
        key.set_value("SunPlugMonitor", &path).map_err(|e| e.to_string())
    } else {
        match key.delete_value("SunPlugMonitor") {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(not(windows))]
pub fn set_auto_start(_: bool) -> Result<(), String> {
    Ok(())
}
