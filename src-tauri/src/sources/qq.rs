//! QQ 音乐核心（搜索 / 取直链），对应 qq_core.leno。

use crate::crypto::qq::{register_qimei, FALLBACK_Q36};
use crate::http::{client, json_i64, json_str, UA_CHROME_134};
use crate::model::Song;
use crate::util::fmtsize;
use rand::Rng;
use serde_json::Value;
use std::sync::OnceLock;
use tokio::sync::Mutex;

const API: &str = "https://u.y.qq.com/cgi-bin/musicu.fcg";
const MOD_SEARCH: &str = "music.search.SearchCgiService";
const METH_SEARCH: &str = "DoSearchForQQMusicMobile";
const MOD_VKEY: &str = "music.vkey.GetVkey";
const METH_VKEY: &str = "UrlGetVkey";
const CV: &str = "13020508";
const V: &str = "13020508";
const UID: &str = "3931641530";
const GUID: &str = "1000000000";

static Q36_CACHE: OnceLock<Mutex<Option<String>>> = OnceLock::new();

async fn q36() -> String {
    let cell = Q36_CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = cell.lock().await;
    if let Some(v) = guard.as_ref() {
        if !v.is_empty() {
            return v.clone();
        }
    }
    let mut q = register_qimei().await;
    if q.is_empty() {
        q = FALLBACK_Q36.to_string();
    }
    *guard = Some(q.clone());
    q
}

fn search_id() -> String {
    let mut rng = rand::thread_rng();
    let t = rng.gen_range(1..=20u64) as i128 * 18_014_398_509_481_984i128;
    let n = rng.gen_range(0..=4_194_304u64) as i128 * 4_294_967_296i128;
    let r = (chrono::Utc::now().timestamp() % 86400) as i128;
    (t + n + r).to_string()
}

fn comm(ct: &str, q36v: &str) -> String {
    format!(
        "{{\"ct\":{},\"cv\":{},\"v\":{},\"QIMEI36\":\"{}\",\"tmeAppID\":\"qqmusic\",\"format\":\"json\",\"inCharset\":\"-utf-8\",\"outCharset\":\"-utf-8\",\"uid\":\"{}\"}}",
        ct, CV, V, q36v, UID
    )
}

fn tiers() -> [(&'static str, &'static str, &'static str); 5] {
    [
        ("F000", "flac", "size_flac"),
        ("A000", "ape", "size_ape"),
        ("M800", "mp3", "size_320mp3"),
        ("O600", "ogg", "size_192ogg"),
        ("M500", "mp3", "size_128mp3"),
    ]
}

fn ext_from_prefix(prefix: &str) -> &'static str {
    match prefix {
        "F000" => "flac",
        "A000" => "ape",
        "O600" => "ogg",
        _ => "mp3",
    }
}

/// 复合 id → (songmid, 前缀)
pub fn parse_id(songid: &str) -> (String, String) {
    match songid.find('#') {
        None => (songid.to_string(), "M500".into()),
        Some(h) => {
            let mid = songid[..h].to_string();
            let mut p = songid[h + 1..].to_string();
            if p.is_empty() {
                p = "M500".into();
            }
            (mid, p)
        }
    }
}

async fn search_once(keyword: &str, limit: i64) -> Vec<Song> {
    let q = q36().await;
    let payload = format!(
        "{{\"searchid\":\"{}\",\"query\":{},\"search_type\":0,\"num_per_page\":{},\"page_num\":1,\"highlight\":1,\"grp\":1}}",
        search_id(),
        serde_json::to_string(keyword).unwrap_or_else(|_| "\"\"".into()),
        limit
    );
    let key = format!("{}.{}", MOD_SEARCH, METH_SEARCH);
    let body = format!(
        "{{\"comm\":{},\"{}\":{{\"module\":\"{}\",\"method\":\"{}\",\"param\":{}}}}}",
        comm("11", &q),
        key,
        MOD_SEARCH,
        METH_SEARCH,
        payload
    );
    let c = client(20);
    let resp = match c
        .post(API)
        .header("User-Agent", UA_CHROME_134)
        .header("Referer", "https://y.qq.com/")
        .header("Origin", "https://y.qq.com")
        .header("Content-Type", "application/json")
        .body(body)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return Vec::new(),
    };
    let text = resp.text().await.unwrap_or_default();
    let root: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let items = match root
        .get(&key)
        .and_then(|m| m.get("data"))
        .and_then(|d| d.get("body"))
        .and_then(|b| b.get("item_song"))
        .and_then(|i| i.as_array())
    {
        Some(a) => a,
        None => return Vec::new(),
    };
    let mut rows = Vec::new();
    for s in items {
        if !s.is_object() {
            continue;
        }
        let mid = json_str(s, "mid");
        if mid.is_empty() {
            continue;
        }
        let f = match s.get("file") {
            Some(v) if v.is_object() => v,
            _ => continue,
        };
        let pay_down = s.get("pay").map(|p| json_i64(p, "pay_down")).unwrap_or(0);
        let mut artist = String::new();
        if let Some(singers) = s.get("singer").and_then(|v| v.as_array()) {
            for a in singers {
                if !artist.is_empty() {
                    artist.push('/');
                }
                artist.push_str(&json_str(a, "name"));
            }
        }
        let album = s
            .get("album")
            .filter(|v| v.is_object())
            .map(|al| json_str(al, "name"))
            .unwrap_or_default();
        let mut prefix = String::new();
        let mut ext = String::new();
        let mut sizeb: i64 = 0;
        for (p, e, size_key) in tiers() {
            if !prefix.is_empty() {
                continue;
            }
            let sz = json_i64(f, size_key);
            if sz > 0 && pay_down == 0 {
                prefix = p.to_string();
                ext = e.to_string();
                sizeb = sz;
            }
        }
        let sizetext = if sizeb > 0 { fmtsize(sizeb) } else { String::new() };
        rows.push(Song {
            id: format!("{}#{}", mid, prefix),
            name: json_str(s, "name"),
            artist,
            album,
            duration: json_i64(s, "interval").to_string(),
            ext,
            sizetext,
            bytes: sizeb,
            src: "qq".into(),
            url: String::new(),
        });
    }
    rows
}

pub async fn search_rows(keyword: &str, limit: i64) -> Vec<Song> {
    let mut wait = 300u64;
    for i in 0..4 {
        let rows = search_once(keyword, limit).await;
        if !rows.is_empty() {
            return rows;
        }
        if i < 3 {
            tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
            wait *= 2;
        }
    }
    Vec::new()
}

async fn vkey(mid: &str, prefix: &str) -> String {
    let q = q36().await;
    let filename = format!("{}{}.{}", prefix, mid, ext_from_prefix(prefix));
    let param = format!(
        "{{\"guid\":\"{}\",\"songmid\":[\"{}\"],\"songtype\":[0],\"uin\":\"0\",\"loginflag\":1,\"platform\":\"20\",\"filename\":[\"{}\"]}}",
        GUID, mid, filename
    );
    let key = format!("{}.{}", MOD_VKEY, METH_VKEY);
    let body = format!(
        "{{\"comm\":{},\"{}\":{{\"module\":\"{}\",\"method\":\"{}\",\"param\":{}}}}}",
        comm("19", &q),
        key,
        MOD_VKEY,
        METH_VKEY,
        param
    );
    let c = client(20);
    let resp = match c
        .post(API)
        .header("User-Agent", UA_CHROME_134)
        .header("Referer", "https://y.qq.com/")
        .header("Origin", "https://y.qq.com")
        .header("Content-Type", "application/json")
        .body(body)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return String::new(),
    };
    let text = resp.text().await.unwrap_or_default();
    let root: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    let d = match root.get(&key).and_then(|m| m.get("data")) {
        Some(v) if v.is_object() => v,
        _ => return String::new(),
    };
    let sip = d
        .get("sip")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let purl = d
        .get("midurlinfo")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .map(|i| json_str(i, "purl"))
        .unwrap_or_default();
    if purl.is_empty() || sip.is_empty() {
        return String::new();
    }
    format!("{}{}", sip, purl)
}

pub async fn get_direct_url(songid: &str) -> String {
    let (mid, want) = parse_id(songid);
    let link = vkey(&mid, &want).await;
    if !link.is_empty() {
        return link;
    }
    for p in ["M800", "M500"] {
        if p == want {
            continue;
        }
        let link = vkey(&mid, p).await;
        if !link.is_empty() {
            return link;
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ids() {
        assert_eq!(parse_id("0039MnYb0qxYhV#F000"), ("0039MnYb0qxYhV".into(), "F000".into()));
        assert_eq!(parse_id("abc"), ("abc".into(), "M500".into()));
        assert_eq!(parse_id("abc#"), ("abc".into(), "M500".into()));
    }
}
