pub mod kugou;
pub mod kuwo;
pub mod netease;
pub mod qq;
pub mod thirdparty;
pub mod yinyueku;

use crate::model::{Song, SourceInfo};
use crate::util::{ext_from_url, fmtsize, has_size, trial_clip};
use futures_util::stream::{self, StreamExt};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const PROBE_THREADS: usize = 12;

pub fn sources() -> Vec<SourceInfo> {
    vec![
        SourceInfo {
            id: "kuwo".into(),
            name: "酷我".into(),
            enabled: true,
            desc: "官方 mobi.s 取链（DES 加密）+ 第三方兜底".into(),
        },
        SourceInfo {
            id: "netease".into(),
            name: "网易云".into(),
            enabled: true,
            desc: "weapi（AES×2 + RSA）；未登录只有 320k mp3，付费曲无直链".into(),
        },
        SourceInfo {
            id: "kugou".into(),
            name: "酷狗".into(),
            enabled: true,
            desc: "移动端搜索 + CDN 取链（免签名）；免费曲能给 flac，付费曲无直链".into(),
        },
        SourceInfo {
            id: "qq".into(),
            name: "QQ音乐".into(),
            enabled: true,
            desc: "官方 musicu.fcg（需设备指纹 QIMEI36）；免费曲能给 flac，付费曲无直链".into(),
        },
        SourceInfo {
            id: "migu".into(),
            name: "咪咕".into(),
            enabled: false,
            desc: "待移植".into(),
        },
        SourceInfo {
            id: "yinyueku".into(),
            name: "音乐库".into(),
            enabled: true,
            desc: "聚合站 api.php（免登录免签名）；代价：列表体积要逐首取直链探出来".into(),
        },
    ]
}

pub fn src_id(song: &Song) -> String {
    if song.src.is_empty() {
        "kuwo".into()
    } else {
        song.src.clone()
    }
}

/// 阶段 A：单个音源的官方搜索
pub async fn search_source(src: &str, keyword: &str, limit: i64) -> Result<Vec<Song>, String> {
    match src {
        "kuwo" => Ok(kuwo::search(keyword, limit).await),
        "netease" => Ok(netease::search_rows(keyword, limit).await),
        "kugou" => Ok(kugou::search_rows(keyword, limit).await),
        "qq" => Ok(qq::search_rows(keyword, limit).await),
        "yinyueku" => Ok(yinyueku::search_rows(keyword, limit).await),
        _ => Ok(Vec::new()),
    }
}

async fn probe_row(row: &mut Song) {
    let src = src_id(row);
    match src.as_str() {
        "netease" => {
            if let Some((link, ext, size)) = thirdparty::resolve("netease", &row.id).await {
                row.ext = ext;
                if size > 0 {
                    row.sizetext = fmtsize(size);
                    row.bytes = size;
                }
                row.url = link;
            }
        }
        "qq" => {
            let mid = qq::parse_id(&row.id).0;
            if let Some((link, ext, size)) = thirdparty::resolve("qq", &mid).await {
                let oldext = row.ext.clone();
                row.ext = ext.clone();
                if size > 0 {
                    row.sizetext = fmtsize(size);
                    row.bytes = size;
                } else if oldext != ext {
                    row.sizetext.clear();
                    row.bytes = 0;
                }
                row.url = link;
            }
        }
        "kugou" => {
            if !row.ext.is_empty() {
                return;
            }
            if let Some((link, ext, size)) = thirdparty::resolve("kugou", &row.id).await {
                row.ext = ext;
                if size > 0 {
                    row.sizetext = fmtsize(size);
                    row.bytes = size;
                }
                row.url = link;
            }
        }
        "yinyueku" => {
            if !row.ext.is_empty() {
                return;
            }
            let link = yinyueku::get_direct_url(&row.id).await;
            if link.is_empty() {
                return;
            }
            let ext = ext_from_url(&link);
            if !ext.is_empty() {
                row.ext = ext;
            }
            let n = thirdparty::remote_len(&link).await;
            if n > 0 {
                row.bytes = n;
                row.sizetext = fmtsize(n);
            }
            row.url = link;
        }
        _ => {}
    }
}

/// 阶段 B：逐首补第三方直链 / 格式 / 体积（并行 + 总时间预算）
pub async fn probe_rows(rows: &mut [Song], budget_ms: u64) {
    if rows.is_empty() {
        return;
    }
    let expired = Arc::new(AtomicBool::new(false));
    let idxs: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| !has_size(r))
        .map(|(i, _)| i)
        .collect();
    if idxs.is_empty() {
        return;
    }
    // 并发探测：每行在副本上作业，完成后回填（预算耗尽时已完成的行照常回填）
    let snaps: Vec<Song> = rows.to_vec();
    let results: Arc<tokio::sync::Mutex<Vec<(usize, Song)>>> =
        Arc::new(tokio::sync::Mutex::new(Vec::new()));
    let expired2 = expired.clone();
    let results2 = results.clone();
    let work = stream::iter(idxs.into_iter().map(move |i| {
        let snap = snaps.clone();
        let results = results2.clone();
        let expired = expired2.clone();
        async move {
            if expired.load(Ordering::Relaxed) {
                return;
            }
            let mut row = snap[i].clone();
            probe_row(&mut row).await;
            results.lock().await.push((i, row));
        }
    }))
    .buffer_unordered(PROBE_THREADS)
    .for_each(|_| async {});
    if budget_ms > 0 {
        if tokio::time::timeout(std::time::Duration::from_millis(budget_ms), work)
            .await
            .is_err()
        {
            expired.store(true, Ordering::Relaxed);
        }
    } else {
        work.await;
    }
    let done = results.lock().await;
    for (i, row) in done.iter() {
        rows[*i] = row.clone();
    }
}

/// 收尾过滤：没有大小 / 试听片段的行不入表
pub fn keep_downloadable(rows: Vec<Song>) -> Vec<Song> {
    rows.into_iter()
        .filter(|r| has_size(r) && !trial_clip(r))
        .collect()
}

/// 按音源取直链（空串 = 拿不到）
pub async fn direct_url(src: &str, songid: &str) -> String {
    match src {
        "netease" => netease::get_direct_url(songid).await,
        "kugou" => kugou::get_direct_url(songid).await,
        "qq" => qq::get_direct_url(songid).await,
        "yinyueku" => yinyueku::get_direct_url(songid).await,
        _ => kuwo::get_direct_url(songid).await,
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    #[tokio::test]
    #[ignore]
    async fn live_debug_raw() {
        let c = crate::http::client(20);
        let kw = "晴天";
        // kuwo http vs https
        for base in ["http://www.kuwo.cn/search/searchMusicBykeyWord", "https://www.kuwo.cn/search/searchMusicBykeyWord"] {
            let url = format!("{}?vipver=1&client=kt&ft=music&cluster=0&strategy=2012&encoding=utf8&rformat=json&mobi=1&issubtitle=1&show_copyright_off=1&pn=0&rn=5&all={}", base, urlencoding::encode(kw));
            match c.get(&url).header("User-Agent", crate::http::UA_CHROME_148).send().await {
                Ok(r) => {
                    let st = r.status().as_u16();
                    let final_url = r.url().to_string();
                    let body = r.text().await.unwrap_or_default();
                    println!("[kuwo {}] status={} final={} head={}", base, st, final_url, &body[..body.len().min(120)]);
                }
                Err(e) => println!("[kuwo {}] err={}", base, e),
            }
        }
        // yinyueku
        let body = crate::util::form_encode(&[("types", "search"), ("count", "5"), ("pages", "1"), ("name", kw)]);
        match c.post("http://yinyueku.cn/api.php").header("Content-Type", "application/x-www-form-urlencoded").body(body).send().await {
            Ok(r) => {
                let st = r.status().as_u16();
                let text = r.text().await.unwrap_or_default();
                println!("[yyk] status={} head={}", st, &text[..text.len().min(160)]);
            }
            Err(e) => println!("[yyk] err={}", e),
        }
        // qq search raw with fallback q36
        let body = format!(
            "{{\"comm\":{{\"ct\":11,\"cv\":13020508,\"v\":13020508,\"QIMEI36\":\"{}\",\"tmeAppID\":\"qqmusic\",\"format\":\"json\",\"inCharset\":\"-utf-8\",\"outCharset\":\"-utf-8\",\"uid\":\"3931641530\"}},\"music.search.SearchCgiService.DoSearchForQQMusicMobile\":{{\"module\":\"music.search.SearchCgiService\",\"method\":\"DoSearchForQQMusicMobile\",\"param\":{{\"searchid\":\"2847293847293847\",\"query\":\"晴天\",\"search_type\":0,\"num_per_page\":5,\"page_num\":1,\"highlight\":1,\"grp\":1}}}}}}",
            crate::crypto::qq::FALLBACK_Q36
        );
        match c.post("https://u.y.qq.com/cgi-bin/musicu.fcg")
            .header("User-Agent", crate::http::UA_CHROME_134)
            .header("Referer", "https://y.qq.com/")
            .header("Origin", "https://y.qq.com")
            .header("Content-Type", "application/json")
            .body(body).send().await {
            Ok(r) => {
                let st = r.status().as_u16();
                let text = r.text().await.unwrap_or_default();
                println!("[qq raw] status={} len={} head={}", st, text.len(), &text[..text.len().min(200)]);
                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                let key = "music.search.SearchCgiService.DoSearchForQQMusicMobile";
                if let Some(items) = v.get(key).and_then(|m| m.get("data")).and_then(|d| d.get("body")).and_then(|b| b.get("item_song")).and_then(|i| i.as_array()) {
                    println!("  item_song len={}", items.len());
                } else {
                    println!("  no item_song, keys={:?}", v.get(key));
                }
            }
            Err(e) => println!("[qq raw] err={}", e),
        }
    }

    #[tokio::test]
    #[ignore]
    async fn live_smoke_all_sources() {
        for src in ["kuwo", "netease", "kugou", "qq", "yinyueku"] {
            let rows = match search_source(src, "晴天", 5).await {
                Ok(r) => r,
                Err(e) => {
                    println!("[{}] search err: {}", src, e);
                    continue;
                }
            };
            println!("[{}] rows={}", src, rows.len());
            for (k, r) in rows.iter().enumerate() {
                println!("  row{}: {} - {} | id={} | ext={} | size={} | url={}", k, r.name, r.artist, r.id, r.ext, r.sizetext, !r.url.is_empty());
            }
            let pick = rows
                .iter()
                .find(|r| !r.ext.is_empty() && has_size(r))
                .or_else(|| rows.first())
                .cloned();
            if let Some(first) = pick {
                let mut probed = vec![first.clone()];
                probe_rows(&mut probed, 15000).await;
                let p = &probed[0];
                println!("  probed: ext={} size={} url={}", p.ext, p.sizetext, if p.url.is_empty() { "<empty>" } else { &p.url[..p.url.len().min(80)] });
                let link = if p.url.is_empty() {
                    direct_url(src, &if src == "qq" { qq::parse_id(&p.id).0 } else { p.id.clone() }).await
                } else {
                    p.url.clone()
                };
                println!("  direct_url: {}", if link.is_empty() { "<empty>" } else { &link[..link.len().min(100)] });
                if !link.is_empty() {
                    let c = crate::http::client(20);
                    match c.get(&link).header("Range", "bytes=0-1023").send().await {
                        Ok(r) => {
                            let st = r.status().as_u16();
                            let len = r.bytes().await.map(|b| b.len()).unwrap_or(0);
                            println!("  range GET status={} bytes={}", st, len);
                        }
                        Err(e) => println!("  range GET err: {}", e),
                    }
                }
            }
        }
    }
}

