use crate::model::Song;

const FILE_SAFE_CHARS: &[char] = &['\\', '/', ':', '*', '?', '"', '<', '>', '|'];

/// 文件名消毒：非法字符换成下划线并 trim（与 kuwo_core.sanitizefilename 同口径）
pub fn sanitize_filename(raw: &str) -> String {
    let mut out: String = raw
        .chars()
        .map(|c| if FILE_SAFE_CHARS.contains(&c) { '_' } else { c })
        .collect();
    out = out.trim().to_string();
    out
}

/// 秒 → "m:ss"（<=0 → "-:-"）；前端同等实现在 api.fmtDuration
#[allow(dead_code)]
pub fn format_duration(secs: i64) -> String {
    if secs <= 0 {
        return "-:-".into();
    }
    format!("{}:{:02}", secs / 60, secs % 60)
}

#[allow(dead_code)]
fn pad2(v: i64) -> String {
    if v < 0 {
        format!("-{:02}", -v)
    } else {
        format!("{:02}", v)
    }
}

/// 字节数 → "10.32 MB"（整数运算，截断到 0.01，与 songrow.fmtsize 一致）
pub fn fmtsize(nbytes: i64) -> String {
    if nbytes <= 0 {
        return String::new();
    }
    if nbytes >= 1_073_741_824 {
        fixed2(nbytes, 1_073_741_824, " GB")
    } else if nbytes >= 1_048_576 {
        fixed2(nbytes, 1_048_576, " MB")
    } else {
        format!("{} KB", nbytes / 1024)
    }
}

fn fixed2(nbytes: i64, unit: i64, suffix: &str) -> String {
    let hundredths = nbytes * 100 / unit;
    format!("{}.{}{}", hundredths / 100, pad2(hundredths % 100), suffix)
}

/// 从直链后缀取真实扩展名
pub fn ext_from_url(link: &str) -> String {
    let low = link.to_lowercase();
    let low = match low.find('?') {
        Some(q) => low[..q].to_string(),
        None => low,
    };
    for ext in ["flac", "mp3", "m4a", "ogg", "wav", "ape"] {
        if low.ends_with(&format!(".{}", ext)) {
            return ext.to_string();
        }
    }
    String::new()
}

/// 酷我 MINFO 的尺寸串（"43.64Mb" / "999.06Kb" / "zpMb"）→ 字节数；认不出 ⇒ -1
pub fn parse_cell_size(raw: &str) -> i64 {
    let s = raw.trim().to_lowercase();
    if s.is_empty() {
        return -1;
    }
    let (num, factor): (&str, f64) = if let Some(v) = s.strip_suffix("kb") {
        (v, 1024.0)
    } else if let Some(v) = s.strip_suffix("mb") {
        (v, 1_048_576.0)
    } else if let Some(v) = s.strip_suffix("gb") {
        (v, 1_073_741_824.0)
    } else if let Some(v) = s.strip_suffix('b') {
        (v, 1.0)
    } else {
        return -1;
    };
    let num = num.trim();
    if num.is_empty() {
        return -1;
    }
    let mut dots = 0;
    for b in num.bytes() {
        if b == b'.' {
            dots += 1;
            if dots > 1 {
                return -1;
            }
        } else if !b.is_ascii_digit() {
            return -1;
        }
    }
    match num.parse::<f64>() {
        Ok(v) => (v * factor) as i64,
        Err(_) => -1,
    }
}

/// "7.73Mb" → "7.73 MB"
pub fn normalize_size(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return String::new();
    }
    let low = s.to_lowercase();
    for unit in ["kb", "mb", "gb"] {
        if low.ends_with(unit) {
            let split = s.len() - 2;
            return format!("{} {}", s[..split].trim_end(), unit.to_uppercase());
        }
    }
    s.to_string()
}

/// 行里是否"有歌曲大小"（没有 = 下不了）
pub fn has_size(song: &Song) -> bool {
    !song.sizetext.is_empty() && song.bytes > 0
}

/// 判"这一行拿到的是试听片段（常见 30 秒）而不是整首"
pub fn trial_clip(song: &Song) -> bool {
    let d: i64 = song.duration.trim().parse().unwrap_or(0);
    let b = song.bytes;
    if d < 60 || b <= 0 {
        return false;
    }
    let minbps: i64 = match song.ext.as_str() {
        "flac" | "wav" | "ape" => 20000,
        _ => 5500,
    };
    b < d * minbps
}

/// 文件名顺序拼基名（未消毒）
pub fn name_base(name: &str, artist: &str, order: &str) -> String {
    if order == "artist_name" {
        format!("{} - {}", artist, name)
    } else {
        format!("{} - {}", name, artist)
    }
}

/// 歌曲摘要："歌名 - 歌手"（歌手为空也保留 " - "）
pub fn song_label(song: &Song) -> String {
    format!("{} - {}", song.name, song.artist)
}

/// 消毒基名（音频与歌词共用；用于认领本地文件）
pub fn base_of(song: &Song, order: &str) -> String {
    sanitize_filename(&name_base(&song.name, &song.artist, order))
}

/// URL 查询参数编码（application/x-www-form-urlencoded 语义）
pub fn form_encode(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| {
            format!(
                "{}={}",
                urlencoding::encode(k),
                urlencoding::encode(v)
            )
        })
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_format() {
        assert_eq!(format_duration(269), "4:29");
        assert_eq!(format_duration(0), "-:-");
        assert_eq!(fmtsize(10_824_000), "10.32 MB");
        assert_eq!(fmtsize(500_000), "488 KB");
    }

    #[test]
    fn cell_size_parse() {
        assert_eq!(parse_cell_size("43.64Mb"), 45_759_856);
        assert_eq!(parse_cell_size("999.06Kb"), 1_023_037);
        assert_eq!(parse_cell_size("zpMb"), -1);
        assert_eq!(parse_cell_size(""), -1);
        assert_eq!(normalize_size("7.73Mb"), "7.73 MB");
    }

    #[test]
    fn sanitize_and_ext() {
        assert_eq!(sanitize_filename("a/b:c*?\"<>|d "), "a_b_c______d");
        assert_eq!(ext_from_url("http://x/a/b.FLAC?bitrate$2000"), "flac");
        assert_eq!(ext_from_url("http://x/a/b.mp3"), "mp3");
        assert_eq!(ext_from_url("http://x/a/b"), "");
    }

    #[test]
    fn trial_clip_rules() {
        let mut s = Song { duration: "240".into(), bytes: 8_000_000, ext: "mp3".into(), ..Default::default() };
        assert!(!trial_clip(&s));
        s.bytes = 1_000_000;
        assert!(trial_clip(&s));
        let flac = Song { duration: "240".into(), bytes: 4_000_000, ext: "flac".into(), ..Default::default() };
        assert!(trial_clip(&flac));
        let short = Song { duration: "30".into(), bytes: 100_000, ext: "mp3".into(), ..Default::default() };
        assert!(!trial_clip(&short));
    }
}
