//! 酷狗音乐核心（搜索 / 取直链），对应 kugou_core.leno。

use crate::http::{client, json_i64, json_str, UA_CHROME_134};
use crate::model::Song;
use crate::util::fmtsize;
use md5::{Digest, Md5};
use serde_json::Value;

const SEARCH_API: &str = "https://mobilecdn.kugou.com/api/v3/search/song?";
const CDN_API: &str = "https://trackercdn.kugou.com/i/v2/";
const WEB_SEARCH_API: &str = "https://songsearch.kugou.com/song_search_v2?";

fn tier_ok(s: &Value, hashkey: &str, sizekey: &str, paykey: &str, pricekey: &str, privkey: &str) -> bool {
    if json_str(s, hashkey).is_empty() {
        return false;
    }
    if json_i64(s, sizekey) <= 0 {
        return false;
    }
    if json_i64(s, paykey) != 0 || json_i64(s, pricekey) != 0 || json_i64(s, privkey) != 0 {
        return false;
    }
    true
}

pub async fn search_rows(keyword: &str, limit: i64) -> Vec<Song> {
    let mut rows: Vec<Song> = Vec::new();
    let q = crate::util::form_encode(&[
        ("format", "json"),
        ("keyword", keyword),
        ("page", "1"),
        ("pagesize", &limit.to_string()),
        ("showtype", "1"),
    ]);
    let c = client(20);
    let resp = match c
        .get(format!("{}{}", SEARCH_API, q))
        .header("User-Agent", UA_CHROME_134)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return rows,
    };
    let body = resp.text().await.unwrap_or_default();
    let root: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(_) => return rows,
    };
    let info = match root
        .get("data")
        .and_then(|d| d.get("info"))
        .and_then(|i| i.as_array())
    {
        Some(a) => a,
        None => return rows,
    };
    for s in info {
        if !s.is_object() {
            continue;
        }
        let h128 = json_str(s, "hash");
        if h128.is_empty() {
            continue;
        }
        let (id, ext, sizeb) = if tier_ok(s, "sqhash", "sqfilesize", "pay_type_sq", "price_sq", "sqprivilege") {
            (json_str(s, "sqhash"), "flac".to_string(), json_i64(s, "sqfilesize"))
        } else if tier_ok(s, "320hash", "320filesize", "pay_type_320", "price_320", "320privilege") {
            (json_str(s, "320hash"), "mp3".to_string(), json_i64(s, "320filesize"))
        } else if tier_ok(s, "hash", "filesize", "pay_type", "price", "privilege") {
            (h128.clone(), "mp3".to_string(), json_i64(s, "filesize"))
        } else {
            (h128.clone(), String::new(), 0)
        };
        rows.push(Song {
            id,
            name: json_str(s, "songname"),
            artist: json_str(s, "singername"),
            album: json_str(s, "album_name"),
            duration: json_i64(s, "duration").to_string(),
            ext,
            sizetext: fmtsize(sizeb),
            bytes: sizeb,
            src: "kugou".into(),
            url: String::new(),
        });
    }
    if !rows.is_empty() {
        if let Some(map) = web_res_map(&c, keyword, limit).await {
            merge_web(&mut rows, &map);
        }
    }
    rows
}

async fn web_res_map(c: &reqwest::Client, keyword: &str, limit: i64) -> Option<std::collections::HashMap<String, (String, i64)>> {
    let wq = crate::util::form_encode(&[
        ("format", "json"),
        ("keyword", keyword),
        ("platform", "WebFilter"),
        ("page", "1"),
        ("pagesize", &limit.to_string()),
    ]);
    let resp = c
        .get(format!("{}{}", WEB_SEARCH_API, wq))
        .header("User-Agent", UA_CHROME_134)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.text().await.ok()?;
    Some(parse_web_res(&body))
}

pub fn parse_web_res(body: &str) -> std::collections::HashMap<String, (String, i64)> {
    let mut out = std::collections::HashMap::new();
    let root: Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => return out,
    };
    let lists = match root
        .get("data")
        .and_then(|d| d.get("lists"))
        .and_then(|l| l.as_array())
    {
        Some(a) => a,
        None => return out,
    };
    for s in lists {
        let h = json_str(s, "FileHash").to_uppercase();
        if h.is_empty() {
            continue;
        }
        let rh = json_str(s, "ResFileHash").to_uppercase();
        let rs = json_i64(s, "ResFileSize");
        if rh.is_empty() || rs <= 0 {
            continue;
        }
        let one = (rh, rs);
        for key in [h, json_str(s, "HQFileHash"), json_str(s, "SQFileHash")] {
            let kk = key.to_uppercase();
            if !kk.is_empty() {
                out.insert(kk, one.clone());
            }
        }
    }
    out
}

pub fn merge_web(rows: &mut [Song], map: &std::collections::HashMap<String, (String, i64)>) {
    if map.is_empty() {
        return;
    }
    for row in rows.iter_mut() {
        if row.ext.is_empty() {
            continue;
        }
        let cur = row.bytes;
        if cur <= 0 {
            continue;
        }
        let key = row.id.to_uppercase();
        if let Some((rh, rs)) = map.get(&key) {
            if *rs <= cur {
                continue;
            }
            row.id = rh.clone();
            row.ext = "flac".into();
            row.sizetext = fmtsize(*rs);
            row.bytes = *rs;
            row.url.clear();
        }
    }
}

pub fn cdn_key(hash: &str) -> String {
    let mut h = Md5::new();
    h.update(hash.as_bytes());
    h.update(b"kgcloudv2");
    hex::encode(h.finalize())
}

pub fn cdn_url(hash: &str) -> String {
    format!(
        "{}?cdnBackup=1&behavior=download&pid=1&cmd=21&appid=1001&hash={}&key={}",
        CDN_API,
        hash,
        cdn_key(hash)
    )
}

pub async fn get_direct_url(songid: &str) -> String {
    if songid.is_empty() {
        return String::new();
    }
    let c = client(20);
    let resp = match c
        .get(cdn_url(songid))
        .header("User-Agent", UA_CHROME_134)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return String::new(),
    };
    let body = resp.text().await.unwrap_or_default();
    let d: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    if json_i64(&d, "status") != 1 {
        return String::new();
    }
    if let Some(urls) = d.get("mp3Url").and_then(|v| v.as_array()) {
        for u in urls {
            let s = match u {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => String::new(),
            };
            if !s.is_empty() {
                return s;
            }
        }
    }
    String::new()
}
