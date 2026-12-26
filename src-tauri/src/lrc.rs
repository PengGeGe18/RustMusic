//! 歌词解析（对应 player.leno / parsing.leno 的 LRC 逐行逐字解析与校验）。
//! 播放时的逐字计算在 TS 端（src/lyric.ts）；这里保留同口径的 Rust 实现与单测。
#![allow(dead_code)]

use serde::Serialize;

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lyric {
    pub secs: Vec<f64>,
    pub texts: Vec<String>,
    pub wt_line: Vec<i64>,
    pub wt_sec: Vec<f64>,
    pub wt_end: Vec<f64>,
    pub untimed: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct WordScale {
    pub a: i64,
    pub b: i64,
}

impl Default for WordScale {
    fn default() -> Self {
        Self { a: 1, b: 1 }
    }
}

/// 严格时间标签：mm:ss[.xxx]
pub fn parse_secs(tag: &str) -> Option<f64> {
    let cps: Vec<char> = tag.chars().collect();
    let mut i = 0;
    let mut mm: i64 = 0;
    let mut d = 0;
    while i < cps.len() && cps[i].is_ascii_digit() {
        mm = mm * 10 + (cps[i] as i64 - 48);
        i += 1;
        d += 1;
    }
    if d == 0 {
        return None;
    }
    if i >= cps.len() || cps[i] != ':' {
        return None;
    }
    i += 1;
    let mut ss: i64 = 0;
    d = 0;
    while i < cps.len() && cps[i].is_ascii_digit() {
        ss = ss * 10 + (cps[i] as i64 - 48);
        i += 1;
        d += 1;
    }
    if d == 0 {
        return None;
    }
    let mut frac = 0.0;
    if i < cps.len() && cps[i] == '.' {
        i += 1;
        let mut cs: i64 = 0;
        let mut n = 0;
        while i < cps.len() && cps[i].is_ascii_digit() {
            cs = cs * 10 + (cps[i] as i64 - 48);
            i += 1;
            n += 1;
        }
        let mut sc = 1.0;
        for _ in 0..n {
            sc *= 10.0;
        }
        if n > 0 {
            frac = cs as f64 / sc;
        }
    }
    if i != cps.len() {
        return None;
    }
    Some((mm * 60 + ss) as f64 + frac)
}

pub fn parse_kuwo_scale(raw: &str) -> WordScale {
    let mut w = WordScale::default();
    if raw.is_empty() || !raw.contains("[kuwo:") {
        return w;
    }
    for line in raw.split('\n') {
        let s = line.trim();
        if !s.starts_with("[kuwo:") {
            continue;
        }
        let cps: Vec<char> = s.chars().collect();
        if let Some(e) = cps.iter().position(|&c| c == ']') {
            if e > 6 {
                let num: String = cps[6..e].iter().collect();
                let num = num.trim();
                let mut v: i64 = 0;
                let mut ok = !num.is_empty();
                for c in num.chars() {
                    if !('0'..='7').contains(&c) {
                        ok = false;
                        break;
                    }
                    v = v * 8 + (c as i64 - 48);
                }
                if ok && v > 0 {
                    let mut a = v / 10;
                    let mut b = v % 10;
                    if a == 0 || b == 0 {
                        a = 1;
                        b = 1;
                    }
                    w.a = a;
                    w.b = b;
                }
            }
        }
        break;
    }
    w
}

pub fn parse_word_span(tag: &str, sc: WordScale) -> Option<(f64, f64)> {
    if tag.is_empty() {
        return None;
    }
    let parts: Vec<&str> = tag.split(',').collect();
    if parts.len() < 2 {
        return None;
    }
    let xa = parts[0].trim();
    if let Some(t) = parse_secs(xa) {
        return Some((t, 0.0));
    }
    let xc: Vec<char> = xa.chars().collect();
    let mut q = 0;
    let mut xok = !xc.is_empty();
    if xok && xc[0] == '-' {
        q = 1;
    }
    if q >= xc.len() {
        xok = false;
    }
    while xok && q < xc.len() {
        if !xc[q].is_ascii_digit() {
            xok = false;
        }
        q += 1;
    }
    if !xok {
        return None;
    }
    let x: i64 = xa.parse().unwrap_or(0);
    let y: i64 = parts[1].trim().parse().unwrap_or(0);
    let sa = if sc.a > 0 { sc.a } else { 1 };
    let sb = if sc.b > 0 { sc.b } else { 1 };
    let start = ((x + y).abs() as f64) / (sa * 2) as f64 / 1000.0;
    let dur = ((x - y).abs() as f64) / (sb * 2) as f64 / 1000.0;
    Some((start, dur))
}

fn lrc_add_line(line: &str, out: &mut Lyric, sc: WordScale) {
    if line.trim().is_empty() {
        return;
    }
    let cps: Vec<char> = line.chars().collect();
    let mut ts: Vec<f64> = Vec::new();
    let mut i = 0usize;
    while i < cps.len() && cps[i] == '[' {
        let mut j = i + 1;
        while j < cps.len() && cps[j] != ']' {
            j += 1;
        }
        if j >= cps.len() {
            return;
        }
        let inner: String = cps[i + 1..j].iter().collect();
        match parse_secs(&inner) {
            Some(v) => ts.push(v),
            None => return,
        }
        i = j + 1;
    }
    if ts.is_empty() {
        return;
    }
    let mut text = String::new();
    let mut wsec: Vec<f64> = Vec::new();
    let mut wend: Vec<f64> = Vec::new();
    let mut last_w: f64 = -1.0;
    let mut last_w_end: f64 = -1.0;
    let mut zero_lead = false;
    let mut seen = 0;
    while i < cps.len() {
        if cps[i] == '<' {
            let mut j = i + 1;
            while j < cps.len() && cps[j] != '>' {
                j += 1;
            }
            if j >= cps.len() {
                text.push('<');
                i += 1;
            } else {
                let tag: String = cps[i + 1..j].iter().collect();
                let tag = tag.trim().to_string();
                if seen == 0 {
                    let first = tag.split(',').next().unwrap_or("").trim();
                    if first == "0" {
                        zero_lead = true;
                    }
                }
                if let Some((start, dur)) = parse_word_span(&tag, sc) {
                    last_w = start;
                    last_w_end = start + dur;
                }
                seen += 1;
                i = j + 1;
            }
        } else {
            text.push(cps[i]);
            if last_w >= 0.0 {
                wsec.push(last_w);
                wend.push(last_w_end);
            }
            i += 1;
        }
    }
    let text = text.trim().to_string();
    if text.is_empty() {
        return;
    }
    if zero_lead && !out.secs.is_empty() {
        let last = out.texts.len() - 1;
        out.texts[last] = format!("{} {}", out.texts[last], text);
        return;
    }
    for t2 in ts {
        out.secs.push(t2);
        out.texts.push(text.clone());
        let li = out.secs.len() as i64 - 1;
        for k in 0..wsec.len() {
            out.wt_line.push(li);
            out.wt_sec.push(wsec[k]);
            out.wt_end.push(wend[k]);
        }
    }
}

fn lrc_sort(out: &mut Lyric) {
    let n = out.secs.len();
    if n <= 1 {
        return;
    }
    let mut ord: Vec<usize> = (0..n).collect();
    ord.sort_by(|&a, &b| {
        out.secs[a]
            .partial_cmp(&out.secs[b])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let ns: Vec<f64> = ord.iter().map(|&i| out.secs[i]).collect();
    let nt: Vec<String> = ord.iter().map(|&i| out.texts[i].clone()).collect();
    let mut remap = vec![0usize; n];
    for (newi, &oldi) in ord.iter().enumerate() {
        remap[oldi] = newi;
    }
    let mut nwl = Vec::new();
    let mut nws = Vec::new();
    let mut nwe = Vec::new();
    for i in 0..n {
        for k in 0..out.wt_line.len() {
            let old = out.wt_line[k] as usize;
            if old < n && remap[old] == i {
                nwl.push(i as i64);
                nws.push(out.wt_sec[k]);
                nwe.push(out.wt_end[k]);
            }
        }
    }
    out.secs = ns;
    out.texts = nt;
    out.wt_line = nwl;
    out.wt_sec = nws;
    out.wt_end = nwe;
}

fn lrc_fix_words(out: &mut Lyric) {
    let n = out.secs.len();
    if n == 0 || out.wt_line.is_empty() {
        return;
    }
    let mut nl: Vec<i64> = Vec::new();
    let mut ns: Vec<f64> = Vec::new();
    let mut ne: Vec<f64> = Vec::new();
    for i in 0..n {
        let mut raw: Vec<f64> = Vec::new();
        let mut rawe: Vec<f64> = Vec::new();
        for k in 0..out.wt_line.len() {
            if out.wt_line[k] == i as i64 {
                raw.push(out.wt_sec[k]);
                rawe.push(out.wt_end[k]);
            }
        }
        if raw.is_empty() {
            continue;
        }
        let lt = out.secs[i];
        let mut nt = lt + 30.0;
        for jj in (i + 1)..n {
            let hasw = out.wt_line.iter().any(|&l| l == jj as i64);
            if hasw {
                nt = out.secs[jj];
                break;
            }
        }
        let mut dur = nt - lt;
        if dur < 0.3 {
            dur = 0.3;
        }
        let mut mx = -1.0;
        for v in raw.iter_mut() {
            if *v < mx {
                *v = mx;
            } else {
                mx = *v;
            }
        }
        let first = raw[0];
        let last = *raw.last().unwrap();
        let lim_first = (dur * 1.3 + 0.8).max(2.0);
        let lim_span = (dur * 1.6 + 1.0).max(1.5);
        let span = last - first;
        let rel = first <= lim_first && span <= lim_span;
        let ab = first >= lt - 1.0 && first <= lt + lim_first && span <= lim_span;
        if ab {
            for m in 0..raw.len() {
                nl.push(i as i64);
                ns.push(raw[m]);
                ne.push(rawe[m]);
            }
        } else if rel {
            for m in 0..raw.len() {
                nl.push(i as i64);
                ns.push(lt + raw[m]);
                ne.push(lt + rawe[m]);
            }
        }
    }
    out.wt_line = nl;
    out.wt_sec = ns;
    out.wt_end = ne;
}

fn lrc_tag_only(cps: &[char]) -> bool {
    let n = cps.len();
    let mut i = 0;
    while i < n && cps[i] == '[' {
        let mut j = i + 1;
        while j < n && cps[j] != ']' {
            j += 1;
        }
        if j >= n {
            return false;
        }
        i = j + 1;
    }
    i >= n
}

fn lrc_plain_lines(s: &str, out: &mut Lyric) {
    for ln in s.split('\n') {
        let t = ln.trim();
        if t.is_empty() {
            continue;
        }
        let cps: Vec<char> = t.chars().collect();
        if lrc_tag_only(&cps) {
            continue;
        }
        out.secs.push(-1.0);
        out.texts.push(t.to_string());
    }
}

pub fn lrc_from_text(raw: &str) -> Lyric {
    let mut out = Lyric::default();
    if raw.is_empty() {
        return out;
    }
    let s = raw.replace("\r\n", "\n").replace('\r', "\n");
    let sc = parse_kuwo_scale(&s);
    for ln in s.split('\n') {
        lrc_add_line(ln, &mut out, sc);
    }
    lrc_sort(&mut out);
    lrc_fix_words(&mut out);
    if out.secs.is_empty() {
        lrc_plain_lines(&s, &mut out);
        if !out.secs.is_empty() {
            out.untimed = true;
        }
    }
    out
}

/// 已唱到第几个字（浮点，亚字素）
pub fn word_sung(ws: &[f64], we: &[f64], p: f64, cnt: f64) -> f64 {
    let n = ws.len();
    if n == 0 {
        return 0.0;
    }
    let mut res: f64 = 0.0;
    for m in 0..n {
        if ws[m] <= p {
            let mut e = if m < we.len() { we[m] } else { -1.0 };
            let nx = if m + 1 < n { ws[m + 1] } else { -1.0 };
            if e <= ws[m] + 0.001 {
                e = nx;
            }
            if e > ws[m] + 0.001 && nx > ws[m] && e > nx {
                e = nx;
            }
            if e <= ws[m] + 0.001 {
                res = (m + 1) as f64;
            } else if p >= e {
                res = (m + 1) as f64;
            } else {
                let mut pr = (p - ws[m]) / (e - ws[m]);
                if pr > 1.0 {
                    pr = 1.0;
                }
                res = m as f64 + pr;
            }
        }
    }
    res.min(cnt)
}

pub fn lrc_index_at(secs: &[f64], sec: f64) -> i64 {
    let mut hit: i64 = -1;
    for (i, &t) in secs.iter().enumerate() {
        if t >= 0.0 {
            if t <= sec {
                hit = i as i64;
            } else {
                return hit;
            }
        }
    }
    hit
}

pub fn is_wide_cp(cp: i64) -> bool {
    if cp < 0 {
        return false;
    }
    (4352..=4447).contains(&cp)
        || (11904..=42191).contains(&cp)
        || (44032..=55203).contains(&cp)
        || (63744..=64255).contains(&cp)
        || (65072..=65135).contains(&cp)
        || (65280..=65376).contains(&cp)
        || (65504..=65510).contains(&cp)
        || cp >= 131072
}

pub fn wrap_units(text: &str, max_units: i64) -> Vec<String> {
    let mut out = Vec::new();
    if text.is_empty() {
        return out;
    }
    let max_units = if max_units < 4 { 4 } else { max_units };
    let mut cur = String::new();
    let mut w: i64 = 0;
    for c in text.chars() {
        let cw: i64 = if is_wide_cp(c as i64) { 2 } else { 1 };
        if w + cw > max_units && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
            w = 0;
        }
        cur.push(c);
        w += cw;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn lyric_stage(pos: f64, cur_t: f64, next_t: f64, has_cur: bool, has_next: bool) -> i32 {
    if !has_cur {
        if cur_t - pos > 1.5 {
            return 1;
        }
        return 0;
    }
    if !has_next {
        return 0;
    }
    if next_t - pos > 6.0 && pos - cur_t > 2.5 {
        2
    } else {
        0
    }
}

pub fn strip_ext(name: &str) -> String {
    match name.rfind('.') {
        Some(i) if i > 0 => name[..i].to_string(),
        _ => name.to_string(),
    }
}

/// "歌名 - 歌手" 拆成 (title, artist)，按最后一个 " - "
pub fn split_title_artist(name: &str) -> (String, String) {
    let base = strip_ext(name);
    match base.rfind(" - ") {
        Some(i) if i > 0 && i + 3 < base.len() => {
            (base[..i].to_string(), base[i + 3..].to_string())
        }
        _ => (base, String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_secs_cases() {
        assert_eq!(parse_secs("00:01.50"), Some(1.5));
        assert_eq!(parse_secs("01:02"), Some(62.0));
        assert_eq!(parse_secs("123:45.678"), Some(7425.678));
        assert_eq!(parse_secs("01:02."), Some(62.0));
        assert_eq!(parse_secs("ti:歌名"), None);
        assert_eq!(parse_secs("00:12.5 "), None);
        assert_eq!(parse_secs("00:12:34"), None);
        assert_eq!(parse_secs("12"), None);
    }

    #[test]
    fn kuwo_scale_and_span() {
        let sc = parse_kuwo_scale("[kuwo:110]\n[00:01.00]x");
        assert_eq!((sc.a, sc.b), (7, 2));
        let def = parse_kuwo_scale("no scale");
        assert_eq!((def.a, def.b), (1, 1));
        // 默认标度：|x+y|/2 ms
        let (s, d) = parse_word_span("100,0", def).unwrap();
        assert!((s - 0.05).abs() < 1e-9);
        assert!((d - 0.05).abs() < 1e-9);
        assert!(parse_word_span("abc,1", def).is_none());
        let (s2, d2) = parse_word_span("00:01.50,0", def).unwrap();
        assert_eq!((s2, d2), (1.5, 0.0));
    }

    #[test]
    fn parse_basic_lrc() {
        let raw = "[ti:歌名]\r\n[00:02.00]第二句\r\n[00:01.00]第一句\r\n[00:01.00]同时间二\r\n";
        let l = lrc_from_text(raw);
        assert!(!l.untimed);
        assert_eq!(l.secs, vec![1.0, 1.0, 2.0]);
        assert_eq!(l.texts, vec!["第一句", "同时间二", "第二句"]);
    }

    #[test]
    fn translation_merge_in_parser() {
        let raw = "[00:01.00]<100,0>原文\n[00:01.00]<0,0>译文\n";
        let l = lrc_from_text(raw);
        assert_eq!(l.texts.len(), 1);
        assert_eq!(l.texts[0], "原文 译文");
    }

    #[test]
    fn word_times_absolute_and_relative() {
        // 行内相对：每字 0.5 秒
        let raw = "[00:03.00]<0,0>一<500,500>二<1000,500>三\n[00:06.00]<1,1>下\n";
        let l = lrc_from_text(raw);
        assert_eq!(l.texts[0], "一二三");
        assert_eq!(l.wt_line.len(), 4);
        assert_eq!(l.wt_line[3], 1);
        assert!((l.wt_sec[0] - 3.0).abs() < 1e-9);
        assert!((l.wt_sec[1] - 3.5).abs() < 1e-9);
        // 纯文本（无时间标签）
        let plain = lrc_from_text("[ti:x]\n第一行\n\n第二行\n[男] 对白\n");
        assert!(plain.untimed);
        assert_eq!(plain.texts, vec!["第一行", "第二行", "[男] 对白"]);
        assert_eq!(plain.secs, vec![-1.0, -1.0, -1.0]);
    }

    #[test]
    fn word_sung_rules() {
        let ws = vec![1.0, 2.0];
        let we = vec![1.5, 2.5];
        assert_eq!(word_sung(&ws, &we, 0.5, 2.0), 0.0);
        assert!((word_sung(&ws, &we, 1.25, 2.0) - 0.5).abs() < 1e-9);
        assert!((word_sung(&ws, &we, 1.75, 2.0) - 1.0).abs() < 1e-9);
        assert!((word_sung(&ws, &we, 2.2, 2.0) - 1.4).abs() < 1e-9);
        assert_eq!(word_sung(&ws, &we, 9.0, 2.0), 2.0);
        // 无结束时按下一字起点插值推进
        let ws2 = vec![1.0, 2.0];
        let we2 = vec![-1.0, -1.0];
        assert!((word_sung(&ws2, &we2, 1.5, 2.0) - 0.5).abs() < 1e-9);
        assert_eq!(word_sung(&ws2, &we2, 2.0, 2.0), 2.0);
    }

    #[test]
    fn index_wrap_stage() {
        let secs = vec![-1.0, -1.0];
        assert_eq!(lrc_index_at(&secs, 5.0), -1);
        let secs2 = vec![1.0, 3.0, 5.0];
        assert_eq!(lrc_index_at(&secs2, 0.5), -1);
        assert_eq!(lrc_index_at(&secs2, 3.5), 1);
        assert_eq!(lrc_index_at(&secs2, 99.0), 2);
        assert_eq!(lyric_stage(0.0, 3.0, 0.0, false, false), 1);
        assert_eq!(lyric_stage(0.0, 1.0, 0.0, false, false), 0);
        assert_eq!(lyric_stage(5.0, 1.0, 12.0, true, true), 2);
        assert_eq!(lyric_stage(2.0, 1.0, 12.0, true, true), 0);
    }

    #[test]
    fn wrap_and_title() {
        assert_eq!(wrap_units("一二三四五", 6), vec!["一二三", "四五"]);
        assert_eq!(wrap_units("abcd", 4), vec!["abcd"]);
        assert_eq!(split_title_artist("夜曲 - 周杰伦.mp3"), ("夜曲".into(), "周杰伦".into()));
        assert_eq!(split_title_artist("A - B - C.mp3"), ("A - B".into(), "C".into()));
        assert_eq!(split_title_artist("随便一首.mp3"), ("随便一首".into(), "".into()));
        assert_eq!(strip_ext("a.b.mp3"), "a.b");
        assert_eq!(strip_ext(".mp3"), ".mp3");
    }
}
