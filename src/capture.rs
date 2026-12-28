//! CDP Token 自动抓取（移植自 Python 版 token_capture.py）
//!
//! 启动带调试端口的 Chrome（独立 user-data-dir），通过 Chrome DevTools
//! Protocol 监听网络请求头 / 读取 localStorage、sessionStorage 捕获 JWT。

use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::Value;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{connect, Message, WebSocket};

type Ws = WebSocket<MaybeTlsStream<std::net::TcpStream>>;

fn set_timeout(ws: &mut Ws, d: Duration) {
    if let MaybeTlsStream::Plain(s) = ws.get_mut() {
        let _ = s.set_read_timeout(Some(d));
    }
}

use crate::token;

pub const CDP_PORT: u16 = 19222;
const LOGIN_URL: &str = "https://console.sunlogin.oray.com/personal/home";
const BASE: &str = "http://127.0.0.1:19222";

pub struct Captured {
    pub access_token: String,
    pub refresh_token: String,
    pub client_id: String,
}

/// 抓取线程 → UI 线程的事件
pub enum CaptureEvent {
    Log(String),
    Done(Option<Captured>),
}

fn http_get_json(path: &str) -> Option<Value> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(3)))
        .build()
        .new_agent();
    let mut resp = agent.get(&format!("{BASE}{path}")).call().ok()?;
    let text = resp.body_mut().read_to_string().ok()?;
    serde_json::from_str(&text).ok()
}

/// 调试端口是否已有 Chrome（自动抓取 / 手动抓取前检查）
pub fn is_chrome_running() -> bool {
    http_get_json("/json/version").is_some()
}

/// 启动带调试端口的 Chrome（独立用户数据目录，不影响日常浏览）
pub fn launch_chrome() -> Result<(), String> {
    let candidates = [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
    ];
    let local_appdata = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let user_chrome = format!(r"{local_appdata}\Google\Chrome\Application\chrome.exe");

    let paths = [candidates[0], candidates[1], user_chrome.as_str()];
    let exe = paths
        .iter()
        .find(|p| std::path::Path::new(p).exists())
        .ok_or("未找到 Chrome 浏览器，请先安装 Chrome")?;

    let user_data = format!(r"{local_appdata}\SunPlugChromeDebug");
    Command::new(exe)
        .arg(format!("--remote-debugging-port={CDP_PORT}"))
        .arg(format!("--user-data-dir={user_data}"))
        .arg("--no-first-run")
        .arg(LOGIN_URL)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("启动 Chrome 失败: {e}"))
}

/// 抓取 Token。
/// `log` 用于向 UI 回传进度；返回 None 表示超时未捕获。
pub fn capture(timeout: Duration, mut log: impl FnMut(String)) -> Option<Captured> {
    let tabs = http_get_json("/json")?;
    let tab_ws = first_tab_ws(&tabs)?;
    log("已连接 Chrome，等待登录…".into());

    let (mut ws, _) = connect(&tab_ws).ok()?;
    set_timeout(&mut ws, Duration::from_millis(400));

    send_cmd(&mut ws, "Network.enable", None);
    send_cmd(&mut ws, "Page.enable", None);

    let start = Instant::now();
    let mut next_scan = start + Duration::from_secs(5);
    let mut rescan_at: Option<Instant> = None;

    while start.elapsed() < timeout {
        if !is_chrome_running() {
            log("Chrome 已关闭，尝试读取本地存储…".into());
            if let Some(c) = read_all_storage(&mut log) {
                return Some(c);
            }
            return None;
        }

        match ws.read() {
            Ok(Message::Text(text)) => match handle_event(&text, &mut log) {
                EventOutcome::Captured(c) => return Some(c),
                EventOutcome::Rescan => {
                    rescan_at = Some(Instant::now() + Duration::from_secs(2));
                }
                EventOutcome::None => {}
            },
            Ok(Message::Close(_)) => break,
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                // 读超时：到期做一次存储扫描；页面导航后2 秒再扫一次
                let now = Instant::now();
                let due = now >= next_scan
                    || rescan_at.map(|t| now >= t).unwrap_or(false);
                if due {
                    if let Some(c) = read_all_storage(&mut log) {
                        return Some(c);
                    }
                    next_scan = now + Duration::from_secs(5);
                    rescan_at = None;
                }
            }
            Err(_) => break,
            _ => {}
        }

        // 延迟扫描标记（页面导航后）
        if let Some(t) = rescan_at {
            if Instant::now() >= t {
                if let Some(c) = read_all_storage(&mut log) {
                    return Some(c);
                }
                rescan_at = None;
                next_scan = Instant::now() + Duration::from_secs(5);
            }
        }
    }

    // 超时前最后再扫一次存储
    read_all_storage(&mut log)
}

fn first_tab_ws(tabs: &Value) -> Option<String> {
    tabs.as_array()?.iter().find_map(|t| {
        t.get("webSocketDebuggerUrl")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    })
}

fn send_cmd(ws: &mut Ws, method: &str, params: Option<Value>) {
    let mut cmd = serde_json::json!({ "id": next_id(), "method": method });
    if let Some(p) = params {
        cmd["params"] = p;
    }
    let _ = ws.send(Message::Text(cmd.to_string().into()));
}

fn next_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static ID: AtomicU64 = AtomicU64::new(1);
    ID.fetch_add(1, Ordering::Relaxed)
}

enum EventOutcome {
    None,
    Captured(Captured),
    /// 页面发生导航，延迟2 秒后重扫存储
    Rescan,
}

/// 处理一条 CDP 事件
fn handle_event(text: &str, log: &mut impl FnMut(String)) -> EventOutcome {
    let Some(v) = serde_json::from_str::<Value>(text).ok() else {
        return EventOutcome::None;
    };
    let Some(method) = v.get("method").and_then(|m| m.as_str()) else {
        return EventOutcome::None;
    };

    let auth = match method {
        "Network.requestWillBeSent" => v
            .pointer("/params/request/headers")
            .and_then(extract_bearer),
        "Network.responseReceived" => v
            .pointer("/params/response/headers")
            .and_then(extract_bearer),
        "Page.frameNavigated" => return EventOutcome::Rescan,
        _ => None,
    };

    match auth {
        Some(auth) if token::is_jwt(&auth) => {
            log("从网络请求头捕获到 Token".into());
            EventOutcome::Captured(Captured {
                access_token: auth,
                refresh_token: String::new(),
                client_id: String::new(),
            })
        }
        _ => EventOutcome::None,
    }
}

fn extract_bearer(headers: &Value) -> Option<String> {
    let obj = headers.as_object()?;
    for (k, v) in obj {
        if k.eq_ignore_ascii_case("authorization") {
            let s = v.as_str()?;
            let t = s.strip_prefix("Bearer ").unwrap_or(s).trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    None
}

/// 扫描所有标签页的 localStorage / sessionStorage
fn read_all_storage(log: &mut impl FnMut(String)) -> Option<Captured> {
    let tabs = http_get_json("/json")?;
    let arr = tabs.as_array()?;

    for tab in arr {
        let Some(tab_ws) = tab
            .get("webSocketDebuggerUrl")
            .and_then(|v| v.as_str())
        else {
            continue;
        };
        let Ok((mut ws, _)) = connect(tab_ws) else {
            continue;
        };
        set_timeout(&mut ws, Duration::from_secs(2));

        for expr in [
            "JSON.stringify(Object.entries(localStorage))",
            "JSON.stringify(Object.entries(sessionStorage))",
        ] {
            if let Some(c) = eval_and_scan(&mut ws, expr, log) {
                return Some(c);
            }
        }
    }
    None
}

fn eval_and_scan(
    ws: &mut Ws,
    expr: &str,
    log: &mut impl FnMut(String),
) -> Option<Captured> {
    let id = next_id();
    let cmd = serde_json::json!({
        "id": id,
        "method": "Runtime.evaluate",
        "params": { "expression": expr, "returnByValue": true }
    });
    ws.send(Message::Text(cmd.to_string().into())).ok()?;

    // 读到匹配 id 的响应（跳过事件）
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let msg = match ws.read() {
            Ok(Message::Text(t)) => t,
            Ok(_) => continue,
            Err(_) => return None,
        };
        let v: Value = serde_json::from_str(&msg).ok()?;
        if v.get("id").and_then(|i| i.as_u64()) != Some(id) {
            continue;
        }
        let entries: String = v
            .pointer("/result/result/value")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        if entries.is_empty() {
            return None;
        }
        return scan_entries(&entries, log);
    }
    None
}

fn scan_entries(json_str: &str, log: &mut impl FnMut(String)) -> Option<Captured> {
    let entries: Vec<Vec<Value>> = serde_json::from_str(json_str).ok()?;
    let mut out = Captured {
        access_token: String::new(),
        refresh_token: String::new(),
        client_id: String::new(),
    };

    for entry in entries {
        let Some(value) = entry.get(1).and_then(|v| v.as_str()) else {
            continue;
        };
        // 直接是 JWT
        if out.access_token.is_empty() && token::is_jwt(value) {
            out.access_token = value.to_string();
            continue;
        }
        // 是含 access_token 的 JSON 对象
        if value.starts_with('{') {
            if let Ok(obj) = serde_json::from_str::<Value>(value) {
                if out.access_token.is_empty() {
                    if let Some(at) = obj.get("access_token").and_then(|v| v.as_str()) {
                        if token::is_jwt(at) {
                            out.access_token = at.to_string();
                            out.refresh_token = obj
                                .get("refresh_token")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_string();
                        }
                    }
                }
                if out.client_id.is_empty() {
                    for key in ["client_id", "clientId", "clientid"] {
                        if let Some(c) = obj.get(key).and_then(|v| v.as_str()) {
                            out.client_id = c.to_string();
                            break;
                        }
                    }
                }
            }
        }
    }

    if !out.access_token.is_empty() {
        log("从页面存储捕获到 Token".into());
        return Some(out);
    }
    None
}
