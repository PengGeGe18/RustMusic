//! 网易云音乐核心（搜索 / 取直链），对应 netease_core.leno。

use crate::crypto::netease::weapi_body;
use crate::http::{client, json_i64, json_str, UA_CHROME_134};
use crate::model::Song;
use crate::util::fmtsize;
use serde_json::Value;

const BASE: &str = "https://music.163.com";
const SEARCH_PATH: &str = "/weapi/search/get?csrf_token=";
const URL_PATH: &str = "/weapi/song/enhance/player/url/v1?csrf_token=";
const LEVEL: &str = "exhigh";

async fn weapi_post(path: &str, payload: &str) -> Option<Value> {
    let c = client(20);
    let body = weapi_body(payload);
    let resp = c
        .post(format!("{}{}", BASE, path))
        .header("User-Agent", UA_CHROME_134)
        .header("Referer", format!("{}/", BASE))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let text = resp.text().await.ok()?;
    serde_json::from_str(&text).ok()
}

pub async fn search_rows(keyword: &str, limit: i64) -> Vec<Song> {
    let mut rows: Vec<Song> = Vec::new();
    let payload = format!(
        "{{\"s\":{},\"type\":\"1\",\"limit\":\"{}\",\"offset\":\"0\"}}",
        serde_json::to_string(keyword).unwrap_or_else(|_| "\"\"".into()),
        limit
    );
    let root = match weapi_post(SEARCH_PATH, &payload).await {
        Some(v) => v,
        None => return rows,
    };
    if json_i64(&root, "code") != 200 {
        return rows;
    }
    let songs = match root
        .get("result")
        .and_then(|r| r.get("songs"))
        .and_then(|s| s.as_array())
    {
        Some(a) => a,
        None => return rows,
    };
    let mut ids: Vec<String> = Vec::new();
    for d in songs {
        if !d.is_object() {
            continue;
        }
        let sid = json_i64(d, "id").to_string();
        if sid == "0" || sid.is_empty() {
            continue;
        }
        let ars = d
            .get("artists")
            .and_then(|v| v.as_array())
            .or_else(|| d.get("ar").and_then(|v| v.as_array()));
        let mut artist = String::new();
        if let Some(ars) = ars {
            for a in ars {
                if !artist.is_empty() {
                    artist.push('/');
                }
                artist.push_str(&json_str(a, "name"));
            }
        }
        let album = d
            .get("album")
            .filter(|v| v.is_object())
            .or_else(|| d.get("al").filter(|v| v.is_object()))
            .map(|al| json_str(al, "name"))
            .unwrap_or_default();
        let mut ms = json_i64(d, "duration");
        if ms == 0 {
            ms = json_i64(d, "dt");
        }
        rows.push(Song {
            id: sid.clone(),
            name: json_str(d, "name"),
            artist,
            album,
            duration: (ms / 1000).to_string(),
            ext: String::new(),
            sizetext: String::new(),
            bytes: 0,
            src: "netease".into(),
            url: String::new(),
        });
        ids.push(sid);
    }
    if rows.is_empty() {
        return rows;
    }
    let sizes = batch_sizes(&ids).await;
    for row in rows.iter_mut() {
        if let Some(&sz) = sizes.get(&row.id) {
            if sz > 0 {
                row.ext = "mp3".into();
                row.sizetext = fmtsize(sz);
                row.bytes = sz;
            }
        }
    }
    rows
}

async fn batch_sizes(ids: &[String]) -> std::collections::HashMap<String, i64> {
    let mut out = std::collections::HashMap::new();
    let payload = format!(
        "{{\"ids\":\"[{}]\",\"level\":\"{}\",\"encodeType\":\"mp3\"}}",
        ids.join(","),
        LEVEL
    );
    let root = match weapi_post(URL_PATH, &payload).await {
        Some(v) => v,
        None => return out,
    };
    let data = match root.get("data").and_then(|d| d.as_array()) {
        Some(a) => a,
        None => return out,
    };
    for d in data {
        let sid = json_i64(d, "id").to_string();
        let sz = json_i64(d, "size");
        if sid != "0" && sz > 0 {
            out.insert(sid, sz);
        }
    }
    out
}

pub async fn get_direct_url(songid: &str) -> String {
    let payload = format!(
        "{{\"ids\":\"[{}]\",\"level\":\"{}\",\"encodeType\":\"mp3\"}}",
        songid, LEVEL
    );
    let root = match weapi_post(URL_PATH, &payload).await {
        Some(v) => v,
        None => return String::new(),
    };
    let data = match root.get("data").and_then(|d| d.as_array()) {
        Some(a) => a,
        None => return String::new(),
    };
    for d in data {
        if json_i64(d, "id").to_string() == songid {
            return json_str(d, "url");
        }
    }
    String::new()
}
