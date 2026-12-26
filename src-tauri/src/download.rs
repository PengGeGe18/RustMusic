//! 下载引擎（对应 dl_engine.leno）：Range 分片 + 断点续传 + 多歌曲并行 + 暂停/继续/取消。

use crate::http::{parse_range_total, UA_CHROME_134};
use crate::lyrics;
use crate::model::Song;
use crate::sources;
use crate::util::{base_of, ext_from_url};
use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio::sync::Notify;

pub const CHUNK: i64 = 1_048_576;
pub const MAX_RETRY: i32 = 3;
pub const DL_DEFAULT_WORKERS: i64 = 4;

const STATE_RUNNING: u8 = 0;
const STATE_PAUSED: u8 = 1;
const STATE_CANCELLED: u8 = 2;

#[derive(Clone, Debug, Deserialize)]
pub struct TaskJob {
    /// 界面任务下标（消息按它归位）
    pub idx: usize,
    pub song: Song,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProgressEvent {
    pub kind: String,
    pub idx: usize,
    pub got: i64,
    pub total: i64,
    pub text: String,
}

pub struct BatchControl {
    state: AtomicU8,
    notify: Notify,
}

impl BatchControl {
    pub fn new() -> Self {
        Self {
            state: AtomicU8::new(STATE_RUNNING),
            notify: Notify::new(),
        }
    }
    pub fn pause(&self) {
        self.state.store(STATE_PAUSED, Ordering::SeqCst);
    }
    pub fn resume(&self) {
        if self.state.load(Ordering::SeqCst) == STATE_PAUSED {
            self.state.store(STATE_RUNNING, Ordering::SeqCst);
            self.notify.notify_waiters();
        }
    }
    pub fn cancel(&self) {
        self.state.store(STATE_CANCELLED, Ordering::SeqCst);
        self.notify.notify_waiters();
    }
    pub fn is_cancelled(&self) -> bool {
        self.state.load(Ordering::SeqCst) == STATE_CANCELLED
    }
    /// 等待通过暂停闸门；返回 false 表示被取消
    pub async fn wait_gate(&self) -> bool {
        loop {
            match self.state.load(Ordering::SeqCst) {
                STATE_CANCELLED => return false,
                STATE_PAUSED => {
                    // 先登记等待再复查，避免丢通知
                    let notified = self.notify.notified();
                    if self.state.load(Ordering::SeqCst) != STATE_PAUSED {
                        continue;
                    }
                    notified.await;
                }
                _ => return true,
            }
        }
    }
}

#[derive(Default)]
pub struct DownloadManager {
    pub batches: parking_lot::Mutex<HashMap<String, Arc<BatchControl>>>,
}

// 轻量互斥：避免再引依赖，直接用 std::sync::Mutex 包装
mod parking_lot {
    pub struct Mutex<T>(std::sync::Mutex<T>);
    impl<T> Default for Mutex<T>
    where
        T: Default,
    {
        fn default() -> Self {
            Mutex(std::sync::Mutex::new(T::default()))
        }
    }
    impl<T> Mutex<T> {
        pub fn lock(&self) -> std::sync::MutexGuard<'_, T> {
            self.0.lock().unwrap_or_else(|e| e.into_inner())
        }
    }
}

pub fn dl_workers(jobcount: usize, maxworkers: i64) -> usize {
    let maxw = if maxworkers < 1 { DL_DEFAULT_WORKERS } else { maxworkers } as usize;
    if jobcount < 1 {
        return 1;
    }
    jobcount.min(maxw)
}

fn emit(app: &AppHandle, batch_id: &str, ev: ProgressEvent) {
    let _ = app.emit(
        "dl-msg",
        serde_json::json!({
            "batchId": batch_id,
            "kind": ev.kind,
            "idx": ev.idx,
            "got": ev.got,
            "total": ev.total,
            "text": ev.text,
        }),
    );
}

fn fsize(path: &str) -> i64 {
    std::fs::metadata(path).map(|m| m.len() as i64).unwrap_or(0)
}

async fn pause_sleep(ms: u64) {
    tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
}

enum DlErr {
    Cancelled,
    Failed,
}

async fn dl_one(
    app: &AppHandle,
    batch_id: &str,
    ctrl: &BatchControl,
    link: &str,
    outpath: &str,
    idx: usize,
) -> Result<i64, DlErr> {
    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .timeout(std::time::Duration::from_secs(30))
        .user_agent(UA_CHROME_134)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());
    let mut got = fsize(outpath);
    let mut total: i64 = -1;
    let mut retries: i32 = 0;
    loop {
        if !ctrl.wait_gate().await {
            return Err(DlErr::Cancelled);
        }
        let end = got + CHUNK - 1;
        let resp = client
            .get(link)
            .header("Range", format!("bytes={}-{}", got, end))
            .send()
            .await;
        let resp = match resp {
            Ok(r) => r,
            Err(_) => {
                retries += 1;
                if retries > MAX_RETRY {
                    return Err(DlErr::Failed);
                }
                pause_sleep(200).await;
                continue;
            }
        };
        let status = resp.status().as_u16();
        if status == 200 {
            // 服务端忽略 Range ⇒ 整体覆盖写
            let raw = resp.bytes().await.map_err(|_| DlErr::Failed)?;
            if let Some(parent) = Path::new(outpath).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(outpath, &raw).map_err(|_| DlErr::Failed)?;
            let n = fsize(outpath);
            emit(
                app,
                batch_id,
                ProgressEvent {
                    kind: "progress".into(),
                    idx,
                    got: n,
                    total: n,
                    text: outpath.to_string(),
                },
            );
            return Ok(n);
        }
        if status == 416 {
            if got > 0 {
                return Ok(got);
            }
            retries += 1;
            if retries > 1 {
                return Err(DlErr::Failed);
            }
            continue;
        }
        if status != 206 {
            retries += 1;
            if retries > MAX_RETRY {
                return Err(DlErr::Failed);
            }
            pause_sleep(200).await;
            continue;
        }
        let cr = resp
            .headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let raw = resp.bytes().await.map_err(|_| DlErr::Failed)?;
        let blen = raw.len() as i64;
        if blen == 0 {
            if got > 0 {
                return Ok(got);
            }
            return Err(DlErr::Failed);
        }
        {
            if let Some(parent) = Path::new(outpath).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            use std::io::Write;
            if got == 0 {
                let mut f = std::fs::File::create(outpath).map_err(|_| DlErr::Failed)?;
                f.write_all(&raw).map_err(|_| DlErr::Failed)?;
            } else {
                let mut f = std::fs::OpenOptions::new()
                    .append(true)
                    .open(outpath)
                    .map_err(|_| DlErr::Failed)?;
                f.write_all(&raw).map_err(|_| DlErr::Failed)?;
            }
        }
        got = fsize(outpath);
        let t = parse_range_total(&cr);
        if t > 0 {
            total = t;
        }
        emit(
            app,
            batch_id,
            ProgressEvent {
                kind: "progress".into(),
                idx,
                got,
                total,
                text: outpath.to_string(),
            },
        );
        retries = 0;
        if total > 0 {
            if got >= total {
                return Ok(got);
            }
            if blen < CHUNK {
                retries += 1;
                if retries > MAX_RETRY {
                    return Err(DlErr::Failed);
                }
                continue;
            }
        } else if blen < CHUNK {
            return Ok(got);
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_worker(
    app: AppHandle,
    batch_id: String,
    ctrl: Arc<BatchControl>,
    jobs: Vec<TaskJob>,
    outdir: String,
    flags: Vec<String>,
    name_order: String,
    lyric_mode: String,
    shard: usize,
    nshards: usize,
) {
    let want_lyric = flags.iter().any(|f| f == "lyric" || f == "lyriconly");
    let lyric_only = flags.iter().any(|f| f == "lyriconly");
    if std::fs::create_dir_all(&outdir).is_err() {
        emit(
            &app,
            &batch_id,
            ProgressEvent {
                kind: "fatal".into(),
                idx: 0,
                got: 0,
                total: 0,
                text: format!("无法创建目录：{}", outdir),
            },
        );
        return;
    }
    let mine: Vec<&TaskJob> = jobs
        .iter()
        .enumerate()
        .filter(|(pos, _)| pos % nshards.max(1) == shard)
        .map(|(_, j)| j)
        .collect();
    for job in mine {
        if ctrl.is_cancelled() {
            emit(
                &app,
                &batch_id,
                ProgressEvent {
                    kind: "cancelled".into(),
                    idx: job.idx,
                    got: 0,
                    total: 0,
                    text: String::new(),
                },
            );
            break;
        }
        let song = &job.song;
        let idx = job.idx;
        let base = base_of(song, &name_order);
        let lrcout = Path::new(&outdir)
            .join(format!("{}.lrc", base))
            .to_string_lossy()
            .to_string();
        if lyric_only {
            emit(
                &app,
                &batch_id,
                ProgressEvent {
                    kind: "start".into(),
                    idx,
                    got: 0,
                    total: 0,
                    text: lrcout.clone(),
                },
            );
            let lb = lyrics::save_lyric(song, &lrcout, &lyric_mode).await;
            if lb > 0 {
                emit(
                    &app,
                    &batch_id,
                    ProgressEvent {
                        kind: "done".into(),
                        idx,
                        got: lb as i64,
                        total: 0,
                        text: lrcout.clone(),
                    },
                );
                emit(
                    &app,
                    &batch_id,
                    ProgressEvent {
                        kind: "lyric".into(),
                        idx,
                        got: lb as i64,
                        total: 0,
                        text: lrcout,
                    },
                );
            } else {
                emit(
                    &app,
                    &batch_id,
                    ProgressEvent {
                        kind: "fail".into(),
                        idx,
                        got: 0,
                        total: 0,
                        text: "这首没有歌词".into(),
                    },
                );
            }
            continue;
        }
        emit(
            &app,
            &batch_id,
            ProgressEvent {
                kind: "resolve".into(),
                idx,
                got: 0,
                total: 0,
                text: String::new(),
            },
        );
        let src = sources::src_id(song);
        let mut link = song.url.clone();
        if link.is_empty() {
            link = sources::direct_url(&src, &song.id).await;
        }
        if link.is_empty() {
            emit(
                &app,
                &batch_id,
                ProgressEvent {
                    kind: "fail".into(),
                    idx,
                    got: 0,
                    total: 0,
                    text: "取直链失败".into(),
                },
            );
        } else {
            let mut realext = ext_from_url(&link);
            if realext.is_empty() {
                realext = song.ext.clone();
            }
            if realext.is_empty() {
                realext = "flac".into();
            }
            let finalpath = Path::new(&outdir)
                .join(format!("{}.{}", base, realext))
                .to_string_lossy()
                .to_string();
            let mut outpath = Path::new(&outdir)
                .join(format!("@{}.{}", base, realext))
                .to_string_lossy()
                .to_string();
            if fsize(&outpath) <= 0 && fsize(&finalpath) > 0 {
                outpath = finalpath.clone();
            }
            emit(
                &app,
                &batch_id,
                ProgressEvent {
                    kind: "start".into(),
                    idx,
                    got: 0,
                    total: song.bytes,
                    text: outpath.clone(),
                },
            );
            match dl_one(&app, &batch_id, &ctrl, &link, &outpath, idx).await {
                Ok(got) => {
                    let mut realpath = outpath.clone();
                    if outpath != finalpath {
                        let _ = std::fs::remove_file(&finalpath);
                        if std::fs::rename(&outpath, &finalpath).is_ok() {
                            realpath = finalpath.clone();
                        }
                    }
                    emit(
                        &app,
                        &batch_id,
                        ProgressEvent {
                            kind: "done".into(),
                            idx,
                            got,
                            total: song.bytes,
                            text: realpath,
                        },
                    );
                }
                Err(DlErr::Cancelled) => {
                    emit(
                        &app,
                        &batch_id,
                        ProgressEvent {
                            kind: "cancelled".into(),
                            idx,
                            got: 0,
                            total: 0,
                            text: String::new(),
                        },
                    );
                    break;
                }
                Err(DlErr::Failed) => {
                    emit(
                        &app,
                        &batch_id,
                        ProgressEvent {
                            kind: "fail".into(),
                            idx,
                            got: 0,
                            total: 0,
                            text: "下载失败（网络中断或直链失效）".into(),
                        },
                    );
                }
            }
            if want_lyric {
                let lb = lyrics::save_lyric(song, &lrcout, &lyric_mode).await;
                if lb > 0 {
                    emit(
                        &app,
                        &batch_id,
                        ProgressEvent {
                            kind: "lyric".into(),
                            idx,
                            got: lb as i64,
                            total: 0,
                            text: lrcout,
                        },
                    );
                }
            }
        }
    }
}

pub fn start_batch(
    manager: &DownloadManager,
    app: AppHandle,
    batch_id: String,
    jobs: Vec<TaskJob>,
    outdir: String,
    flags: Vec<String>,
    max_workers: i64,
    name_order: String,
    lyric_mode: String,
) {
    let ctrl = Arc::new(BatchControl::new());
    manager.batches.lock().insert(batch_id.clone(), ctrl.clone());
    if jobs.is_empty() {
        return;
    }
    let n = dl_workers(jobs.len(), max_workers);
    let jobs = Arc::new(jobs);
    let outdir = Arc::new(outdir);
    let flags = Arc::new(flags);
    let name_order = Arc::new(name_order);
    let lyric_mode = Arc::new(lyric_mode);
    tauri::async_runtime::spawn(async move {
        let bid = batch_id.clone();
        let app2 = app.clone();
        let work = stream::iter((0..n).map(|shard| {
            let app = app.clone();
            let batch_id = batch_id.clone();
            let ctrl = ctrl.clone();
            let jobs = jobs.clone();
            let outdir = outdir.clone();
            let flags = flags.clone();
            let name_order = name_order.clone();
            let lyric_mode = lyric_mode.clone();
            async move {
                run_worker(
                    app,
                    batch_id,
                    ctrl,
                    (*jobs).clone(),
                    (*outdir).clone(),
                    (*flags).clone(),
                    (*name_order).clone(),
                    (*lyric_mode).clone(),
                    shard,
                    n,
                )
                .await;
            }
        }))
        .buffer_unordered(n)
        .for_each(|_| async {});
        work.await;
        let _ = app2.emit("dl-done", serde_json::json!({ "batchId": bid }));
    });
}

/// 清理指定任务产生的半截文件（"删除任务"用：删除 @ 前缀文件）
pub fn remove_partial(outdir: &str, base: &str) -> usize {
    let mut n = 0;
    if let Ok(rd) = std::fs::read_dir(outdir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if let Some(rest) = name.strip_prefix('@') {
                if rest.starts_with(base) {
                    if std::fs::remove_file(entry.path()).is_ok() {
                        n += 1;
                    }
                }
            }
        }
    }
    n
}
