//! 配置管理 - 与 Python 版共用 `%USERPROFILE%\.sunplug-monitor\config.json`
//!
//! 未知字段通过 `extra` 原样保留，保证与 Python 版配置互相兼容。

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn default_client_id() -> String {
    "kNUC97u86Zr7mt9xeZVl".into()
}

fn default_poll_interval() -> u64 {
    30
}

fn default_window_position() -> [f64; 2] {
    [100.0, 100.0]
}

fn default_opacity() -> f64 {
    0.95
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceConfig {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default = "default_threshold")]
    pub power_alert_threshold: f64,
}

fn default_threshold() -> f64 {
    10.0
}

fn default_theme() -> String {
    "system".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub token: String,
    pub refresh_token: String,
    #[serde(default = "default_client_id")]
    pub client_id: String,
    pub devices: Vec<DeviceConfig>,
    pub display_mode: String,
    pub show_power: bool,
    pub show_current: bool,
    pub show_voltage: bool,
    pub show_kwh: bool,
    #[serde(default = "default_poll_interval")]
    pub poll_interval: u64,
    pub auto_start: bool,
    #[serde(default = "default_window_position")]
    pub window_position: [f64; 2],
    #[serde(default = "default_opacity")]
    pub window_opacity: f64,
    pub window_always_on_top: bool,
    pub notify_on_status_change: bool,
    pub snap_enabled: bool,
    pub snap_threshold: i64,
    pub snap_hidden_ratio: f64,
    pub snap_edge: Option<String>,
    pub power_alert_enabled: bool,
    /// 外观主题："system" | "dark" | "light"
    #[serde(default = "default_theme")]
    pub theme: String,
    /// 保留 Python 版写入的未知字段，避免覆盖丢失
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            token: String::new(),
            refresh_token: String::new(),
            client_id: default_client_id(),
            devices: Vec::new(),
            display_mode: "floating".into(),
            show_power: true,
            show_current: true,
            show_voltage: false,
            show_kwh: false,
            poll_interval: default_poll_interval(),
            auto_start: false,
            window_position: default_window_position(),
            window_opacity: default_opacity(),
            window_always_on_top: true,
            notify_on_status_change: true,
            snap_enabled: true,
            snap_threshold: 20,
            snap_hidden_ratio: 0.7,
            snap_edge: None,
            power_alert_enabled: false,
            theme: default_theme(),
            extra: serde_json::Map::new(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    let home = std::env::var("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    home.join(".sunplug-monitor")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

impl Config {
    pub fn load() -> Self {
        let path = config_path();
        match fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Config>(&text) {
                Ok(cfg) => cfg,
                Err(e) => {
                    eprintln!("[config] 解析失败: {e}，使用默认配置");
                    Config::default()
                }
            },
            Err(_) => Config::default(),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = config_path();
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(&path, text).map_err(|e| e.to_string())
    }

    pub fn reset_to_default(&mut self) {
        *self = Config::default();
    }

    /// 粘贴进来的可能是 JSON 字符串，尝试提取 access_token
    pub fn normalize_token(raw: &str) -> String {
        let token = raw.trim();
        if token.starts_with('{') {
            if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(token)
            {
                if let Some(v) = map.get("access_token").and_then(|v| v.as_str()) {
                    return v.to_string();
                }
            }
        }
        token.to_string()
    }
}
