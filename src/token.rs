//! JWT Token 解析：本地校验有效期、获取过期时间（不验证签名）

use base64::Engine;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct JwtPayload {
    exp: Option<i64>,
}

fn decode_payload(token: &str) -> Option<JwtPayload> {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 || parts[0].is_empty() || parts[1].is_empty() {
        return None;
    }
    let payload = parts[1];
    let padded = format!(
        "{}{}",
        payload,
        "=".repeat((4 - payload.len() % 4) % 4)
    );
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(&padded)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(&padded))
        .ok()?;
    serde_json::from_slice::<JwtPayload>(&bytes).ok()
}

/// Token 是否本地有效（带 5 分钟缓冲）。
/// 非 JWT 格式的 token 只要非空即视为有效。
pub fn is_token_valid(token: &str) -> bool {
    if token.trim().is_empty() {
        return false;
    }
    match decode_payload(token.trim()) {
        Some(p) => match p.exp {
            Some(exp) => now_secs() < exp - 300,
            None => true,
        },
        None => true,
    }
}

/// 是否为带 exp 的三段式 JWT（CDP 抓取时用）
pub fn is_jwt(val: &str) -> bool {
    let parts: Vec<&str> = val.split('.').collect();
    if parts.len() != 3 || parts[0].is_empty() || parts[1].is_empty() || parts[2].is_empty() {
        return false;
    }
    decode_payload(val).map(|p| p.exp.is_some()).unwrap_or(false)
}

/// Token 过期时间（Unix 秒），无法解析时返回 None
pub fn token_expiry(token: &str) -> Option<i64> {
    decode_payload(token.trim())?.exp
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
