//! 设置持久化（对应 dl_settings.leno；字段键名与旧版 settings.json 兼容）

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const WORKERS_MIN: i64 = 1;
pub const WORKERS_MAX: i64 = 16;
pub const LIMIT_MIN: i64 = 5;
pub const LIMIT_MAX: i64 = 50;
pub const LIMIT_DEF: i64 = 20;
pub const VOLUME_MIN: i64 = 0;
pub const VOLUME_MAX: i64 = 100;
pub const VOLUME_DEF: i64 = 80;
pub const LOOP_MIN: i64 = 0;
pub const LOOP_MAX: i64 = 2;
pub const LOOP_DEF: i64 = 1;
pub const FONT_MIN: i64 = 80;
pub const FONT_MAX: i64 = 120;
pub const FONT_DEF: i64 = 100;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_version")]
    pub version: i64,
    #[serde(default = "default_workers")]
    pub workers: i64,
    #[serde(default = "default_true")]
    pub lyric: bool,
    #[serde(default = "default_limit")]
    pub limit: i64,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(rename = "sourcesSet", default)]
    pub sources_set: bool,
    #[serde(default = "default_volume")]
    pub volume: i64,
    #[serde(rename = "loop", alias = "loop_mode", default = "default_loop")]
    pub loop_mode: i64,
    #[serde(default)]
    pub outdir: String,
    #[serde(default)]
    pub fmt: String,
    #[serde(rename = "winW", default)]
    pub win_w: i64,
    #[serde(rename = "winH", default)]
    pub win_h: i64,
    #[serde(default)]
    pub cachedir: String,
    #[serde(default = "default_nameorder")]
    pub nameorder: String,
    #[serde(default = "default_fontscale")]
    pub fontscale: i64,
    #[serde(default = "default_lyricmode")]
    pub lyricmode: String,
}

fn default_version() -> i64 { 1 }
fn default_workers() -> i64 { 4 }
fn default_true() -> bool { true }
fn default_limit() -> i64 { LIMIT_DEF }
fn default_volume() -> i64 { VOLUME_DEF }
fn default_loop() -> i64 { LOOP_DEF }
fn default_nameorder() -> String { "name_artist".into() }
fn default_fontscale() -> i64 { FONT_DEF }
fn default_lyricmode() -> String { "both".into() }

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 1,
            workers: 4,
            lyric: true,
            limit: LIMIT_DEF,
            sources: Vec::new(),
            sources_set: false,
            volume: VOLUME_DEF,
            loop_mode: LOOP_DEF,
            outdir: String::new(),
            fmt: String::new(),
            win_w: 0,
            win_h: 0,
            cachedir: String::new(),
            nameorder: default_nameorder(),
            fontscale: FONT_DEF,
            lyricmode: default_lyricmode(),
        }
    }
}

fn clamp(v: i64, lo: i64, hi: i64) -> i64 {
    v.max(lo).min(hi)
}

impl Settings {
    pub fn clamp_all(mut self) -> Self {
        self.workers = clamp(self.workers, WORKERS_MIN, WORKERS_MAX);
        self.limit = clamp(self.limit, LIMIT_MIN, LIMIT_MAX);
        self.volume = clamp(self.volume, VOLUME_MIN, VOLUME_MAX);
        self.loop_mode = clamp(self.loop_mode, LOOP_MIN, LOOP_MAX);
        self.fontscale = clamp(self.fontscale, FONT_MIN, FONT_MAX);
        self.win_w = if self.win_w <= 0 { 0 } else { clamp(self.win_w, 780, 10000) };
        self.win_h = if self.win_h <= 0 { 0 } else { clamp(self.win_h, 460, 10000) };
        if self.nameorder != "artist_name" {
            self.nameorder = "name_artist".into();
        }
        if self.lyricmode != "orig" && self.lyricmode != "trans" {
            self.lyricmode = "both".into();
        }
        self
    }
}

/// 数据目录：优先环境变量，其次系统配置目录
pub fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("RUST_MUSIC_DATA_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    dirs::config_dir()
        .map(|d| d.join("RustMusic"))
        .unwrap_or_else(|| PathBuf::from("RustMusic-data"))
}

/// 兼容旧版配置目录（LenoMusicDl）：首次运行若旧目录存在则沿用
pub fn legacy_data_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var("APPDATA").ok().map(PathBuf::from)
    } else {
        std::env::var("XDG_CONFIG_HOME")
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
    };
    base.map(|b| b.join("LenoMusicDl"))
}

pub fn settings_path(dir: &PathBuf) -> PathBuf {
    dir.join("settings.json")
}

pub fn load(dir: &PathBuf) -> Settings {
    let p = settings_path(dir);
    if !p.exists() {
        return Settings::default();
    }
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(_) => return Settings::default(),
    };
    match serde_json::from_str::<Settings>(&text) {
        Ok(s) => s.clamp_all(),
        Err(_) => Settings::default(),
    }
}

pub fn save(dir: &PathBuf, s: &Settings) -> bool {
    let s = s.clone().clamp_all();
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    match serde_json::to_string_pretty(&s) {
        Ok(text) => std::fs::write(settings_path(dir), text).is_ok(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_rules() {
        let s = Settings {
            workers: 0,
            limit: 100,
            volume: 200,
            loop_mode: -1,
            fontscale: 50,
            win_w: 100,
            win_h: 0,
            nameorder: "bad".into(),
            lyricmode: "x".into(),
            ..Default::default()
        }
        .clamp_all();
        assert_eq!(s.workers, 1);
        assert_eq!(s.limit, 50);
        assert_eq!(s.volume, 100);
        assert_eq!(s.loop_mode, 0);
        assert_eq!(s.fontscale, 80);
        assert_eq!(s.win_w, 780);
        assert_eq!(s.win_h, 0);
        assert_eq!(s.nameorder, "name_artist");
        assert_eq!(s.lyricmode, "both");
    }
}
