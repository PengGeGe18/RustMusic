use reqwest::Client;
use std::time::Duration;

pub const UA_CHROME_134: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";
pub const UA_CHROME_148: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/148.0.0.0 Safari/537.36";

/// 通用客户端：关闭证书校验（对齐 LenoWeb 的 setSSLVerify(false)）
pub fn client(timeout_secs: u64) -> Client {
    Client::builder()
        .danger_accept_invalid_certs(true)
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent(UA_CHROME_134)
        .build()
        .unwrap_or_else(|_| Client::new())
}

/// 不跟随重定向的客户端（读取 302 Location 用）
pub fn no_redirect_client(timeout_secs: u64) -> Client {
    Client::builder()
        .danger_accept_invalid_certs(true)
        .timeout(Duration::from_secs(timeout_secs))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(UA_CHROME_148)
        .build()
        .unwrap_or_else(|_| Client::new())
}

pub fn json_str(v: &serde_json::Value, key: &str) -> String {
    match v.get(key) {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

pub fn json_i64(v: &serde_json::Value, key: &str) -> i64 {
    match v.get(key) {
        Some(serde_json::Value::Number(n)) => n.as_i64().unwrap_or(0),
        Some(serde_json::Value::String(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

pub fn parse_range_total(content_range: &str) -> i64 {
    if content_range.is_empty() {
        return -1;
    }
    let slash = match content_range.find('/') {
        Some(i) => i,
        None => return -1,
    };
    let tail = content_range[slash + 1..].trim();
    if tail.is_empty() || tail == "*" {
        return -1;
    }
    if !tail.bytes().all(|b| b.is_ascii_digit()) {
        return -1;
    }
    tail.parse().unwrap_or(-1)
}
