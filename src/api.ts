import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface Song {
  id: string;
  name: string;
  artist: string;
  album: string;
  duration: string;
  ext: string;
  sizetext: string;
  bytes: number;
  src: string;
  url: string;
}

export interface SourceInfo {
  id: string;
  name: string;
  enabled: boolean;
  desc: string;
}

export interface Settings {
  version: number;
  workers: number;
  lyric: boolean;
  limit: number;
  sources: string[];
  sourcesSet: boolean;
  volume: number;
  loop: number;
  outdir: string;
  fmt: string;
  winW: number;
  winH: number;
  cachedir: string;
  nameorder: string;
  fontscale: number;
  lyricmode: string;
}

export interface HistoryItem {
  label: string;
  ext: string;
  size: string;
  status: string;
  path: string;
  time: string;
}

export interface DownloadedFile {
  name: string;
  path: string;
  size: number;
  sizeText: string;
  ext: string;
  isAudio: boolean;
  hasLyric: boolean;
  hasLrcx: boolean;
  modified: number;
}

export interface AppPaths {
  dataDir: string;
  defaultOutdir: string;
  outdir: string;
  cacheDir: string;
}

export interface Lyric {
  secs: number[];
  texts: string[];
  wtLine: number[];
  wtSec: number[];
  wtEnd: number[];
  untimed: boolean;
}

export interface LyricLoad {
  lyric: Lyric;
  path: string;
  exists: boolean;
}

export interface DlMsg {
  batchId: string;
  kind: string;
  idx: number;
  got: number;
  total: number;
  text: string;
}

export interface CacheInfo {
  size: number;
  sizeText: string;
  exists: boolean;
}

export const emptySong = (): Song => ({
  id: "",
  name: "",
  artist: "",
  album: "",
  duration: "0",
  ext: "",
  sizetext: "",
  bytes: 0,
  src: "kuwo",
  url: "",
});

export const api = {
  appVersion: () => invoke<string>("app_version"),
  getSources: () => invoke<SourceInfo[]>("get_sources"),
  searchSource: (src: string, keyword: string, limit: number) =>
    invoke<Song[]>("search_source", { src, keyword, limit }),
  probeRows: (rows: Song[], budgetMs: number) => invoke<Song[]>("probe_rows", { rows, budgetMs }),
  filterRows: (rows: Song[]) => invoke<Song[]>("filter_rows", { rows }),
  directUrl: (src: string, songid: string) => invoke<string>("direct_url", { src, songid }),
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<Settings>("save_settings", { settings }),
  appPaths: () => invoke<AppPaths>("app_paths"),
  historyList: () => invoke<HistoryItem[]>("history_list"),
  historyAppend: (items: HistoryItem[]) => invoke<boolean>("history_append", { items }),
  historyClear: () => invoke<boolean>("history_clear"),
  historyRemove: (idx: number) => invoke<boolean>("history_remove", { idx }),
  historyRename: (order: string) =>
    invoke<{ ok: number; skip: number }>("history_rename", { order }),
  startDownload: (batchId: string, jobs: { idx: number; song: Song }[], outdir: string, flags: string[]) =>
    invoke<void>("start_download", { batchId, jobs, outdir, flags }),
  pauseDownload: (batchId: string) => invoke<void>("pause_download", { batchId }),
  resumeDownload: (batchId: string) => invoke<void>("resume_download", { batchId }),
  cancelDownload: (batchId: string) => invoke<void>("cancel_download", { batchId }),
  migrateTaggedLrc: (outdir: string) => invoke<number>("migrate_tagged_lrc", { outdir }),
  findLocal: (song: Song, outdir: string) => invoke<string>("find_local", { song, outdir }),
  resolveLocals: (songs: Song[], outdir: string, cachedir: string) =>
    invoke<string[]>("resolve_locals", { songs, outdir, cachedir }),
  listDownloaded: (outdir: string) => invoke<DownloadedFile[]>("list_downloaded", { outdir }),
  deleteFiles: (paths: string[]) => invoke<number>("delete_files", { paths }),
  revealInFolder: (path: string) => invoke<boolean>("reveal_in_folder", { path }),
  openFolder: (path: string) => invoke<boolean>("open_folder", { path }),
  ensureDir: (path: string) => invoke<boolean>("ensure_dir", { path }),
  openUrl: (url: string) => invoke<boolean>("open_url", { url }),
  loadLyricFor: (localPath: string, outdir: string, tag: string) =>
    invoke<LyricLoad>("load_lyric_for", { localPath, outdir, tag }),
  renameFile: (oldPath: string, newBase: string) =>
    invoke<string>("rename_file", { oldPath, newBase }),
  promoteStream: (path: string, outdir: string) =>
    invoke<string>("promote_stream", { path, outdir }),
  removePartial: (outdir: string, base: string) =>
    invoke<number>("remove_partial", { outdir, base }),
  organizeLyrics: (outdir: string) => invoke<number>("organize_lyrics", { outdir }),
  cacheInfo: (dir: string) => invoke<CacheInfo>("cache_info", { dir }),
  clearCache: (dir: string) => invoke<number>("clear_cache", { dir }),
  buildLabel: (song: Song, order: string) => invoke<string>("build_label", { song, order }),
};

let urlSeq = 0;
export function fileUrl(path: string, bustCache = false): string {
  const base = convertFileSrc(path);
  if (!bustCache) return base;
  urlSeq += 1;
  return `${base}${base.includes("?") ? "&" : "?"}v=${urlSeq}`;
}

export function onDlMsg(cb: (m: DlMsg) => void): Promise<() => void> {
  return listen<DlMsg>("dl-msg", (e) => cb(e.payload));
}

export function onDlDone(cb: (batchId: string) => void): Promise<() => void> {
  return listen<{ batchId: string }>("dl-done", (e) => cb(e.payload.batchId));
}

export function fmtSize(n: number): string {
  if (!n || n <= 0) return "0 B";
  if (n >= 1024 * 1024 * 1024) return `${(Math.floor((n * 100) / 1073741824) / 100).toFixed(2)} GB`;
  if (n >= 1024 * 1024) return `${(Math.floor((n * 100) / 1048576) / 100).toFixed(2)} MB`;
  return `${Math.floor(n / 1024)} KB`;
}

export function songLabel(s: Song): string {
  return `${s.name} - ${s.artist}`;
}

export function srcName(id: string, sources: SourceInfo[]): string {
  const found = sources.find((s) => s.id === id);
  return found ? found.name : id;
}

export function srcId(s: Song): string {
  return s.src || "kuwo";
}

export function fmtDuration(durSec: string | number): string {
  const s = Math.trunc(Number(durSec) || 0);
  if (s <= 0) return "-:-";
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

export function fmtTime(sec: number): string {
  if (!isFinite(sec) || sec < 0) sec = 0;
  const t = Math.floor(sec);
  return `${Math.floor(t / 60)}:${String(t % 60).padStart(2, "0")}`;
}

export function fmtDate(sec: number): string {
  if (!sec || sec <= 0) return "";
  const d = new Date(sec * 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

export function extFromUrl(link: string): string {
  const low = link.toLowerCase().split("?")[0];
  for (const ext of ["flac", "mp3", "m4a", "ogg", "wav", "ape"]) {
    if (low.endsWith("." + ext)) return ext;
  }
  return "";
}

export function sanitizeFilename(raw: string): string {
  return raw
    .replace(/[\\/:*?"<>|]/g, "_")
    .trim();
}

export function nameBase(name: string, artist: string, order: string): string {
  return order === "artist_name" ? `${artist} - ${name}` : `${name} - ${artist}`;
}

export function hasSize(s: Song): boolean {
  return !!s.sizetext && s.bytes > 0;
}

export function trialClip(s: Song): boolean {
  const d = Math.trunc(Number(s.duration) || 0);
  const b = s.bytes;
  if (d < 60 || b <= 0) return false;
  const minbps = ["flac", "wav", "ape"].includes(s.ext) ? 20000 : 5500;
  return b < d * minbps;
}

export function isPlayable(s: Song): boolean {
  return hasSize(s) && !trialClip(s);
}

export async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    const ta = document.createElement("textarea");
    ta.value = text;
    document.body.appendChild(ta);
    ta.select();
    document.execCommand("copy");
    ta.remove();
  }
}

export function matchFilter(s: Song, q: string): boolean {
  let query = q.trim();
  if (!query) return true;
  query = query.replace(/\u3000/g, " ");
  for (const word of query.split(" ")) {
    const one = word.trim();
    if (!one) continue;
    let field = "";
    let val = one;
    let k = one.indexOf(":");
    if (k < 0) k = one.indexOf("：");
    if (k > 0) {
      field = one.slice(0, k).toLowerCase();
      val = one.slice(k + 1);
    }
    let hay = `${s.name} ${s.artist} ${s.album}`;
    if (field === "歌手" || field === "artist") hay = s.artist;
    else if (field === "专辑" || field === "album") hay = s.album;
    else if (field === "歌名" || field === "name" || field === "title") hay = s.name;
    if (!hay.toLowerCase().includes(val.toLowerCase())) return false;
  }
  return true;
}
