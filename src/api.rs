//! 向日葵云端 API 客户端（同步，供后台轮询线程使用）

use std::time::Duration;

use chrono::Datelike;
use serde::Deserialize;


const BASE_URL: &str = "https://sl-api.oray.com";
const WEB_API_URL: &str = "https://webapi.sunlogin.oray.com";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36";

#[derive(Debug, Clone)]
pub struct ApiError {
    pub kind: ApiErrorKind,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiErrorKind {
    /// HTTP 401/403，需要更新 Token
    AuthExpired,
    /// 网络或其他错误
    Other,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

/// 设备快照（一次轮询的结果）
#[derive(Debug, Clone, Deserialize)]
pub struct DeviceData {
    pub sn: String,
    pub name: String,
    pub online: bool,
    pub power_w: f64,
    pub current_a: f64,
    pub voltage_v: f64,
    /// 1=开启 0=关闭 None=未知
    pub switch_state: Option<i64>,
    pub daily_kwh: f64,
    pub daily_duration: u64,
    /// 本轮是否成功读取实时电参数（失败时上层沿用旧值）
    pub live_ok: bool,
    /// 本轮是否成功读取日用电
    pub daily_ok: bool,
}

#[derive(Debug, Deserialize)]
struct WakeupsResponse {
    #[serde(default)]
    devices: Vec<serde_json::Value>,
}

pub struct ApiClient {
    agent: ureq::Agent,
    pub token: String,
    pub client_id: String,
}

impl ApiClient {
    pub fn new(token: String, client_id: String) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .build()
            .new_agent();
        Self {
            agent,
            token,
            client_id,
        }
    }

    fn auth_headers(&self) -> impl Iterator<Item = (&str, String)> + '_ {
        [
            ("authorization", format!("Bearer {}", self.token)),
            ("X-ClientID", self.client_id.clone()),
            ("User-Agent", USER_AGENT.to_string()),
        ]
        .into_iter()
    }

    /// GET 并返回 (status, body)；不把 4xx/5xx 当错误
    fn get(&self, url: &str) -> Result<(u16, String), ApiError> {
        let mut req = self.agent.get(url);
        for (k, v) in self.auth_headers() {
            req = req.header(k, v);
        }
        match req.call() {
            Ok(mut resp) => {
                let status = resp.status().as_u16();
                let body = resp
                    .body_mut()
                    .read_to_string()
                    .unwrap_or_default();
                Ok((status, body))
            }
            Err(e) => Err(ApiError {
                kind: ApiErrorKind::Other,
                message: format!("请求失败: {e}"),
            }),
        }
    }

    fn map_auth(status: u16) -> Option<ApiError> {
        if status == 401 || status == 403 {
            Some(ApiError {
                kind: ApiErrorKind::AuthExpired,
                message: "Token 已过期或无效，请更新 Token".into(),
            })
        } else {
            None
        }
    }

    /// 获取智能插座列表
    pub fn get_wakeups(&self) -> Result<Vec<serde_json::Value>, ApiError> {
        let r = rand_param();
        let url = format!("{BASE_URL}/wakeups?offset=0&limit=50&r={r}");
        let (status, body) = self.get(&url)?;
        if let Some(err) = Self::map_auth(status) {
            return Err(err);
        }
        if status != 200 {
            return Err(ApiError {
                kind: ApiErrorKind::Other,
                message: format!("获取设备列表失败: HTTP {status}"),
            });
        }
        let parsed: WakeupsResponse = serde_json::from_str(&body).unwrap_or(WakeupsResponse {
            devices: vec![],
        });
        Ok(parsed.devices)
    }

    /// 实时电参数；设备离线返回 Ok(None)
    pub fn get_smartplug_online(&self, sn: &str) -> Result<Option<serde_json::Value>, ApiError> {
        let r = rand_param();
        let url = format!("{BASE_URL}/smartplugs/{sn}/electric-online?r={r}");
        let (status, body) = self.get(&url)?;
        if let Some(err) = Self::map_auth(status) {
            return Err(err);
        }
        if status == 500 {
            return Ok(None); // 离线
        }
        if status != 200 {
            return Ok(None);
        }
        if body.trim().is_empty() {
            return Ok(None);
        }
        let data: serde_json::Value = match serde_json::from_str(&body) {
            Ok(v) => v,
            Err(_) => return Ok(None),
        };
        if json_f64(data.get("result")) != Some(0.0) {
            return Ok(None);
        }
        Ok(Some(data))
    }

    /// 日用电统计
    pub fn get_smartplug_daily(&self, sn: &str) -> Result<Option<serde_json::Value>, ApiError> {
        let now = chrono::Local::now();
        let date = format!("{}-{}-{}", now.year(), now.month(), now.day());
        let r = rand_param();
        let url = format!("{BASE_URL}/smartplugs/{sn}/electric?date={date}&r={r}");
        let (status, body) = self.get(&url)?;
        if let Some(err) = Self::map_auth(status) {
            return Err(err);
        }
        if status != 200 || body.trim().is_empty() {
            return Ok(None);
        }
        let data: serde_json::Value = match serde_json::from_str(&body) {
            Ok(v) => v,
            Err(_) => return Ok(None),
        };
        if data.get("powerconsume").is_none() {
            return Ok(None);
        }
        Ok(Some(data))
    }

    /// 用 refresh_token 刷新 access_token
    pub fn refresh_token(&self, refresh_token: &str) -> Result<(String, Option<String>), ApiError> {
        let body = serde_json::json!({
            "access_token": self.token,
            "refresh_token": refresh_token,
        });
        let mut req = self
            .agent
            .post(&format!("{WEB_API_URL}/authorize/refreshing"))
            .header("Content-Type", "application/json;charset=UTF-8")
            .header("X-ClientID", &self.client_id)
            .header("User-Agent", USER_AGENT);
        if !self.token.is_empty() {
            req = req.header("authorization", format!("Bearer {}", self.token));
        }
        match req.send_json(body) {
            Ok(mut resp) => {
                let status = resp.status().as_u16();
                let text = resp.body_mut().read_to_string().unwrap_or_default();
                if status != 200 {
                    return Err(ApiError {
                        kind: if status == 401 || status == 403 {
                            ApiErrorKind::AuthExpired
                        } else {
                            ApiErrorKind::Other
                        },
                        message: format!("刷新 Token 失败: HTTP {status}"),
                    });
                }
                let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| ApiError {
                    kind: ApiErrorKind::Other,
                    message: format!("刷新 Token 响应解析失败: {e}"),
                })?;
                let access = v
                    .get("access_token")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string();
                if access.is_empty() {
                    return Err(ApiError {
                        kind: ApiErrorKind::Other,
                        message: "刷新 Token 响应缺少 access_token".into(),
                    });
                }
                let refresh = v
                    .get("refresh_token")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
                    .filter(|s| !s.is_empty());
                Ok((access, refresh))
            }
            Err(e) => Err(ApiError {
                kind: ApiErrorKind::Other,
                message: format!("刷新 Token 请求失败: {e}"),
            }),
        }
    }

    /// 拉取全部设备的完整状态
    pub fn fetch_all(&self) -> Result<Vec<DeviceData>, ApiError> {
        let wakeups = self.get_wakeups()?;
        let mut out = Vec::new();
        for raw in &wakeups {
            let sn = raw
                .get("sn")
                .or_else(|| raw.get("id"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let Some(sn) = sn else { continue };
            let name = raw
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("设备_{sn}"));
            let online = raw
                .get("isonline")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            let mut data = DeviceData {
                sn,
                name,
                online,
                power_w: 0.0,
                current_a: 0.0,
                voltage_v: 0.0,
                switch_state: None,
                daily_kwh: 0.0,
                daily_duration: 0,
                live_ok: false,
                daily_ok: false,
            };

            if data.online {
                if let Ok(Some(online_json)) = self.get_smartplug_online(&data.sn) {
                    data.power_w = json_f64(online_json.get("power")).unwrap_or(0.0) / 1000.0;
                    data.current_a = json_f64(online_json.get("curr")).unwrap_or(0.0) / 1_000_000.0;
                    data.voltage_v = json_f64(online_json.get("vol")).unwrap_or(0.0) / 1000.0;
                    data.switch_state = online_json
                        .get("sub")
                        .and_then(|s| s.get(0))
                        .and_then(|s| s.get("sw"))
                        .and_then(|v| v.as_i64());
                    data.live_ok = true;
                }
                if let Ok(Some(daily_json)) = self.get_smartplug_daily(&data.sn) {
                    data.daily_kwh = json_f64(daily_json.get("powerconsume")).unwrap_or(0.0) / 1000.0;
                    data.daily_duration = daily_json
                        .get("duration")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    data.daily_ok = true;
                }
            }
            out.push(data);
        }
        Ok(out)
    }
}

fn rand_param() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!("{}.{}", nanos % 1000, nanos)
}

/// 宽容解析数值：接受 JSON 数字与数字字符串（接口偶发用字符串返回）
fn json_f64(v: Option<&serde_json::Value>) -> Option<f64> {
    let v = v?;
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
}
