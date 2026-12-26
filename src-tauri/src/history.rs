//! 下载历史（对应 dl_history.leno；history.json 与旧版兼容）

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MAX_ITEMS: usize = 500;

/// 一条历史记录：[label, ext, size, status, path, time(unix secs)]
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HistoryItem {
    pub label: String,
    pub ext: String,
    pub size: String,
    pub status: String,
    pub path: String,
    pub time: String,
}

impl HistoryItem {
    pub fn to_row(&self) -> Vec<String> {
        vec![
            self.label.clone(),
            self.ext.clone(),
            self.size.clone(),
            self.status.clone(),
            self.path.clone(),
            self.time.clone(),
        ]
    }

    pub fn from_row(row: &[String]) -> Self {
        let at = |i: usize| row.get(i).cloned().unwrap_or_default();
        Self {
            label: at(0),
            ext: at(1),
            size: at(2),
            status: at(3),
            path: at(4),
            time: at(5),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Store {
    #[serde(default = "default_version")]
    version: i64,
    #[serde(default)]
    items: Vec<Vec<String>>,
}

fn default_version() -> i64 { 1 }

pub fn history_path(dir: &PathBuf) -> PathBuf {
    dir.join("history.json")
}

pub fn load(dir: &PathBuf) -> Vec<HistoryItem> {
    let p = history_path(dir);
    if !p.exists() {
        return Vec::new();
    }
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(_) => return Vec::new(),
    };
    match serde_json::from_str::<Store>(&text) {
        Ok(store) => store.items.iter().map(|r| HistoryItem::from_row(r)).collect(),
        Err(_) => Vec::new(),
    }
}

fn save_all(dir: &PathBuf, items: &[HistoryItem]) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let store = Store {
        version: 1,
        items: items.iter().map(|i| i.to_row()).collect(),
    };
    match serde_json::to_string_pretty(&store) {
        Ok(text) => std::fs::write(history_path(dir), text).is_ok(),
        Err(_) => false,
    }
}

/// 追加若干条（新记录在前），超出上限丢最旧的
pub fn append(dir: &PathBuf, rows: &[HistoryItem]) -> bool {
    if rows.is_empty() {
        return true;
    }
    let cur = load(dir);
    let mut out: Vec<HistoryItem> = Vec::with_capacity(rows.len() + cur.len());
    out.extend(rows.iter().cloned());
    out.extend(cur);
    out.truncate(MAX_ITEMS);
    save_all(dir, &out)
}

pub fn clear(dir: &PathBuf) -> bool {
    save_all(dir, &[])
}

pub fn remove_at(dir: &PathBuf, idx: usize) -> bool {
    let mut cur = load(dir);
    if idx >= cur.len() {
        return false;
    }
    cur.remove(idx);
    save_all(dir, &cur)
}

/// 按新的文件名顺序批量改名（历史里指向的音频 + 同名 .lrc / .lrcx）
/// basefn(label) → 新基名；返回 (成功数, 跳过数)
pub fn rename_files(dir: &PathBuf, order: &str) -> (usize, usize) {
    let mut items = load(dir);
    let mut ok = 0;
    let mut skip = 0;
    for r in items.iter_mut() {
        let p = r.path.clone();
        if p.is_empty() || !Path::new(&p).exists() {
            skip += 1;
            continue;
        }
        let nb = crate::util::sanitize_filename(&label_base(&r.label, order));
        if nb.is_empty() {
            skip += 1;
            continue;
        }
        let dirp = Path::new(&p).parent().map(|x| x.to_path_buf()).unwrap_or_default();
        let ext = Path::new(&p)
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        let np = dirp.join(format!("{}{}", nb, ext));
        let np_str = np.to_string_lossy().to_string();
        if np_str != p && np.exists() {
            skip += 1;
            continue;
        }
        if np_str != p {
            if std::fs::rename(&p, &np).is_err() {
                skip += 1;
                continue;
            }
        }
        let stem = Path::new(&p)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        for le in [".lrc", ".lrcx"] {
            let ol = dirp.join(format!("{}{}", stem, le));
            let nl = dirp.join(format!("{}{}", nb, le));
            if ol.exists() && nl != ol && !nl.exists() {
                let _ = std::fs::rename(&ol, &nl);
            }
        }
        r.path = np_str;
        ok += 1;
    }
    let _ = save_all(dir, &items);
    (ok, skip)
}

/// "歌名 - 歌手" → 指定顺序的消毒基名（拆第一个 " - "）
pub fn label_base(label: &str, order: &str) -> String {
    match label.find(" - ") {
        None => crate::util::sanitize_filename(label),
        Some(k) => {
            let n = &label[..k];
            let a = &label[k + 3..];
            if order == "artist_name" {
                crate::util::sanitize_filename(&format!("{} - {}", a, n))
            } else {
                crate::util::sanitize_filename(&format!("{} - {}", n, a))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_order() {
        assert_eq!(label_base("晴天 - 周杰伦", "name_artist"), "晴天 - 周杰伦");
        assert_eq!(label_base("晴天 - 周杰伦", "artist_name"), "周杰伦 - 晴天");
        assert_eq!(label_base("A/B - C", "name_artist"), "A_B - C");
    }
}
