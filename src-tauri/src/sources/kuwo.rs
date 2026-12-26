//! 酷我音乐核心（搜索 / 取直链），对应 kuwo_core.leno。

use crate::crypto::kuwo_des;
use crate::http::{client, json_i64, json_str, UA_CHROME_148};
use crate::model::Song;
use crate::util::{fmtsize, normalize_size, parse_cell_size};
use base64::Engine;
use serde_json::Value;

const SEARCH_BASE: &str = "https://www.kuwo.cn/search/searchMusicBykeyWord?";
const OFFICIAL_UA: &str = "okhttp/3.10.0";
const SIGNED_URL: &str = "http://nmobi.kuwo.cn/mobi.s?f=web&type=convert_url_with_sign";
const LEGACY_URL: &str = "http://mobi.kuwo.cn/mobi.s?f=kuwo&q=";

pub fn is_trial_preview_size(sz: i64) -> bool {
    sz == 252992 || sz == 208879
}

fn field_of(text: &str, key: &str) -> String {
    let needle = format!("{}:", key);
    let pos = match text.find(&needle) {
        Some(p) => p,
        None => return String::new(),
    };
    let start = pos + needle.len();
    let rest = &text[start..];
    let mut end = rest.len();
    if let Some(c) = rest.find(',') {
        end = end.min(c);
    }
    if let Some(s) = rest.find(';') {
        end = end.min(s);
    }
    rest[..end].trim().to_string()
}

fn best_field(minfo: &str, key: &str) -> String {
    let mut best: i64 = -1;
    let mut best_value = String::new();
    for level in minfo.split(';') {
        let size = parse_cell_size(&field_of(level, "size"));
        if size > best {
            best = size;
            best_value = field_of(level, key);
        }
    }
    best_value
}

fn best_size_bytes(minfo: &str) -> i64 {
    let mut best: i64 = -1;
    for level in minfo.split(';') {
        let size = parse_cell_size(&field_of(level, "size"));
        if size > best {
            best = size;
        }
    }
    if best < 0 {
        0
    } else {
        best
    }
}

pub async fn search(keyword: &str, limit: i64) -> Vec<Song> {
    let url = format!(
        "{}{}",
        SEARCH_BASE,
        crate::util::form_encode(&[
            ("vipver", "1"),
            ("client", "kt"),
            ("ft", "music"),
            ("cluster", "0"),
            ("strategy", "2012"),
            ("encoding", "utf8"),
            ("rformat", "json"),
            ("mobi", "1"),
            ("issubtitle", "1"),
            ("show_copyright_off", "1"),
            ("pn", "0"),
            ("rn", &limit.to_string()),
            ("all", keyword),
        ])
    );
    let c = client(20);
    let resp = match c.get(&url).header("User-Agent", UA_CHROME_148).send().await {
        Ok(r) if r.status().is_success() => r,
        _ => return Vec::new(),
    };
    let body = resp.text().await.unwrap_or_default();
    parse_songs(&body)
}

pub fn parse_songs(body: &str) -> Vec<Song> {
    let mut out = Vec::new();
    let root: Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => return out,
    };
    let items = match root.get("abslist").and_then(|v| v.as_array()) {
        Some(a) => a,
        None => return out,
    };
    for d in items {
        if !d.is_object() {
            continue;
        }
        let id = json_str(d, "MUSICRID").replace("MUSIC_", "");
        if id.is_empty() {
            continue;
        }
        let minfo = json_str(d, "MINFO");
        let ext = best_field(&minfo, "format").to_lowercase();
        let size_text = normalize_size(&best_field(&minfo, "size"));
        let size_bytes = best_size_bytes(&minfo);
        out.push(Song {
            id,
            name: json_str(d, "SONGNAME"),
            artist: json_str(d, "ARTIST"),
            album: json_str(d, "ALBUM"),
            duration: json_i64(d, "DURATION").to_string(),
            ext,
            sizetext: size_text,
            bytes: size_bytes,
            src: "kuwo".into(),
            url: String::new(),
        });
    }
    out
}

fn signed_br(fmt: &str) -> &'static str {
    match fmt {
        "flac" | "2000kflac" => "2000kflac",
        "mp3128" | "128kmp3" => "128kmp3",
        _ => "320kmp3",
    }
}

async fn signed_url(songid: &str, fmt: &str) -> String {
    let sources = [
        "kwplayerhd_ar_4.3.0.8_tianbao_T1A_qirui.apk",
        "kwplayercar_ar_6.0.0.9_B_jiakong_vh.apk",
        "kwplayercar_ar_6.0.1.0_apk_keluze.apk",
        "kwplayer_ar_4.4.2.7_B_nuoweida_vh.apk",
    ];
    let br = signed_br(fmt);
    let c = client(15);
    for ch in sources {
        let u = format!("{}&br={}&rid={}&source={}&user=0", SIGNED_URL, br, songid, ch);
        let resp = match c.get(&u).header("User-Agent", UA_CHROME_148).send().await {
            Ok(r) if r.status().is_success() => r,
            _ => continue,
        };
        let body = resp.text().await.unwrap_or_default();
        let root: Value = match serde_json::from_str(&body) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if json_i64(&root, "code") != 200 {
            continue;
        }
        let d = match root.get("data") {
            Some(v) if v.is_object() => v,
            _ => continue,
        };
        let link = json_str(d, "url");
        if !link.starts_with("http") {
            continue;
        }
        if json_i64(d, "bitrate") <= 1 {
            continue;
        }
        return link;
    }
    String::new()
}

fn extract_url_from_mobi(body: &str) -> String {
    for rawline in body.lines() {
        let line = rawline.trim();
        if !line.starts_with("url=") {
            continue;
        }
        let link = line[4..].trim();
        let mut cut = link.len();
        if let Some(d) = link.find('$') {
            cut = cut.min(d);
        }
        if let Some(s) = link.find(' ') {
            cut = cut.min(s);
        }
        let candidate = link[..cut].trim();
        if candidate.starts_with("http") {
            return candidate.to_string();
        }
    }
    String::new()
}

async fn legacy_url(songid: &str, fmt: &str) -> String {
    let query = format!(
        "user=0&corp=kuwo&source=kwplayer_ar_5.1.0.0_B_jiakong_vh.apk&p2p=1&type=convert_url2&sig=0&format={}&rid={}",
        fmt, songid
    );
    let encrypted = kuwo_des::encrypt_query(&query);
    // query 里的 '+' 需要按 URL 编码处理（LenoWeb 的拼接会把 '+' 原样发出去，服务端按 %2B 解码更稳）
    let enc = encrypted.replace('+', "%2B");
    let c = client(20);
    match c
        .get(format!("{}{}", LEGACY_URL, enc))
        .header("User-Agent", OFFICIAL_UA)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => {
            let body = r.text().await.unwrap_or_default();
            extract_url_from_mobi(&body)
        }
        _ => String::new(),
    }
}

async fn official_url(songid: &str, fmt: &str) -> String {
    let link = signed_url(songid, fmt).await;
    if !link.is_empty() {
        return link;
    }
    legacy_url(songid, fmt).await
}

async fn thirdparty_url(songid: &str) -> String {
    let apis = [
        format!("http://music.nxinxz.com/kw.php?id={}&level=lossless&type=json", songid),
        format!("https://musicapi.haitangw.net/music/kw.php?id={}&level=lossless&type=json", songid),
    ];
    let c = client(20);
    for api in apis {
        let resp = match c
            .get(&api)
            .header("User-Agent", UA_CHROME_148)
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            _ => continue,
        };
        let body = resp.text().await.unwrap_or_default();
        let payload: Value = match serde_json::from_str(&body) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let link = payload
            .get("data")
            .map(|d| json_str(d, "url"))
            .unwrap_or_default();
        if link.starts_with("http") {
            return link;
        }
    }
    String::new()
}

pub async fn get_direct_url(songid: &str) -> String {
    let link = official_url(songid, "flac").await;
    if !link.is_empty() {
        return link;
    }
    let link = official_url(songid, "mp3").await;
    if !link.is_empty() {
        return link;
    }
    thirdparty_url(songid).await
}

/// 便于其它模块复用（未使用的 base64 编码引用占位）
#[allow(dead_code)]
fn _b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

#[allow(dead_code)]
pub fn fmt_size(n: i64) -> String {
    fmtsize(n)
}
