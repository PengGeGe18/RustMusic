//! 音乐库（yinyueku.cn）核心（搜索 / 取直链），对应 yinyueku_core.leno。

use crate::http::{client, json_str, UA_CHROME_134};
use crate::model::Song;
use serde_json::Value;

pub const API: &str = "http://yinyueku.cn/api.php";
const SEP: &str = "#";

pub fn make_id(usrc: &str, sid: &str, sign: &str, lyricid: &str) -> String {
    format!("{}{}{}{}{}{}{}", usrc, SEP, sid, SEP, sign, SEP, lyricid)
}

/// 复合 id → [source, id, sign, lyric_id]
pub fn parse_id(songid: &str) -> [String; 4] {
    let mut out: Vec<String> = Vec::new();
    let mut rest = songid.to_string();
    for _ in 0..3 {
        match rest.find(SEP) {
            None => break,
            Some(p) => {
                out.push(rest[..p].to_string());
                rest = rest[p + 1..].to_string();
            }
        }
    }
    out.push(rest);
    while out.len() < 4 {
        out.push(String::new());
    }
    [out[0].clone(), out[1].clone(), out[2].clone(), out[3].clone()]
}

pub async fn search_rows(keyword: &str, limit: i64) -> Vec<Song> {
    let body = crate::util::form_encode(&[
        ("types", "search"),
        ("count", &limit.to_string()),
        ("pages", "1"),
        ("name", keyword),
    ]);
    let c = client(20);
    let resp = match c
        .post(API)
        .header("User-Agent", UA_CHROME_134)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return Vec::new(),
    };
    let text = resp.text().await.unwrap_or_default();
    parse_search(&text)
}

pub fn parse_search(body: &str) -> Vec<Song> {
    let mut rows = Vec::new();
    let arr = match serde_json::from_str::<Value>(body) {
        Ok(v) => v,
        Err(_) => return rows,
    };
    let arr = match arr.as_array() {
        Some(a) => a,
        None => return rows,
    };
    for s in arr {
        if !s.is_object() {
            continue;
        }
        let sid = json_str(s, "id");
        let usrc = json_str(s, "source");
        if sid.is_empty() || usrc.is_empty() {
            continue;
        }
        let sign = json_str(s, "sign");
        let mut lyricid = json_str(s, "lyric_id");
        if lyricid.is_empty() {
            lyricid = sid.clone();
        }
        let mut artist = String::new();
        if let Some(ar) = s.get("artist").and_then(|v| v.as_array()) {
            for a in ar {
                let one = match a {
                    Value::String(x) => x.clone(),
                    _ => String::new(),
                };
                if one.is_empty() {
                    continue;
                }
                if !artist.is_empty() {
                    artist.push('/');
                }
                artist.push_str(&one);
            }
        }
        rows.push(Song {
            id: make_id(&usrc, &sid, &sign, &lyricid),
            name: json_str(s, "name"),
            artist,
            album: json_str(s, "album"),
            duration: "0".into(),
            ext: String::new(),
            sizetext: String::new(),
            bytes: 0,
            src: "yinyueku".into(),
            url: String::new(),
        });
    }
    rows
}

pub async fn get_direct_url(songid: &str) -> String {
    if songid.is_empty() {
        return String::new();
    }
    let parts = parse_id(songid);
    let usrc = &parts[0];
    let sid = &parts[1];
    let sign = &parts[2];
    if usrc.is_empty() || sid.is_empty() {
        return String::new();
    }
    let body = crate::util::form_encode(&[
        ("types", "url"),
        ("id", sid),
        ("source", usrc),
        ("sign", sign),
    ]);
    let c = client(20);
    let resp = match c
        .post(API)
        .header("User-Agent", UA_CHROME_134)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return String::new(),
    };
    let text = resp.text().await.unwrap_or_default();
    parse_url(&text)
}

pub fn parse_url(body: &str) -> String {
    let text = body;
    match serde_json::from_str::<Value>(text) {
        Ok(v @ Value::Object(_)) => {
            let link = json_str(&v, "url").trim().to_string();
            if link.starts_with("http") {
                link
            } else {
                String::new()
            }
        }
        _ => {
            let raw = text.trim();
            if raw.starts_with("http") {
                raw.to_string()
            } else {
                String::new()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composite_id() {
        let id = make_id("netease", "123", "sig==", "456");
        assert_eq!(id, "netease#123#sig==#456");
        let p = parse_id(&id);
        assert_eq!(p, ["netease", "123", "sig==", "456"]);
        let p = parse_id("a#b");
        assert_eq!(p, ["a", "b", "", ""]);
    }

    #[test]
    fn parse_url_cases() {
        assert_eq!(parse_url(r#"{"url":"https://x/a.mp3"}"#), "https://x/a.mp3");
        assert_eq!(parse_url(r#"{"url":"None"}"#), "");
        assert_eq!(parse_url("https://x/raw.mp3\n"), "https://x/raw.mp3");
        assert_eq!(parse_url(""), "");
    }
}
