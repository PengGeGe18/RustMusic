//! 第三方聚合接口取直链，对应 thirdparty.leno。

use crate::http::{json_i64, json_str, no_redirect_client, parse_range_total, UA_CHROME_148};
use crate::util::ext_from_url;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};

pub const NETEASE_LEVELS: [&str; 5] = ["jymaster", "hires", "lossless", "exhigh", "standard"];
pub const QQ_QUALITIES: [i64; 6] = [14, 13, 12, 11, 10, 9];
pub const KUGOU_BRS: [&str; 2] = ["2000", "999000"];

static WY_NOFLAC: AtomicBool = AtomicBool::new(false);

pub fn qinglvai_url(songid: &str, level: &str) -> String {
    format!(
        "https://music.qinglvai.top/api/index.php?route=/music/url&id={}&level={}&use=play&source=netease",
        songid, level
    )
}

pub fn vkeys_url(mid: &str, quality: i64) -> String {
    format!(
        "https://api.vkeys.cn/music/tencent/song/link?mid={}&quality={}",
        mid, quality
    )
}

pub fn baka_meting_url(server: &str, id: &str, br: &str) -> String {
    format!(
        "https://api.baka.plus/meting/?server={}&type=url&id={}&br={}",
        server, id, br
    )
}

pub fn haitangw_wy_url(songid: &str, level: &str) -> String {
    format!(
        "https://musicapi.haitangw.net/music/wy.php?id={}&level={}&type=json",
        songid, level
    )
}

/// 直链真实体积（HEAD → 失败时 Range 探测）；探不到 ⇒ 0
pub async fn remote_len(link: &str) -> i64 {
    let c = crate::http::client(20);
    if let Ok(r) = c.head(link).header("User-Agent", UA_CHROME_148).send().await {
        if r.status().is_success() {
            if let Some(cl) = r.headers().get("content-length").and_then(|v| v.to_str().ok()) {
                if let Ok(n) = cl.trim().parse::<i64>() {
                    if n > 0 {
                        return n;
                    }
                }
            }
        }
    }
    let tmp = crate::http::client(20);
    if let Ok(r2) = tmp
        .head(link)
        .header("User-Agent", UA_CHROME_148)
        .header("Range", "bytes=0-0")
        .send()
        .await
    {
        let st = r2.status().as_u16();
        if st == 206 {
            let cr = r2
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            let n = parse_range_total(cr);
            if n > 0 {
                return n;
            }
        } else if st == 200 {
            if let Some(cl) = r2.headers().get("content-length").and_then(|v| v.to_str().ok()) {
                if let Ok(n) = cl.trim().parse::<i64>() {
                    if n > 0 {
                        return n;
                    }
                }
            }
        }
    }
    0
}

async fn payload(link: String, size: i64) -> (String, String, i64) {
    let size = if size <= 0 { remote_len(&link).await } else { size };
    let ext = ext_from_url(&link);
    (link, ext, size)
}

/// qinglvai → Some((url, size, code))；解析不出 ⇒ None
fn parse_qinglvai(body: &str) -> Option<(String, i64, i64)> {
    let root: Value = serde_json::from_str(body).ok()?;
    if !root.is_object() {
        return None;
    }
    let code = json_i64(&root, "code");
    if code != 0 {
        return Some((String::new(), 0, code));
    }
    let song = root
        .get("data")
        .and_then(|d| d.get("song"))
        .cloned()
        .unwrap_or(Value::Null);
    let link = json_str(&song, "url");
    if !link.starts_with("http") {
        return None;
    }
    Some((link, json_i64(&song, "size"), 0))
}

fn parse_vkeys(body: &str) -> String {
    let root: Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    let link = root
        .get("data")
        .map(|d| json_str(d, "url"))
        .unwrap_or_default();
    if link.starts_with("http") {
        link
    } else {
        String::new()
    }
}

fn parse_haitangw(body: &str) -> String {
    parse_vkeys(body)
}

async fn redirect_target(api: &str) -> String {
    let c = no_redirect_client(20);
    let resp = match c.get(api).send().await {
        Ok(r) => r,
        Err(_) => return String::new(),
    };
    let mut link = resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim()
        .to_string();
    if link.is_empty() {
        let body = resp.text().await.unwrap_or_default();
        let b = body.trim();
        if b.starts_with('{') {
            if let Ok(j) = serde_json::from_str::<Value>(b) {
                link = json_str(&j, "url").trim().to_string();
            }
        }
    }
    if !link.starts_with("http") {
        return String::new();
    }
    if link == api {
        return String::new();
    }
    link
}

async fn netease_url(client: &reqwest::Client, songid: &str) -> Option<(String, String, i64)> {
    for lv in NETEASE_LEVELS {
        if WY_NOFLAC.load(Ordering::Relaxed) {
            break;
        }
        let api = qinglvai_url(songid, lv);
        let resp = match client.get(&api).header("User-Agent", UA_CHROME_148).send().await {
            Ok(r) if r.status().is_success() => r,
            _ => continue,
        };
        let body = resp.text().await.unwrap_or_default();
        let p = match parse_qinglvai(&body) {
            Some(v) => v,
            None => continue,
        };
        if p.2 == 42903 {
            WY_NOFLAC.store(true, Ordering::Relaxed);
            break;
        }
        if p.2 != 0 {
            continue;
        }
        return Some(payload(p.0, p.1).await);
    }
    let h = client
        .get(haitangw_wy_url(songid, "jymaster"))
        .header("User-Agent", UA_CHROME_148)
        .send()
        .await;
    if let Ok(r) = h {
        if r.status().is_success() {
            let body = r.text().await.unwrap_or_default();
            let link = parse_haitangw(&body);
            if !link.is_empty() {
                return Some(payload(link, 0).await);
            }
        }
    }
    None
}

async fn qq_url(client: &reqwest::Client, mid: &str) -> Option<(String, String, i64)> {
    for q in QQ_QUALITIES {
        let api = vkeys_url(mid, q);
        let resp = match client.get(&api).header("User-Agent", UA_CHROME_148).send().await {
            Ok(r) if r.status().is_success() => r,
            _ => continue,
        };
        let body = resp.text().await.unwrap_or_default();
        let link = parse_vkeys(&body);
        if !link.is_empty() {
            return Some(payload(link, 0).await);
        }
    }
    let link = redirect_target(&baka_meting_url("tencent", mid, "999000")).await;
    if !link.is_empty() {
        return Some(payload(link, 0).await);
    }
    None
}

async fn kugou_url(_client: &reqwest::Client, hash: &str) -> Option<(String, String, i64)> {
    for br in KUGOU_BRS {
        let link = redirect_target(&baka_meting_url("kugou", hash, br)).await;
        if !link.is_empty() {
            return Some(payload(link, 0).await);
        }
    }
    None
}

/// 对外唯一出口：返回 (直链, ext, 字节数)
pub async fn resolve(src: &str, songid: &str) -> Option<(String, String, i64)> {
    if songid.is_empty() {
        return None;
    }
    let c = crate::http::client(20);
    match src {
        "netease" => netease_url(&c, songid).await,
        "qq" => qq_url(&c, songid).await,
        "kugou" => kugou_url(&c, songid).await,
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_recipes() {
        assert_eq!(
            qinglvai_url("123", "lossless"),
            "https://music.qinglvai.top/api/index.php?route=/music/url&id=123&level=lossless&use=play&source=netease"
        );
        assert_eq!(
            vkeys_url("abc", 14),
            "https://api.vkeys.cn/music/tencent/song/link?mid=abc&quality=14"
        );
        assert_eq!(
            baka_meting_url("kugou", "HASH", "2000"),
            "https://api.baka.plus/meting/?server=kugou&type=url&id=HASH&br=2000"
        );
    }

    #[test]
    fn parse_responses() {
        let q = r#"{"code":0,"data":{"song":{"url":"https://x/a.flac","size":118834452}}}"#;
        assert_eq!(parse_qinglvai(q), Some(("https://x/a.flac".into(), 118834452, 0)));
        let q2 = r#"{"code":42903,"msg":"limit"}"#;
        assert_eq!(parse_qinglvai(q2), Some((String::new(), 0, 42903)));
        assert_eq!(parse_vkeys(r#"{"data":{"url":"https://x/b.mp3"}}"#), "https://x/b.mp3");
        assert_eq!(parse_vkeys(r#"{"data":{}}"#), "");
    }
}
