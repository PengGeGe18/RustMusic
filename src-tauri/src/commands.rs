use crate::download::{self, BatchControl, DownloadManager, TaskJob};
use crate::history::{self, HistoryItem};
use crate::lyrics;
use crate::model::{Song, SourceInfo};
use crate::settings::{self, Settings};
use crate::sources;
use crate::util::{base_of, ext_from_url, song_label};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, State};
use tokio::sync::Mutex;

pub struct AppState {
    pub data_dir: PathBuf,
    pub settings: Mutex<Settings>,
    pub downloads: DownloadManager,
}

fn settings_dir(state: &AppState) -> PathBuf {
    state.data_dir.clone()
}

pub fn default_outdir(state: &AppState) -> String {
    let s = state.settings.try_lock().map(|g| g.outdir.clone()).unwrap_or_default();
    resolve_outdir(&s, &state.data_dir)
}

pub fn resolve_outdir(setting: &str, data_dir: &Path) -> String {
    if !setting.trim().is_empty() {
        return setting.to_string();
    }
    if let Some(audio) = dirs::audio_dir() {
        return audio.join("RustMusic").to_string_lossy().to_string();
    }
    data_dir.join("downloads").to_string_lossy().to_string()
}

pub fn cache_dir(state: &AppState, outdir: &str) -> String {
    let s = state.settings.try_lock().map(|g| g.cachedir.clone()).unwrap_or_default();
    if !s.trim().is_empty() {
        s
    } else {
        Path::new(outdir)
            .join("试听缓存")
            .to_string_lossy()
            .to_string()
    }
}

#[tauri::command]
pub fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command]
pub fn get_sources() -> Vec<SourceInfo> {
    sources::sources()
}

#[tauri::command]
pub async fn search_source(src: String, keyword: String, limit: i64) -> Result<Vec<Song>, String> {
    sources::search_source(&src, &keyword, limit).await
}

#[tauri::command]
pub async fn probe_rows(mut rows: Vec<Song>, budget_ms: u64) -> Result<Vec<Song>, String> {
    sources::probe_rows(&mut rows, budget_ms).await;
    Ok(rows)
}

#[tauri::command]
pub fn filter_rows(rows: Vec<Song>) -> Vec<Song> {
    sources::keep_downloadable(rows)
}

#[tauri::command]
pub async fn direct_url(src: String, songid: String) -> String {
    sources::direct_url(&src, &songid).await
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>, app: AppHandle) -> Result<Settings, String> {
    let _ = &app;
    Ok(state.settings.lock().await.clone())
}

#[tauri::command]
pub async fn save_settings(state: State<'_, AppState>, settings: Settings) -> Result<Settings, String> {
    let clamped = settings.clone().clamp_all();
    {
        let mut guard = state.settings.lock().await;
        *guard = clamped.clone();
    }
    settings::save(&settings_dir(&state), &clamped);
    Ok(clamped)
}

#[tauri::command]
pub async fn data_dir(state: State<'_, AppState>) -> Result<String, String> {
    Ok(state.data_dir.to_string_lossy().to_string())
}

#[tauri::command]
pub async fn app_paths(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let outdir = default_outdir(&state);
    let cache = cache_dir(&state, &outdir);
    Ok(serde_json::json!({
        "dataDir": state.data_dir.to_string_lossy(),
        "defaultOutdir": resolve_outdir("", &state.data_dir),
        "outdir": outdir,
        "cacheDir": cache,
    }))
}

#[tauri::command]
pub async fn history_list(state: State<'_, AppState>) -> Result<Vec<HistoryItem>, String> {
    Ok(history::load(&settings_dir(&state)))
}

#[tauri::command]
pub async fn history_append(state: State<'_, AppState>, items: Vec<HistoryItem>) -> Result<bool, String> {
    Ok(history::append(&settings_dir(&state), &items))
}

#[tauri::command]
pub async fn history_clear(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(history::clear(&settings_dir(&state)))
}

#[tauri::command]
pub async fn history_remove(state: State<'_, AppState>, idx: usize) -> Result<bool, String> {
    Ok(history::remove_at(&settings_dir(&state), idx))
}

#[tauri::command]
pub async fn history_rename(state: State<'_, AppState>, order: String) -> Result<serde_json::Value, String> {
    let (ok, skip) = history::rename_files(&settings_dir(&state), &order);
    Ok(serde_json::json!({"ok": ok, "skip": skip}))
}

#[tauri::command]
pub async fn start_download(
    app: AppHandle,
    state: State<'_, AppState>,
    batch_id: String,
    jobs: Vec<TaskJob>,
    outdir: String,
    flags: Vec<String>,
) -> Result<(), String> {
    let (workers, name_order, lyric_mode) = {
        let s = state.settings.lock().await;
        (s.workers, s.nameorder.clone(), s.lyricmode.clone())
    };
    let _ = std::fs::create_dir_all(&outdir);
    download::start_batch(
        &state.downloads,
        app,
        batch_id,
        jobs,
        outdir,
        flags,
        workers,
        name_order,
        lyric_mode,
    );
    Ok(())
}

#[tauri::command]
pub async fn pause_download(state: State<'_, AppState>, batch_id: String) -> Result<(), String> {
    if let Some(c) = state.downloads.batches.lock().get(&batch_id) {
        c.pause();
    }
    Ok(())
}

#[tauri::command]
pub async fn resume_download(state: State<'_, AppState>, batch_id: String) -> Result<(), String> {
    if let Some(c) = state.downloads.batches.lock().get(&batch_id) {
        c.resume();
    }
    Ok(())
}

#[tauri::command]
pub async fn cancel_download(state: State<'_, AppState>, batch_id: String) -> Result<(), String> {
    if let Some(c) = state.downloads.batches.lock().get(&batch_id) {
        c.cancel();
    }
    Ok(())
}

#[tauri::command]
pub fn dl_pct(got: i64, expected: i64, status: &str, lyric_only: bool) -> i64 {
    if lyric_only {
        return if status == "done" { 100 } else { 0 };
    }
    if status == "done" {
        return 100;
    }
    if expected > 0 && got > 0 {
        let p = got * 100 / expected;
        return p.min(99);
    }
    0
}

#[tauri::command]
pub fn migrate_tagged_lrc(outdir: String) -> usize {
    let dir = Path::new(&outdir);
    if !dir.exists() {
        return 0;
    }
    let mut n = 0;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.ends_with(".lrc") {
                continue;
            }
            let p = entry.path();
            let text = match std::fs::read_to_string(&p) {
                Ok(t) => t,
                Err(_) => continue,
            };
            if !text.contains('<') {
                continue;
            }
            let clean = lyrics::strip_tags_text(&text);
            if clean.is_empty() {
                continue;
            }
            let side = dir.join(format!("{}.lrcx", name.trim_end_matches(".lrc")));
            if !side.exists() {
                let _ = std::fs::write(&side, &text);
            }
            if std::fs::write(&p, &clean).is_ok() {
                n += 1;
            }
        }
    }
    n
}

fn is_lyric_name(s: &str) -> bool {
    s.ends_with(".lrc") || s.ends_with(".lrcx")
}

#[tauri::command]
pub async fn find_local(state: State<'_, AppState>, song: Song, outdir: String) -> Result<String, String> {
    let s = state.settings.lock().await;
    let base = base_of(&song, &s.nameorder);
    Ok(find_local_base(&base, &outdir))
}

fn find_local_base(base: &str, outdir: &str) -> String {
    if base.is_empty() {
        return String::new();
    }
    let dir = Path::new(outdir);
    if !dir.exists() {
        return String::new();
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('@') {
                continue;
            }
            if name.len() > base.len() && name.starts_with(base) && !is_lyric_name(&name) {
                let full = entry.path();
                if full.exists() {
                    return full.to_string_lossy().to_string();
                }
            }
        }
    }
    String::new()
}

fn resolve_locals_in(songs: &[Song], outdir: &str, name_order: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let dir = Path::new(outdir);
    if dir.exists() {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for entry in rd.flatten() {
                let s = entry.file_name().to_string_lossy().to_string();
                if s.starts_with('@') || is_lyric_name(&s) || s.len() <= 4 {
                    continue;
                }
                names.push(s);
            }
        }
    }
    let mut out = Vec::with_capacity(songs.len());
    for song in songs {
        let base = base_of(song, name_order);
        let mut hit = String::new();
        if !base.is_empty() {
            for s in &names {
                if s.len() > base.len() + 1 && s.starts_with(&base) {
                    let full = dir.join(s);
                    if full.exists() {
                        let sz = std::fs::metadata(&full).map(|m| m.len() as i64).unwrap_or(0);
                        if !crate::sources::kuwo::is_trial_preview_size(sz) {
                            hit = full.to_string_lossy().to_string();
                            break;
                        }
                    }
                }
            }
        }
        out.push(hit);
    }
    out
}

#[tauri::command]
pub async fn resolve_locals(
    state: State<'_, AppState>,
    songs: Vec<Song>,
    outdir: String,
    cachedir: String,
) -> Result<Vec<String>, String> {
    let s = state.settings.lock().await;
    let mut a = resolve_locals_in(&songs, &outdir, &s.nameorder);
    let b = resolve_locals_in(&songs, &cachedir, &s.nameorder);
    for i in 0..a.len() {
        if a[i].is_empty() && i < b.len() {
            a[i] = b[i].clone();
        }
    }
    Ok(a)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadedFile {
    pub name: String,
    pub path: String,
    pub size: i64,
    pub size_text: String,
    pub ext: String,
    pub is_audio: bool,
    pub has_lyric: bool,
    pub has_lrcx: bool,
    pub modified: i64,
}

const AUDIO_EXTS: [&str; 7] = ["mp3", "flac", "m4a", "ogg", "wav", "ape", "aac"];

pub fn is_audio_name(name: &str) -> bool {
    let low = name.to_lowercase();
    AUDIO_EXTS
        .iter()
        .any(|e| low.ends_with(&format!(".{}", e)))
}

#[tauri::command]
pub fn list_downloaded(outdir: String) -> Vec<DownloadedFile> {
    let mut out = Vec::new();
    let dir = Path::new(&outdir);
    if !dir.exists() {
        return out;
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('@') {
                continue;
            }
            let path = entry.path();
            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(_) => continue,
            };
            if !meta.is_file() {
                continue;
            }
            let audio = is_audio_name(&name);
            if !audio && !is_lyric_name(&name) {
                continue;
            }
            let stem = name
                .rsplit_once('.')
                .map(|(s, _)| s.to_string())
                .unwrap_or_else(|| name.clone());
            let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            out.push(DownloadedFile {
                name,
                path: path.to_string_lossy().to_string(),
                size: meta.len() as i64,
                size_text: crate::util::fmtsize(meta.len() as i64),
                ext,
                is_audio: audio,
                has_lyric: dir.join(format!("{}.lrc", stem)).exists(),
                has_lrcx: dir.join(format!("{}.lrcx", stem)).exists(),
                modified,
            });
        }
    }
    out.sort_by(|a, b| b.modified.cmp(&a.modified));
    out
}

#[tauri::command]
pub fn delete_files(paths: Vec<String>) -> usize {
    let mut n = 0;
    for p in paths {
        let path = Path::new(&p);
        if path.is_file() && std::fs::remove_file(path).is_ok() {
            n += 1;
        }
    }
    n
}

#[tauri::command]
pub fn reveal_in_folder(path: String) -> bool {
    #[cfg(target_os = "macos")]
    {
        return std::process::Command::new("open")
            .args(["-R", &path])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    }
    #[cfg(target_os = "windows")]
    {
        return std::process::Command::new("explorer")
            .args(["/select,", &path])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let p = Path::new(&path);
        let dir = p.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or(path);
        return std::process::Command::new("xdg-open")
            .arg(dir)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    }
}

#[tauri::command]
pub fn open_folder(path: String) -> bool {
    let p = if Path::new(&path).is_dir() {
        path
    } else {
        Path::new(&path)
            .parent()
            .map(|d| d.to_string_lossy().to_string())
            .unwrap_or(path)
    };
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&p)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&p)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&p)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}

#[tauri::command]
pub fn ensure_dir(path: String) -> bool {
    std::fs::create_dir_all(&path).is_ok()
}

#[tauri::command]
pub fn open_url(url: String) -> bool {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        return std::process::Command::new("open")
            .arg(&url)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    }
    #[cfg(target_os = "windows")]
    {
        return std::process::Command::new("cmd")
            .args(["/C", "start", "", &url])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return std::process::Command::new("xdg-open")
            .arg(&url)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    }
}

#[tauri::command]
pub fn read_lyric(audiopath: String) -> String {
    lyrics::load_lyric_text(&audiopath)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLoad {
    pub lyric: crate::lrc::Lyric,
    pub path: String,
    pub exists: bool,
}

/// 按当前播放曲目定位并解析歌词：本地文件同名 .lrcx/.lrc 优先，否则输出目录里按 tag 找
#[tauri::command]
pub fn load_lyric_for(local_path: String, outdir: String, tag: String) -> LyricLoad {
    let base = if !local_path.is_empty() {
        crate::lrc::strip_ext(&local_path)
    } else if !outdir.is_empty() && !tag.is_empty() {
        Path::new(&outdir).join(&tag).to_string_lossy().to_string()
    } else {
        String::new()
    };
    if base.is_empty() {
        return LyricLoad {
            lyric: crate::lrc::lrc_from_text(""),
            path: String::new(),
            exists: false,
        };
    }
    let lrcx = format!("{}.lrcx", base);
    let lrc = format!("{}.lrc", base);
    let path = if Path::new(&lrcx).exists() { lrcx } else { lrc };
    let text = if Path::new(&path).exists() {
        std::fs::read_to_string(&path).unwrap_or_default()
    } else {
        String::new()
    };
    let exists = !text.trim().is_empty();
    LyricLoad {
        lyric: if exists {
            crate::lrc::lrc_from_text(&text)
        } else {
            crate::lrc::lrc_from_text("")
        },
        path,
        exists,
    }
}

#[tauri::command]
pub fn read_lyric_by_path(path: String) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

#[tauri::command]
pub fn rename_file(old_path: String, new_base: String) -> Result<String, String> {
    let p = Path::new(&old_path);
    if !p.exists() {
        return Err("文件不存在".into());
    }
    let parent = p.parent().ok_or("无父目录")?;
    let ext = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let np = parent.join(format!("{}{}", new_base, ext));
    if np.exists() && np != p {
        return Err("目标已存在".into());
    }
    std::fs::rename(p, &np).map_err(|e| e.to_string())?;
    // 同名歌词跟着走
    let old_stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    for le in [".lrc", ".lrcx"] {
        let ol = parent.join(format!("{}{}", old_stem, le));
        let nl = parent.join(format!("{}{}", new_base, le));
        if ol.exists() && nl != ol && !nl.exists() {
            let _ = std::fs::rename(&ol, &nl);
        }
    }
    Ok(np.to_string_lossy().to_string())
}

/// 边下边播完成后：把 `@` 前缀文件从缓存目录改名/移动到输出目录
#[tauri::command]
pub fn promote_stream(path: String, outdir: String) -> String {
    let p = Path::new(&path);
    let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    if !name.starts_with('@') {
        return path;
    }
    let fin_name = &name[1..];
    let fin = Path::new(&outdir).join(fin_name);
    let _ = std::fs::create_dir_all(Path::new(&outdir));
    let _ = std::fs::remove_file(&fin);
    if std::fs::rename(p, &fin).is_ok() {
        fin.to_string_lossy().to_string()
    } else {
        path
    }
}

#[tauri::command]
pub fn remove_partial(outdir: String, base: String) -> usize {
    download::remove_partial(&outdir, &base)
}

#[tauri::command]
pub fn organize_lyrics(outdir: String) -> usize {
    migrate_tagged_lrc(outdir)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheInfo {
    pub size: i64,
    pub size_text: String,
    pub exists: bool,
}

fn dir_size(path: &Path) -> i64 {
    let mut total = 0;
    if let Ok(rd) = std::fs::read_dir(path) {
        for entry in rd.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_dir() {
                    total += dir_size(&entry.path());
                } else {
                    total += meta.len() as i64;
                }
            }
        }
    }
    total
}

#[tauri::command]
pub fn cache_info(dir: String) -> CacheInfo {
    let p = Path::new(&dir);
    let size = dir_size(p);
    CacheInfo {
        size,
        size_text: crate::util::fmtsize(size),
        exists: p.exists(),
    }
}

#[tauri::command]
pub fn clear_cache(dir: String) -> i64 {
    let p = Path::new(&dir);
    if !p.exists() {
        return 0;
    }
    let before = dir_size(p);
    if let Ok(rd) = std::fs::read_dir(p) {
        for entry in rd.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let _ = std::fs::remove_dir_all(&path);
            } else {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    before
}

#[tauri::command]
pub fn copy_text(_text: String) -> bool {
    // 前端优先用 navigator.clipboard；此处仅作占位备份
    false
}

#[tauri::command]
pub fn build_label(song: Song, order: String) -> String {
    base_of(&song, &order)
}

#[tauri::command]
pub fn song_summary(song: Song) -> String {
    let _ = song_label(&song);
    song_label(&song)
}

#[allow(dead_code)]
pub fn keep(_: Arc<BatchControl>, _: &str, _: &str) {
    let _ = ext_from_url("");
}
