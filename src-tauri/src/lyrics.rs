//! 各音源歌词抓取与落盘（对应 kuwo_lyric / netease_lyric / kugou_lyric / qq_lyric / yinyueku_lyric）

use crate::crypto::netease::weapi_body;
use crate::http::{client, json_i64, json_str, UA_CHROME_134, UA_CHROME_148};
use crate::model::Song;
use crate::sources::qq::parse_id as qq_parse_id;
use crate::sources::yinyueku::{parse_id as yyk_parse_id, API as YYK_API};
use base64::Engine;
use encoding_rs::GB18030;
use flate2::read::ZlibDecoder;
use serde_json::Value;
use std::io::Read;

const BOM: &str = "\u{FEFF}";

/// 音频路径 → 同名 .lrc 路径
pub fn lrc_path(audiopath: &str) -> String {
    let chars: Vec<char> = audiopath.chars().collect();
    let mut dot: Option<usize> = None;
    let mut i = chars.len() as i64 - 1;
    while i >= 0 {
        let ch = chars[i as usize];
        if ch == '.' {
            dot = Some(i as usize);
            break;
        }
        if ch == '\\' || ch == '/' {
            break;
        }
        i -= 1;
    }
    match dot {
        None => format!("{}.lrc", audiopath),
        Some(d) => format!("{}.lrc", chars[..d].iter().collect::<String>()),
    }
}

pub fn lrcx_path(target: &str) -> String {
    let n = target.chars().count();
    if target.ends_with(".lrc") && n >= 4 {
        let base: String = target.chars().take(n - 4).collect();
        format!("{}.lrcx", base)
    } else {
        format!("{}.lrcx", target)
    }
}

fn looks_like_lyric(t: &str) -> bool {
    !t.is_empty() && t.contains("[0") && t.contains('<')
}

// ==================== 酷我 ====================

const KUWO_KEY: &[u8] = b"yeelion";
const KUWO_LYRIC_URL: &str = "http://newlyric.kuwo.cn/newlyric.lrc?";
const KUWO_LYRIC_REFERER: &str = "http://www.kuwo.cn/";

fn kuwo_encrypt_params(plain: &str) -> String {
    let mixed: Vec<u8> = plain
        .as_bytes()
        .iter()
        .enumerate()
        .map(|(i, &b)| b ^ KUWO_KEY[i % KUWO_KEY.len()])
        .collect();
    let b64 = base64::engine::general_purpose::STANDARD.encode(&mixed);
    b64.replace('+', "%2B")
}

fn kuwo_param_base(songid: &str) -> String {
    format!(
        "user=12345,web,web,web&requester=localhost&req=1&rid=MUSIC_{}",
        songid
    )
}

fn kuwo_lyric_params(songid: &str) -> String {
    kuwo_encrypt_params(&kuwo_param_base(songid))
}

fn kuwo_lyric_params_lrcx(songid: &str) -> String {
    kuwo_encrypt_params(&format!("{}&lrcx=1", kuwo_param_base(songid)))
}

/// 剥掉 "tp=content...\r\n\r\n" 头并解 zlib，返回原始字节
fn kuwo_unzlib(raw: &[u8]) -> Vec<u8> {
    let n = raw.len();
    if n < 16 {
        return Vec::new();
    }
    if !raw.starts_with(b"tp=content") {
        return Vec::new();
    }
    let find = |needle: &[u8]| -> Option<usize> {
        raw.windows(needle.len()).position(|w| w == needle)
    };
    let (idx, skip) = if let Some(i) = find(b"\r\n\r\n") {
        (i, 4)
    } else if let Some(i) = find(b"\n\n") {
        (i, 2)
    } else {
        return Vec::new();
    };
    let start = idx + skip;
    if start + 2 >= n {
        return Vec::new();
    }
    let zbody = &raw[start..];
    if (zbody[0] & 0x0F) != 8 {
        return Vec::new();
    }
    let mut out = Vec::new();
    match ZlibDecoder::new(zbody).read_to_end(&mut out) {
        Ok(_) => out,
        Err(_) => Vec::new(),
    }
}

fn decode_gb18030(bytes: &[u8]) -> String {
    let (cow, _, _) = GB18030.decode(bytes);
    cow.into_owned()
}

fn kuwo_decode_lyric_body(raw: &[u8]) -> String {
    let unzipped = kuwo_unzlib(raw);
    if unzipped.is_empty() {
        return String::new();
    }
    decode_gb18030(&unzipped)
}

fn kuwo_decode_lrcx_inner(inner: &str) -> String {
    if inner.is_empty() {
        return String::new();
    }
    let bin = match base64::engine::general_purpose::STANDARD.decode(inner.trim()) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    if bin.is_empty() {
        return String::new();
    }
    let out: Vec<u8> = bin
        .iter()
        .enumerate()
        .map(|(i, &b)| b ^ KUWO_KEY[i % KUWO_KEY.len()])
        .collect();
    let txt = decode_gb18030(&out);
    if !looks_like_lyric(&txt) {
        return String::new();
    }
    txt
}

async fn kuwo_fetch_lyric(songid: &str) -> String {
    if songid.is_empty() {
        return String::new();
    }
    let url = format!("{}{}", KUWO_LYRIC_URL, kuwo_lyric_params(songid));
    let c = client(15);
    let resp = match c
        .get(url)
        .header("User-Agent", UA_CHROME_148)
        .header("Referer", KUWO_LYRIC_REFERER)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return String::new(),
    };
    let raw = resp.bytes().await.unwrap_or_default();
    kuwo_decode_lyric_body(&raw)
}

async fn kuwo_fetch_lyric_lrcx(songid: &str) -> String {
    if songid.is_empty() {
        return String::new();
    }
    let url = format!("{}{}", KUWO_LYRIC_URL, kuwo_lyric_params_lrcx(songid));
    let c = client(15);
    let resp = match c
        .get(url)
        .header("User-Agent", UA_CHROME_148)
        .header("Referer", KUWO_LYRIC_REFERER)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return String::new(),
    };
    let raw = resp.bytes().await.unwrap_or_default();
    let inner_bytes = kuwo_unzlib(&raw);
    if inner_bytes.is_empty() {
        return String::new();
    }
    let inner = String::from_utf8_lossy(&inner_bytes).into_owned();
    kuwo_decode_lrcx_inner(&inner)
}

fn is_trans_line(ln: &str) -> bool {
    match ln.find(']') {
        None => false,
        Some(b) => {
            let rest = ln[b + 1..].trim();
            rest.starts_with("<0,0>")
        }
    }
}

fn strip_angle(s: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '>' {
                j += 1;
            }
            i = j + 1;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out.trim().to_string()
}

pub fn filter_lrcx(text: &str, mode: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    if mode != "orig" && mode != "trans" {
        return text.to_string();
    }
    let mut keep: Vec<String> = Vec::new();
    let mut has_trans = false;
    for ln in text.lines() {
        if ln.is_empty() {
            continue;
        }
        let tr = is_trans_line(ln);
        if tr {
            has_trans = true;
        }
        if mode == "orig" && !tr {
            keep.push(ln.to_string());
        } else if mode == "trans" && tr {
            keep.push(strip_angle(ln));
        }
    }
    if mode == "trans" && (!has_trans || keep.is_empty()) {
        return text.to_string();
    }
    let mut out = String::new();
    for k in keep {
        out.push_str(&k);
        out.push_str("\r\n");
    }
    out
}

pub fn strip_tags_text(text: &str) -> String {
    let mut out = String::new();
    for ln in text.lines() {
        if ln.is_empty() {
            continue;
        }
        out.push_str(&strip_angle(ln));
        out.push_str("\r\n");
    }
    out
}

async fn save_kuwo_lyric(songid: &str, targetpath: &str, mode: &str) -> usize {
    let raw = kuwo_fetch_lyric_lrcx(songid).await;
    let wordy = !raw.is_empty();
    let mut text = raw;
    if text.is_empty() {
        text = kuwo_fetch_lyric(songid).await;
    }
    if text.is_empty() {
        return 0;
    }
    let filtered = filter_lrcx(&text, mode);
    let clean = strip_tags_text(&filtered);
    if clean.is_empty() {
        return 0;
    }
    if std::fs::write(targetpath, &clean).is_err() {
        return 0;
    }
    if wordy && mode != "trans" && filtered.contains('<') && filtered != clean {
        let side = lrcx_path(targetpath);
        let _ = std::fs::write(side, &filtered);
    }
    clean.len()
}

// ==================== 网易云 ====================

const NE_BASE: &str = "https://music.163.com";
const NE_LYRIC_PATH: &str = "/weapi/song/lyric?csrf_token=";

fn tag_of(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() && (chars[i] == ' ' || chars[i] == '\t') {
        i += 1;
    }
    if i >= chars.len() || chars[i] != '[' {
        return String::new();
    }
    let mut j = i;
    while j < chars.len() && chars[j] != ']' {
        j += 1;
    }
    if j >= chars.len() {
        return String::new();
    }
    let tag: String = chars[i..=j].iter().collect();
    if tag.contains(':') && tag.chars().count() >= 6 {
        let tc: Vec<char> = tag.chars().collect();
        let mut k = 1;
        while k < tc.len().saturating_sub(1) {
            let c = tc[k];
            if c != ':' && c != '.' && !c.is_ascii_digit() {
                return String::new();
            }
            k += 1;
        }
        return tag;
    }
    String::new()
}

fn after_tag(line: &str, tag: &str) -> String {
    match line.find(tag) {
        Some(pos) => line[pos + tag.len()..].to_string(),
        None => String::new(),
    }
}

pub fn merge_translation(lrc: &str, tlyric: &str) -> String {
    if tlyric.is_empty() {
        return lrc.to_string();
    }
    let mut trans: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for t in tlyric.lines() {
        let tag = tag_of(t);
        if tag.is_empty() {
            continue;
        }
        let text = after_tag(t, &tag);
        if text.is_empty() {
            continue;
        }
        trans.insert(tag, text);
    }
    if trans.is_empty() {
        return lrc.to_string();
    }
    let mut out = String::new();
    for ln in lrc.lines() {
        if ln.is_empty() {
            continue;
        }
        out.push_str(ln);
        out.push_str("\r\n");
        let tag = tag_of(ln);
        if tag.is_empty() {
            continue;
        }
        if let Some(tv) = trans.get(&tag) {
            out.push_str(&tag);
            out.push_str(tv);
            out.push_str("\r\n");
        }
    }
    out
}

fn to_crlf(s: &str) -> String {
    let mut out = String::new();
    for ln in s.lines() {
        if ln.is_empty() {
            continue;
        }
        out.push_str(ln);
        out.push_str("\r\n");
    }
    out
}

pub fn compose_lrc(lrc: &str, tlyric: &str, mode: &str) -> String {
    if lrc.is_empty() {
        return String::new();
    }
    if mode == "orig" {
        return to_crlf(lrc);
    }
    if tlyric.is_empty() {
        return to_crlf(lrc);
    }
    if mode == "trans" {
        return to_crlf(tlyric);
    }
    merge_translation(lrc, tlyric)
}

async fn netease_fetch_lyric(songid: &str, mode: &str) -> String {
    let payload = format!(
        "{{\"id\":\"{}\",\"lv\":\"-1\",\"kv\":\"-1\",\"tv\":\"-1\",\"csrf_token\":\"\"}}",
        songid
    );
    let c = client(20);
    let body = weapi_body(&payload);
    let resp = match c
        .post(format!("{}{}", NE_BASE, NE_LYRIC_PATH))
        .header("User-Agent", UA_CHROME_134)
        .header("Referer", format!("{}/", NE_BASE))
        .header("Content-Type", "application/x-www-form-urlencoded")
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
    if json_i64(&root, "code") != 200 {
        return String::new();
    }
    let lrc = root
        .get("lrc")
        .map(|l| json_str(l, "lyric"))
        .unwrap_or_default();
    let tly = root
        .get("tlyric")
        .map(|t| json_str(t, "lyric"))
        .unwrap_or_default();
    if lrc.is_empty() {
        return String::new();
    }
    let lrc = lrc.replace("\r\n", "\n");
    let tly2 = tly.replace("\r\n", "\n");
    format!("{}{}", BOM, compose_lrc(&lrc, &tly2, mode))
}

async fn save_netease_lyric(songid: &str, targetpath: &str, mode: &str) -> usize {
    let text = netease_fetch_lyric(songid, mode).await;
    if text.is_empty() {
        return 0;
    }
    if std::fs::write(targetpath, &text).is_err() {
        return 0;
    }
    text.len()
}

// ==================== QQ ====================

const QQ_LYRIC: &str = "https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg";
const QQ_LYRIC_REFERER: &str = "https://y.qq.com/portal/player.html";

fn qq_songmid(songid: &str) -> String {
    qq_parse_id(songid).0
}

async fn qq_fetch_lyric(songid: &str) -> String {
    let mid = qq_songmid(songid);
    if mid.is_empty() {
        return String::new();
    }
    let url = format!(
        "{}?songmid={}&format=json&g_tk=5381&loginUin=0&hostUin=0&inCharset=utf8&outCharset=utf-8&notice=0&platform=yqq&needNewCode=0",
        QQ_LYRIC, mid
    );
    let c = client(20);
    let resp = match c
        .get(url)
        .header("User-Agent", UA_CHROME_134)
        .header("Referer", QQ_LYRIC_REFERER)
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
    if json_i64(&root, "retcode") != 0 {
        return String::new();
    }
    let b64 = json_str(&root, "lyric");
    if b64.is_empty() {
        return String::new();
    }
    let raw = match base64::engine::general_purpose::STANDARD.decode(b64.as_bytes()) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    let mut lrc = String::from_utf8_lossy(&raw).into_owned();
    lrc = lrc.replace("\r\n", "\n");
    if lrc.is_empty() {
        return String::new();
    }
    if lrc.starts_with(BOM) {
        lrc
    } else {
        format!("{}{}", BOM, lrc)
    }
}

async fn save_qq_lyric(songid: &str, targetpath: &str) -> usize {
    let text = qq_fetch_lyric(songid).await;
    if text.is_empty() {
        return 0;
    }
    if std::fs::write(targetpath, &text).is_err() {
        return 0;
    }
    text.len()
}

// ==================== 酷狗 ====================

const KG_KRCS_API: &str = "https://krcs.kugou.com/search?";
const KG_LYRICS_API: &str = "https://lyrics.kugou.com/download?";

async fn kugou_fetch_lyric(hash: &str, name: &str, artist: &str, duration: &str) -> String {
    if hash.is_empty() {
        return String::new();
    }
    let c = client(20);
    let q = crate::util::form_encode(&[
        ("ver", "1"),
        ("man", "yes"),
        ("client", "mobi"),
        ("keyword", &format!("{} - {}", name, artist)),
        ("duration", duration),
        ("hash", hash),
    ]);
    let r1 = match c
        .get(format!("{}{}", KG_KRCS_API, q))
        .header("User-Agent", UA_CHROME_134)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return String::new(),
    };
    let body1 = r1.text().await.unwrap_or_default();
    let j1: Value = match serde_json::from_str(&body1) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    let cands = match j1.get("candidates").and_then(|v| v.as_array()) {
        Some(a) => a,
        None => return String::new(),
    };
    let first = match cands.first() {
        Some(c) if c.is_object() => c,
        _ => return String::new(),
    };
    let lid = json_i64(first, "id").to_string();
    let akey = json_str(first, "accesskey");
    if lid.is_empty() || lid == "0" || akey.is_empty() {
        return String::new();
    }
    let url = format!(
        "{}ver=1&client=pc&id={}&accesskey={}&fmt=lrc&charset=utf8",
        KG_LYRICS_API, lid, akey
    );
    let r2 = match c
        .get(url)
        .header("User-Agent", UA_CHROME_134)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return String::new(),
    };
    let body2 = r2.text().await.unwrap_or_default();
    let j2: Value = match serde_json::from_str(&body2) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    if json_i64(&j2, "status") != 200 {
        return String::new();
    }
    let b64 = json_str(&j2, "content");
    if b64.is_empty() {
        return String::new();
    }
    let raw = match base64::engine::general_purpose::STANDARD.decode(b64.as_bytes()) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    let lrc = String::from_utf8_lossy(&raw).into_owned();
    if lrc.chars().count() > 16 {
        lrc
    } else {
        String::new()
    }
}

async fn save_kugou_lyric(song: &Song, targetpath: &str) -> usize {
    let text = kugou_fetch_lyric(&song.id, &song.name, &song.artist, &song.duration).await;
    if text.is_empty() {
        return 0;
    }
    if std::fs::write(targetpath, &text).is_err() {
        return 0;
    }
    text.len()
}

// ==================== 音乐库 ====================

async fn yyk_fetch_lyric(songid: &str) -> String {
    let parts = yyk_parse_id(songid);
    let usrc = parts[0].clone();
    let sid = parts[1].clone();
    let sign = parts[2].clone();
    let mut lyricid = parts[3].clone();
    if lyricid.is_empty() {
        lyricid = sid.clone();
    }
    if usrc.is_empty() || lyricid.is_empty() {
        return String::new();
    }
    let body = crate::util::form_encode(&[
        ("types", "lyric"),
        ("id", &lyricid),
        ("source", &usrc),
        ("song", &sid),
        ("sign", &sign),
    ]);
    let c = client(20);
    let resp = match c
        .post(YYK_API)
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
    let root: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    let lrc = json_str(&root, "lyric");
    let tly = json_str(&root, "tlyric");
    if lrc.is_empty() {
        return String::new();
    }
    let lrc = lrc.replace("\r\n", "\n");
    format!(
        "{}{}",
        BOM,
        merge_translation(&lrc, &tly.replace("\r\n", "\n"))
    )
}

async fn save_yyk_lyric(songid: &str, targetpath: &str) -> usize {
    let text = yyk_fetch_lyric(songid).await;
    if text.is_empty() {
        return 0;
    }
    if std::fs::write(targetpath, &text).is_err() {
        return 0;
    }
    text.len()
}

// ==================== 对外入口 ====================

/// 取歌词并写到 targetpath，返回写入字节数（0 = 没有/失败）
pub async fn save_lyric(song: &Song, targetpath: &str, mode: &str) -> usize {
    let src = if song.src.is_empty() { "kuwo" } else { song.src.as_str() };
    match src {
        "kugou" => save_kugou_lyric(song, targetpath).await,
        "netease" => save_netease_lyric(&song.id, targetpath, mode).await,
        "qq" => save_qq_lyric(&song.id, targetpath).await,
        "yinyueku" => save_yyk_lyric(&song.id, targetpath).await,
        _ => save_kuwo_lyric(&song.id, targetpath, mode).await,
    }
}

/// 读歌词文本给播放器展示（.lrcx 优先，其次 .lrc）
pub fn load_lyric_text(audiopath: &str) -> String {
    let side = lrcx_path(&lrc_path(audiopath));
    if let Ok(t) = std::fs::read_to_string(&side) {
        if !t.trim().is_empty() {
            return t;
        }
    }
    let lrc = lrc_path(audiopath);
    std::fs::read_to_string(lrc).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_path_rules() {
        assert_eq!(lrc_path("/a/b/晴天 - 周杰伦.flac"), "/a/b/晴天 - 周杰伦.lrc");
        assert_eq!(lrc_path("C:\\music\\a.mp3"), "C:\\music\\a.lrc");
        assert_eq!(lrc_path("/a/b/noext"), "/a/b/noext.lrc");
        assert_eq!(lrcx_path("/a/b/x.lrc"), "/a/b/x.lrcx");
    }

    #[test]
    fn merge_translation_basic() {
        let lrc = "[00:01.00]Hello\n[00:02.00]World\n";
        let tly = "[00:01.00]你好\n[00:02.00]世界\n";
        let out = merge_translation(lrc, tly);
        assert_eq!(out, "[00:01.00]Hello\r\n[00:01.00]你好\r\n[00:02.00]World\r\n[00:02.00]世界\r\n");
    }

    #[test]
    fn filter_modes() {
        let text = "[00:01.00]<1,2>原文\n[00:01.00]<0,0>译文\n[00:02.00]<3,4>二";
        let orig = filter_lrcx(text, "orig");
        assert!(orig.contains("原文") && !orig.contains("译文"));
        let trans = filter_lrcx(text, "trans");
        assert!(trans.contains("[00:01.00]译文") && !trans.contains("原文"));
        let both = filter_lrcx(text, "both");
        assert_eq!(both, text);
        let clean = strip_tags_text(text);
        assert!(clean.contains("[00:01.00]原文") && !clean.contains('<'));
    }

    #[test]
    fn kuwo_zip_roundtrip() {
        use flate2::write::ZlibEncoder;
        use flate2::Compression;
        use std::io::Write;
        let lrc = "[00:01.00]测试";
        let gb = GB18030.encode(lrc).0;
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&gb).unwrap();
        let compressed = enc.finish().unwrap();
        let mut raw = b"tp=content\r\npath=x\r\n\r\n".to_vec();
        raw.extend_from_slice(&compressed);
        assert_eq!(kuwo_decode_lyric_body(&raw), lrc);
        assert_eq!(kuwo_decode_lyric_body(b"TP=DENY REQUEST"), "");
    }
}
