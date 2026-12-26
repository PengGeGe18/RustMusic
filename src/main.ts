import "./style.css";
import {
  api,
  copyText,
  fmtDuration,
  fmtSize,
  hasSize,
  isPlayable,
  matchFilter,
  nameBase,
  onDlDone,
  onDlMsg,
  sanitizeFilename,
  songLabel,
  srcId,
  srcName,
  trialClip,
  type AppPaths,
  type CacheInfo,
  type Settings,
  type Song,
  type SourceInfo,
} from "./api";
import { PlayerBar, type PlayerHost } from "./player";
import { DownloadPanel, escapeHtml, type DownloadHost } from "./download";
import {
  showContextMenu,
  confirmDialog,
  hideContextMenu,
  isModalOpen,
  type CtxItem,
} from "./ui";
import { baseName, stripExt } from "./lyric";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { getCurrentWindow } from "@tauri-apps/api/window";

const $ = <T extends HTMLElement>(id: string): T => document.getElementById(id) as T;
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

// ==================== 全局状态 ====================
let settings: Settings;
let sources: SourceInfo[] = [];
let paths: AppPaths;
let outdir = "";
let defaultOutdir = "";
let version = "1.0.0";

let songs: Song[] = [];
let keptRows: Song[] = [];
let allRows: Song[] = [];
let searchHidden = 0;
let hiddenNoLink = 0;
let hiddenTrial = 0;
let searching = false;
let searchErr = "";
let retrying = false;
let showHidden = false;
let fmtItems: string[] = ["全部格式"];
let fmtPref = "";
let fmtProg = false;
let checked = new Set<number>();
let selected = new Set<number>();
let lastSelectedDataIdx = -1;
let sortCol = -1;
let sortAsc = true;
let filterText = "";
let viewRows: number[] = [];
let playRows: Song[] = [];
let busyValue = 0;
let busyTimer = 0;
let phaseTimer = 0;
let flashMsg = "";
let flashUntil = 0;
let dirty = false;
let persistTimer: number | undefined;
let streamBatch = "";
let streamRunning = false;
let streamTag = "";
let streamIndex = -1;
let streamSeq = 0;
let bar: PlayerBar;
let dlg: DownloadPanel;
let overlayClose: (() => void) | null = null;

const stateLbl = () => $<HTMLSpanElement>("stateLbl");

function setStatus(msg: string, flashMs = 0): void {
  if (flashMs > 0) {
    flashMsg = msg;
    flashUntil = Date.now() + flashMs;
  }
  stateLbl().textContent = msg;
}

function cacheDirNow(): string {
  const c = settings.cachedir?.trim();
  return c ? c : `${outdir}/试听缓存`;
}

function markDirty(): void {
  dirty = true;
  if (persistTimer) window.clearTimeout(persistTimer);
  persistTimer = window.setTimeout(() => {
    void persistNow();
  }, 600);
}

async function persistNow(): Promise<void> {
  if (!dirty || !settings) return;
  dirty = false;
  const s: Settings = {
    ...settings,
    lyric: $<HTMLInputElement>("chkLyric").checked,
    limit: clampInt(Number($<HTMLInputElement>("limitInput").value), 5, 50, 20),
    sources: pickedSourceSettings(),
    sourcesSet: true,
    fmt: fmtPref,
    volume: Math.round(bar ? bar.core.volume * 100 : settings.volume),
    loop: bar ? bar.core.loopMode : settings.loop,
    outdir,
  };
  try {
    settings = await api.saveSettings(s);
  } catch {
    /* 忽略写入失败 */
  }
}

function flushSettings(): void {
  if (dirty) void persistNow();
}

function clampInt(v: number, lo: number, hi: number, dflt: number): number {
  if (!isFinite(v)) return dflt;
  const n = Math.trunc(v);
  return Math.max(lo, Math.min(hi, n));
}

function pickedSourceSettings(): string[] {
  const out: string[] = [];
  document.querySelectorAll<HTMLInputElement>("#sourceChecks input[type=checkbox]").forEach((c) => {
    if (c.checked && !c.disabled) out.push(c.dataset.src || "");
  });
  return out.filter((x) => x !== "");
}

function pickedSources(): string[] {
  return pickedSourceSettings();
}

// ==================== 状态栏消息 / 忙碌条 ====================
function startBusy(): void {
  busyValue = 5;
  setBusy(5);
  if (busyTimer) window.clearInterval(busyTimer);
  busyTimer = window.setInterval(() => {
    if (!searching) return;
    busyValue += 9;
    if (busyValue > 92) busyValue = 5;
    setBusy(busyValue);
  }, 120);
}

function stopBusy(): void {
  if (busyTimer) window.clearInterval(busyTimer);
  busyTimer = 0;
  setBusy(100);
}

function setBusy(v: number): void {
  $<HTMLDivElement>("busyFill").style.width = `${v}%`;
}

// ==================== 渲染音源 / 目录 / 数量 ====================
function buildSourcesUi(): void {
  const box = $("sourceChecks");
  box.innerHTML = "";
  const saved = new Set(settings.sources);
  for (const s of sources) {
    if (s.id === "migu") continue; // 未移植音源不展示复选框（保持可用列表简洁）
    const lbl = document.createElement("label");
    lbl.className = "chk src-chk";
    lbl.title = s.desc;
    const cb = document.createElement("input");
    cb.type = "checkbox";
    cb.dataset.src = s.id;
    cb.disabled = !s.enabled;
    cb.checked = s.enabled && (!settings.sourcesSet || saved.has(s.id));
    cb.addEventListener("change", () => {
      settings.sources = pickedSourceSettings();
      settings.sourcesSet = true;
      markDirty();
      setStatus("音源勾选已记住（下次启动照旧）");
    });
    lbl.appendChild(cb);
    lbl.appendChild(document.createTextNode(` ${s.name}`));
    box.appendChild(lbl);
  }
}

function updateDirUi(): void {
  const el = $("dirLbl");
  el.textContent = outdir;
  el.title = outdir;
}

async function pickOutdir(): Promise<void> {
  const chosen = await openDialog({ directory: true, defaultPath: outdir, title: "选择输出目录" });
  if (chosen && typeof chosen === "string") {
    outdir = chosen;
    settings.outdir = outdir;
    updateDirUi();
    markDirty();
    setStatus(`输出目录已改为（已记住）：${outdir}`);
  }
}

// ==================== 格式过滤 ====================
function refreshFmtItems(): void {
  const base = baseRows();
  const set = new Set<string>();
  for (const r of base) set.add(r.ext ? r.ext.toLowerCase() : "未知");
  const sorted = Array.from(set).sort();
  fmtItems = ["全部格式", ...sorted];
  const sel = $<HTMLSelectElement>("fmtSelect");
  const cur = sel.selectedIndex > 0 ? sel.value : "";
  fmtProg = true;
  sel.innerHTML = "";
  for (const it of fmtItems) {
    const o = document.createElement("option");
    o.textContent = it;
    sel.appendChild(o);
  }
  let idx = 0;
  if (cur && fmtItems.includes(cur)) idx = fmtItems.indexOf(cur);
  else if (fmtPref) {
    const i = fmtItems.findIndex((x) => x.toLowerCase() === fmtPref.toLowerCase());
    if (i >= 0) idx = i;
  }
  sel.selectedIndex = idx;
  sel.disabled = fmtItems.length <= 1;
  fmtProg = false;
  updateDownloadCheckedTip();
}

function fmtWant(): string {
  const sel = $<HTMLSelectElement>("fmtSelect");
  if (sel.selectedIndex <= 0) return "";
  return sel.value.toLowerCase();
}

function fmtOk(s: Song): boolean {
  const want = fmtWant();
  if (want === "") return true;
  const e = s.ext ? s.ext.toLowerCase() : "未知";
  return e === want;
}

function updateDownloadCheckedTip(): void {
  const want = fmtWant();
  const btn = $<HTMLButtonElement>("btnDownloadChecked");
  btn.title = `下载勾选的行（当前格式过滤：${want === "" ? "全部格式" : want}）`;
}

function onFmtChanged(): void {
  if (fmtProg) return;
  const want = fmtWant();
  if (want !== fmtPref) {
    fmtPref = want;
    markDirty();
  }
  if (!searching && baseRows().length > 0) applyVisibility();
  if (want === "") {
    setStatus("格式：全部 —— 勾选的都会下");
  } else {
    const n = baseRows().filter(fmtOk).length;
    setStatus(`格式：只要 ${want} —— 搜到的 ${baseRows().length} 首里有 ${n} 首`);
  }
  updateDownloadCheckedTip();
  updateCount();
}

// ==================== 可见性 / 隐藏 ====================
function baseRows(): Song[] {
  return showHidden && allRows.length > 0 ? allRows : keptRows;
}

function recountHidden(): void {
  hiddenNoLink = 0;
  hiddenTrial = 0;
  for (const r of allRows) {
    if (!hasSize(r)) hiddenNoLink += 1;
    else if (trialClip(r)) hiddenTrial += 1;
  }
  searchHidden = hiddenNoLink + hiddenTrial;
}

function refreshRetryBtn(): void {
  $<HTMLButtonElement>("btnRetryHidden").disabled = !(searching === false && retrying === false && searchHidden > 0);
}

function applyVisibility(): void {
  const base = baseRows();
  songs = base.filter(fmtOk);
  checked.clear();
  selected.clear();
  lastSelectedDataIdx = -1;
  sortCol = -1;
  sortAsc = true;
  fillTable();
  updateCount();
  refreshRetryBtn();
  updateSelectedBtn();
}

// ==================== 表格 ====================
function fillTable(): void {
  const tbody = $("songBody");
  const rows: { idx: number; song: Song }[] = [];
  songs.forEach((song, i) => {
    if (matchFilter(song, filterText)) rows.push({ idx: i, song });
  });
  if (sortCol >= 0) {
    rows.sort((a, b) => {
      const va = sortValue(a.song, sortCol);
      const vb = sortValue(b.song, sortCol);
      let c: number;
      if (typeof va === "number" && typeof vb === "number") c = va - vb;
      else c = String(va).localeCompare(String(vb), "zh-CN");
      return sortAsc ? c : -c;
    });
  }
  viewRows = rows.map((r) => r.idx);
  let html = "";
  for (const { idx, song } of rows) {
    const cls = selected.has(idx) ? "selected" : "";
    html += `<tr data-idx="${idx}" class="${cls}">
      <td class="chk-cell"><input type="checkbox" class="row-chk" data-idx="${idx}" ${checked.has(idx) ? "checked" : ""} /></td>
      <td class="al name-cell"><span class="note-ico">♪</span>${escapeHtml(song.name)}</td>
      <td class="al">${escapeHtml(song.artist)}</td>
      <td class="al">${escapeHtml(song.album)}</td>
      <td>${fmtDuration(song.duration)}</td>
      <td>${escapeHtml(song.ext || "-")}</td>
      <td class="ar">${escapeHtml(song.sizetext)}</td>
      <td>${escapeHtml(srcName(srcId(song), sources))}</td>
    </tr>`;
  }
  tbody.innerHTML = html;
  $("tableEmpty").classList.toggle("hidden", rows.length > 0);
  // 表头复选框状态
  const th = $<HTMLInputElement>("thCheck");
  const visibleChecked = rows.filter((r) => checked.has(r.idx)).length;
  th.checked = rows.length > 0 && visibleChecked === rows.length;
  th.indeterminate = visibleChecked > 0 && visibleChecked < rows.length;
  updateSortIndicators();
}

function sortValue(s: Song, col: number): string | number {
  switch (col) {
    case 1:
      return s.name;
    case 2:
      return s.artist;
    case 3:
      return s.album;
    case 4:
      return Number(s.duration) || 0;
    case 5:
      return s.ext;
    case 6:
      return s.bytes || 0;
    case 7:
      return srcName(srcId(s), sources);
    default:
      return "";
  }
}

function updateSortIndicators(): void {
  document.querySelectorAll<HTMLTableCellElement>("#songTable th[data-col]").forEach((th) => {
    const c = Number(th.dataset.col);
    th.classList.toggle("sorted", c === sortCol);
    th.dataset.dir = c === sortCol ? (sortAsc ? "asc" : "desc") : "";
  });
}

function updateCount(): void {
  const visible = viewRows.length;
  const chkIdx = Array.from(checked).filter((i) => i >= 0 && i < songs.length);
  const c = chkIdx.length;
  let bytes = 0;
  for (const i of chkIdx) bytes += Math.max(0, songs[i].bytes || 0);
  const want = fmtWant();
  const fnote = filterText.trim() !== "" ? `（已筛选，原 ${songs.length} 首）` : "";
  let extra = "";
  if (want !== "") {
    const m = chkIdx.filter((i) => fmtOk(songs[i])).length;
    extra = `｜只要 ${want}：符合 ${m} 首`;
  }
  $("countLbl").textContent = `已选 ${c} / ${visible} 首${fnote} · 合计约 ${fmtSize(bytes)}${extra}`;
  $<HTMLButtonElement>("btnDownloadChecked").disabled = searching;
  // 同步表头复选框
  const th = $<HTMLInputElement>("thCheck");
  const visibleChecked = viewRows.filter((i) => checked.has(i)).length;
  th.checked = viewRows.length > 0 && visibleChecked === viewRows.length;
  th.indeterminate = visibleChecked > 0 && visibleChecked < viewRows.length;
}

function updateSelectedBtn(): void {
  $<HTMLButtonElement>("btnDownloadSelected").disabled = searching || selected.size === 0;
}

function refillKeepChecks(): void {
  const keep = new Set(checked);
  fillTable();
  checked = new Set(Array.from(keep).filter((i) => i >= 0 && i < songs.length));
  fillTable();
  updateCount();
}

function pickedChecked(): Song[] {
  return Array.from(checked)
    .sort((a, b) => a - b)
    .map((i) => songs[i])
    .filter((s) => !!s && fmtOk(s));
}

function pickedSelected(): Song[] {
  return Array.from(selected)
    .sort((a, b) => a - b)
    .map((i) => songs[i])
    .filter((s) => !!s && fmtOk(s));
}

function bindTable(): void {
  const tbody = $("songBody");
  tbody.addEventListener("change", (ev) => {
    const target = ev.target as HTMLInputElement;
    if (!target.classList.contains("row-chk")) return;
    const idx = Number(target.dataset.idx);
    if (target.checked) checked.add(idx);
    else checked.delete(idx);
    updateCount();
  });
  tbody.addEventListener("click", (ev) => {
    const target = ev.target as HTMLElement;
    if (target.classList.contains("row-chk")) return;
    const tr = target.closest("tr[data-idx]") as HTMLElement | null;
    if (!tr) {
      if (!(ev.ctrlKey || ev.metaKey || ev.shiftKey)) {
        selected.clear();
        lastSelectedDataIdx = -1;
        fillTable();
        updateSelectedBtn();
      }
      return;
    }
    const idx = Number(tr.dataset.idx);
    if (ev.shiftKey && lastSelectedDataIdx >= 0) {
      const a = viewRows.indexOf(lastSelectedDataIdx);
      const b = viewRows.indexOf(idx);
      if (a >= 0 && b >= 0) {
        const [lo, hi] = a < b ? [a, b] : [b, a];
        if (!(ev.ctrlKey || ev.metaKey)) selected.clear();
        for (let k = lo; k <= hi; k++) selected.add(viewRows[k]);
      }
    } else if (ev.ctrlKey || ev.metaKey) {
      if (selected.has(idx)) selected.delete(idx);
      else selected.add(idx);
      lastSelectedDataIdx = idx;
    } else {
      selected = new Set([idx]);
      lastSelectedDataIdx = idx;
    }
    fillTable();
    updateSelectedBtn();
  });
  tbody.addEventListener("dblclick", (ev) => {
    const target = ev.target as HTMLElement;
    if (target.classList.contains("row-chk")) return;
    const tr = target.closest("tr[data-idx]") as HTMLElement | null;
    if (!tr) return;
    playFrom(Number(tr.dataset.idx));
  });
  tbody.addEventListener("contextmenu", (ev) => {
    ev.preventDefault();
    const tr = (ev.target as HTMLElement).closest("tr[data-idx]") as HTMLElement | null;
    const dataIdx = tr ? Number(tr.dataset.idx) : -1;
    openSearchMenu(dataIdx, ev.clientX, ev.clientY);
  });
  tbody.addEventListener("keydown", (ev) => {
    if (ev.key === "Enter") {
      const tr = (ev.target as HTMLElement).closest("tr[data-idx]") as HTMLElement | null;
      if (tr) playFrom(Number(tr.dataset.idx));
    }
  });
  document.querySelectorAll<HTMLTableCellElement>("#songTable th[data-col]").forEach((th) => {
    const c = Number(th.dataset.col);
    if (c < 1) return;
    th.addEventListener("click", () => {
      if (sortCol === c) {
        if (sortAsc) sortAsc = false;
        else {
          sortCol = -1;
        }
      } else {
        sortCol = c;
        sortAsc = true;
      }
      fillTable();
    });
  });
  $<HTMLInputElement>("thCheck").addEventListener("change", (ev) => {
    const on = (ev.target as HTMLInputElement).checked;
    if (on) for (const i of viewRows) checked.add(i);
    else for (const i of viewRows) checked.delete(i);
    fillTable();
    updateCount();
  });
}

// ==================== 搜索 ====================
async function startSearch(): Promise<void> {
  if (searching) return;
  const kwInput = $<HTMLInputElement>("kwInput");
  const kw = kwInput.value.trim();
  if (!kw) {
    setStatus("请输入关键词，例如：周杰伦 晴天");
    return;
  }
  const srcs = pickedSources();
  if (srcs.length === 0) {
    setStatus("至少勾选一个音源");
    return;
  }
  let limit = Math.trunc(Number($<HTMLInputElement>("limitInput").value));
  if (!isFinite(limit) || limit < 1) limit = 20;
  limit = clampInt(limit, 5, 50, 20);

  searching = true;
  searchErr = "";
  searchHidden = 0;
  hiddenNoLink = 0;
  hiddenTrial = 0;
  retrying = false;
  songs = [];
  keptRows = [];
  allRows = [];
  checked = new Set();
  selected = new Set();
  sortCol = -1;
  fillTable();
  updateCount();
  updateSelectedBtn();
  refreshRetryBtn();
  $<HTMLButtonElement>("btnSearch").disabled = true;
  $<HTMLButtonElement>("btnDownloadChecked").disabled = true;
  $("countLbl").textContent = "已选 0 / 0 首";
  setStatus(`正在搜索「${kw}」（音源：${srcs.join("、")}）…`);
  startBusy();

  // 阶段 A：每个音源一路并发，返回即追加显示
  const rowsA: Song[] = [];
  let shownA = -1;
  await Promise.all(
    srcs.map(async (src) => {
      try {
        const rows = await api.searchSource(src, kw, limit);
        setStatus(`音源 ${src} 返回 ${rows.length} 条…`);
        rowsA.push(...rows);
        if (rowsA.length !== shownA) {
          shownA = rowsA.length;
          songs = rowsA.slice();
          checked.clear();
          selected.clear();
          fillTable();
          updateCount();
          setStatus(`已搜到 ${rowsA.length} 首，正在等其余音源…`);
        }
      } catch (e) {
        searchErr = String(e);
        setStatus(`搜索出错：${searchErr}`);
      }
    }),
  );

  // 阶段 B：补直链/体积信息
  await startPhaseB(rowsA);
}

async function startPhaseB(rowsA: Song[]): Promise<void> {
  const total = rowsA.length;
  if (total === 0) {
    finishSearch([]);
    return;
  }
  const k = Math.min(12, total);
  setStatus(`已搜到 ${total} 首，正在逐首取无损直链（${k} 路并行）…`);
  const t0 = Date.now();
  if (phaseTimer) window.clearInterval(phaseTimer);
  phaseTimer = window.setInterval(() => {
    if (!searching) return;
    const t = Math.floor((Date.now() - t0) / 1000);
    setStatus(`已搜到 ${total} 首，正在逐首取无损直链（${k} 路并行，已等 ${t}s）…`);
  }, 1000);
  let probed: Song[] = rowsA;
  try {
    probed = await api.probeRows(rowsA, 15000);
  } catch {
    probed = rowsA;
  }
  if (phaseTimer) window.clearInterval(phaseTimer);
  phaseTimer = 0;
  allRows = probed;
  keptRows = probed.filter(isPlayable);
  recountHidden();
  finishSearch(keptRows);
}

function finishSearch(rows: Song[]): void {
  searching = false;
  if (phaseTimer) window.clearInterval(phaseTimer);
  phaseTimer = 0;
  keptRows = rows;
  if (allRows.length === 0) allRows = rows;
  applyVisibility();
  refreshFmtItems();
  $<HTMLButtonElement>("btnSearch").disabled = false;
  stopBusy();
  const hiddenNote = searchHidden > 0 ? `；另 ${searchHidden} 首已隐藏（无直链 ${hiddenNoLink} / 试听片段 ${hiddenTrial}）` : "";
  if (rows.length > 0) {
    setStatus(`搜索完成：${rows.length} 首（默认不勾选）${hiddenNote}`);
  } else if (searchErr !== "") {
    setStatus(`搜索失败：${searchErr}`);
  } else if (searchHidden > 0) {
    setStatus(`搜到 ${searchHidden} 首，但都没拿到完整直链（无直链 ${hiddenNoLink} / 试听片段 ${hiddenTrial}）—— 已全部隐藏`);
  } else {
    setStatus("没搜到结果（接口可能被限流，或关键词无匹配）");
  }
  refreshRetryBtn();
}

async function retryHidden(): Promise<void> {
  if (searching || retrying) return;
  const hidden = allRows.filter((r) => !isPlayable(r));
  if (hidden.length === 0) {
    setStatus("没有被隐藏的歌，不用重试");
    return;
  }
  retrying = true;
  refreshRetryBtn();
  const k = Math.min(12, hidden.length);
  setStatus(`正在重试 ${hidden.length} 首被隐藏的歌（${k} 路并行）…`);
  let probed: Song[] = hidden;
  try {
    probed = await api.probeRows(hidden.map((r) => ({ ...r })), 15000);
  } catch {
    probed = hidden;
  }
  let fixed = 0;
  for (const rr of probed) {
    const key = `${songLabel(rr)}||${srcId(rr)}`;
    const match = allRows.find((r) => `${songLabel(r)}||${srcId(r)}` === key);
    if (!match) continue;
    const before = isPlayable(match);
    match.ext = rr.ext;
    match.sizetext = rr.sizetext;
    match.bytes = rr.bytes;
    match.url = rr.url;
    if (!before && isPlayable(match)) fixed += 1;
  }
  keptRows = allRows.filter(isPlayable);
  recountHidden();
  retrying = false;
  applyVisibility();
  refreshFmtItems();
  let msg = `重试完成：新增 ${fixed} 首可下载`;
  if (searchHidden > 0) {
    msg += `；仍有 ${searchHidden} 首被隐藏（无直链 ${hiddenNoLink} / 试听片段 ${hiddenTrial}）`;
  }
  setStatus(msg);
  refreshRetryBtn();
}

// ==================== 搜索表右键菜单 ====================
function openSearchMenu(dataIdx: number, x: number, y: number): void {
  const hasRow = dataIdx >= 0 && dataIdx < songs.length;
  const song = hasRow ? songs[dataIdx] : null;
  const c = checked.size;
  const want = fmtWant();
  const m = Array.from(checked).filter((i) => songs[i] && fmtOk(songs[i])).length;
  const items: CtxItem[] = [];
  if (hasRow) {
    items.push({ label: "播放（边下边播）", id: "playrow" });
    items.push({ label: "下载这一首", id: "dlrow" });
    items.push({ label: "只下这一首的歌词", id: "lyricrow" });
    items.push({ label: `复制「歌名 - 歌手」`, id: "copy" });
  }
  if (c > 0) {
    items.push({
      label: want === "" ? `下载勾选的 ${c} 首` : `下载勾选的 ${m} / ${c} 首（只要 ${want}）`,
      id: "dlchecked",
    });
    items.push({ label: `只下勾选的 ${c} 首歌词`, id: "lyricchecked" });
  }
  items.push({ sep: true });
  items.push({ label: "全选", id: "all" });
  items.push({ label: "全不选", id: "none" });
  items.push({ sep: true });
  items.push({ label: "在资源管理器里定位", id: "reveal" });
  items.push({ label: "删除本地文件…", id: "delfile" });
  items.push({ label: "打开下载目录", id: "open" });
  showContextMenu(items, x, y, (id) => {
    void onSearchMenu(id, song);
  });
}

async function onSearchMenu(id: string, song: Song | null): Promise<void> {
  if (id === "playrow") {
    if (song) playFrom(songs.indexOf(song));
  } else if (id === "dlrow") {
    if (song) await dlg.startDownload([song]);
  } else if (id === "lyricrow") {
    if (song) await dlg.openLyricOnly([song]);
  } else if (id === "copy") {
    if (!song) return;
    const label = songLabel(song);
    await copyText(label);
    setStatus(`已复制：${label}`);
  } else if (id === "dlchecked") {
    await onDownloadChecked();
  } else if (id === "lyricchecked") {
    const jobs = pickedChecked();
    if (jobs.length === 0) {
      setStatus("先勾选（或右键选中）要下歌词的歌曲");
      return;
    }
    await dlg.openLyricOnly(jobs);
  } else if (id === "all") {
    for (const i of viewRows) checked.add(i);
    fillTable();
    updateCount();
  } else if (id === "none") {
    checked.clear();
    fillTable();
    updateCount();
  } else if (id === "reveal") {
    if (!song) return;
    const label = songLabel(song);
    const p = await api.findLocal(song, outdir);
    if (!p) {
      setStatus(`本地还没有这首（${label}）-> 先下载它 `);
      return;
    }
    const ok = await api.revealInFolder(p);
    setStatus(ok ? `已在资源管理器里定位：${p}` : `定位失败：${p}`);
  } else if (id === "delfile") {
    if (!song) return;
    const label = songLabel(song);
    const p = await api.findLocal(song, outdir);
    if (!p) {
      setStatus(`本地还没有这首，没东西可删（${label}）`);
      return;
    }
    const ok = await confirmDialog({
      title: "删除本地文件",
      lines: [
        "要删掉这一首的本地文件吗？",
        label,
        p,
        "（只删音频，不动同名 .lrc 歌词；不进回收站，删了就没了）",
      ],
      okText: "删除",
      danger: true,
    });
    if (!ok) return;
    const n = await api.deleteFiles([p]);
    if (n > 0) setStatus(`已删除：${p}`);
    else setStatus(`删除失败：${p}（若正在播放它 -> 先切到别的歌再删）`);
  } else if (id === "open") {
    const ok = await api.openFolder(outdir);
    if (!ok) setStatus(`打开目录失败：${outdir}`);
  }
}

// ==================== 下载按钮 ====================
async function onDownloadChecked(): Promise<void> {
  const jobs = pickedChecked();
  const want = fmtWant();
  if (jobs.length === 0 && checked.size > 0 && want !== "") {
    setStatus(`勾选的 ${checked.size} 首都不是 ${want} —— 换格式，或切回「全部格式」`);
    return;
  }
  await dlg.startDownload(jobs);
}

async function onDownloadSelected(): Promise<void> {
  const jobs = pickedSelected();
  const want = fmtWant();
  if (jobs.length === 0 && selected.size > 0 && want !== "") {
    setStatus(`选中的 ${selected.size} 首都不是 ${want} —— 换格式，或切回「全部格式」`);
    return;
  }
  await dlg.startDownload(jobs);
}

// ==================== 播放联动 ====================
async function playFrom(dataIdx: number): Promise<void> {
  if (dataIdx < 0 || dataIdx >= songs.length) return;
  const song = songs[dataIdx];
  if (searching) {
    setStatus(
      `搜索还在补直链：先只播这首「${songLabel(song)}」（边下边播，没直链的会失败）；搜索完成后再双击可播整表`,
      5000,
    );
    await playTable([song], 0);
    return;
  }
  const rows = songs.slice();
  const start = dataIdx;
  await playTable(rows, start);
}

async function playTable(rows: Song[], start: number): Promise<void> {
  if (rows.length === 0 || start < 0 || start >= rows.length) return;
  const okDir = await api.ensureDir(outdir);
  if (!okDir) {
    setStatus(`无法创建输出目录：${outdir}`);
    return;
  }
  let locals: string[] = rows.map(() => "");
  try {
    locals = await api.resolveLocals(rows, outdir, cacheDirNow());
  } catch {
    locals = rows.map(() => "");
  }
  const tags = rows.map((s) => sanitizeFilename(nameBase(s.name, s.artist, settings.nameorder)));
  playRows = rows.slice();
  const ok = bar.playTable(rows, start, locals, outdir, tags);
  if (ok) {
    setStatus(`播放：${songLabel(rows[start])}（表里共 ${rows.length} 首）`);
  } else {
    setStatus("打不开这首音频（文件坏了？或本机没有可用的音频设备）");
  }
}

async function syncLocals(): Promise<void> {
  try {
    const locals = await api.resolveLocals(playRows, outdir, cacheDirNow());
    bar.setLocals(locals);
  } catch {
    /* ignore */
  }
}

async function startStream(index: number): Promise<void> {
  await api.ensureDir(outdir);
  const cache = cacheDirNow();
  const okCache = await api.ensureDir(cache);
  if (!okCache) {
    setStatus(`无法创建试听缓存目录：${cache}`);
    return;
  }
  const one = playRows[index];
  if (!one) return;
  const tag = songLabel(one);
  if (bar.queueLocal(index) !== "") return;
  if (streamRunning && streamTag === tag) return;
  if (dlg.isDownloading() && !dlg.paused) {
    const busyMatch = dlg.jobs.some((j, k) => {
      const st = dlg.status[k] || "";
      return songLabel(j) === tag && !(st.includes("完成") || st.includes("失败") || st.includes("取消"));
    });
    if (busyMatch) {
      setStatus("这首正在下载窗口里下着 —— 先别听（等它下完再点一次即可）");
      bar.core.failStream("这首正在下载窗口里下载中");
      return;
    }
  }
  streamTag = tag;
  streamIndex = index;
  streamRunning = true;
  streamSeq += 1;
  streamBatch = `stream-${Date.now()}-${streamSeq}`;
  setStatus(`边下边播：${tag}（正在下载，边下边听）`);
  try {
    await api.startDownload(streamBatch, [{ idx: 0, song: one }], cache, ["lyric"]);
  } catch (e) {
    streamRunning = false;
    bar.core.failStream(String(e));
    setStatus(`边下边播失败：${String(e)}`);
  }
}

async function handleStreamMsg(m: { kind: string; text: string; got: number; total: number }): Promise<void> {
  const kind = m.kind;
  const stale = bar.core.index !== streamIndex;
  if (kind === "start") {
    if (!stale && m.text) bar.core.beginStream(m.text);
  } else if (kind === "progress") {
    if (!stale) bar.fillStream(m.got, m.total);
  } else if (kind === "done") {
    if (stale) {
      streamRunning = false;
      streamBatch = "";
      await syncLocals();
      return;
    }
    let path = m.text;
    if (baseName(path).startsWith("@")) {
      const pos = bar.core.streamPauseForRename();
      let fin = path;
      try {
        fin = await api.promoteStream(path, outdir);
      } catch {
        fin = path;
      }
      if (fin !== path) {
        bar.core.streamSwitched(fin, pos);
        path = fin;
      }
    }
    bar.core.finishStream(path);
    streamRunning = false;
    streamBatch = "";
    await syncLocals();
    setStatus(`整首下载完成：${streamTag}（可以随便拖了）`, 3000);
  } else if (kind === "fail") {
    if (!stale) bar.core.failStream(m.text);
    streamRunning = false;
    streamBatch = "";
    setStatus(`这首的下载没成功：${m.text}`);
  }
}

// ==================== 设置 / 关于 弹层 ====================
function openOverlay(build: (card: HTMLElement, close: () => void) => void, width: number): void {
  const host = $("overlayHost");
  host.innerHTML = "";
  const scrim = document.createElement("div");
  scrim.className = "modal-scrim";
  const card = document.createElement("div");
  card.className = "overlay-card";
  card.style.width = `${width}px`;
  scrim.appendChild(card);
  host.appendChild(scrim);
  const close = () => {
    host.innerHTML = "";
    overlayClose = null;
  };
  overlayClose = close;
  scrim.addEventListener("mousedown", (ev) => {
    if (ev.target === scrim) close();
  });
  build(card, close);
}

async function openSettings(): Promise<void> {
  if (isModalOpen()) return;
  const dataDir = paths.dataDir;
  const storePath = `${dataDir}/settings.json`;
  const defaultCache = cacheDirNow();
  let cur: Settings;
  try {
    cur = await api.getSettings();
  } catch {
    cur = settings;
  }
  let cacheShown = cur.cachedir?.trim() ? cur.cachedir : defaultCache;
  let cacheInfo: CacheInfo = { size: 0, sizeText: "0 B", exists: false };
  try {
    cacheInfo = await api.cacheInfo(cacheShown);
  } catch {
    /* ignore */
  }

  openOverlay((card, close) => {
    card.innerHTML = `
      <div class="overlay-head">
        <span class="overlay-title">设置</span>
        <button class="overlay-x" title="关闭">✕</button>
      </div>
      <div class="overlay-body">
        <div class="set-row">
          <label class="set-lbl grow">并行下载线程数（多首歌同时下）</label>
          <input id="setWorkers" class="spin" type="number" min="1" max="16" step="1" value="${cur.workers}" title="同时下几首：1–16。太大只会互相抢带宽，还可能被服务端限流" />
        </div>
        <label class="chk"><input id="setLyric" type="checkbox" ${cur.lyric ? "checked" : ""}/> 默认同时保存歌词（.lrc）</label>
        <div class="set-row">
          <label class="set-lbl">下载文件名顺序</label>
          <select id="setNameOrder" class="combo" title="对新下载生效；已下载的文件可用右边的「批量改名」">
            <option value="name_artist">歌名 - 歌手</option>
            <option value="artist_name">歌手 - 歌名</option>
          </select>
          <button id="setBatchRename" class="btn dark sm" title="把历史记录里的已下载文件改成上面选的顺序（同名 .lrc / .lrcx 一起改）">批量改名…</button>
        </div>
        <div class="set-row">
          <label class="set-lbl">界面字号（重启后生效）</label>
          <select id="setFontScale" class="combo" title="实际字号 = 系统缩放 × 这里的比例；改完重启应用生效">
            <option value="90">小（90%）</option>
            <option value="100">标准（100%）</option>
            <option value="115">大（115%）</option>
          </select>
        </div>
        <div class="set-note">系统缩放：${Math.round((window.devicePixelRatio || 1) * 100)}%（自动跟随；上面选的是相对系统的倍数）</div>
        <div class="set-row">
          <label class="set-lbl">歌词保存方式</label>
          <select id="setLyricMode" class="combo wide" title="网易云 / 酷我支持译文；其它源没有译文时按原文保存">
            <option value="both">双语（原文 + 译文）</option>
            <option value="orig">只要原文</option>
            <option value="trans">只要译文</option>
          </select>
        </div>
        <div class="set-lbl block">试听缓存目录（边下边播的文件放这里，和手动下载分开）</div>
        <div class="set-row cache-row">
          <input id="setCacheDir" class="text-input grow" value="${escapeAttr(cur.cachedir || defaultCache)}" title="留空 = 跟随输出目录下的 试听缓存；也可以选别的目录" />
          <button id="setCachePick" class="btn dark sm">选择…</button>
          <button id="setCacheDefault" class="btn dark sm">默认</button>
          <button id="setCacheOpen" class="btn dark sm" title="在文件管理器里打开当前缓存目录">打开</button>
          <button id="setCacheClear" class="btn dark sm" title="删除缓存目录里的文件（不动手动下载目录）">清空</button>
        </div>
        <div id="setCacheInfo" class="set-note">当前缓存占用：${cacheInfo.sizeText}</div>
        <div class="set-note wrap">默认缓存目录：${escapeHtml(defaultCache)}</div>
        <div class="set-note wrap">配置文件：${escapeHtml(storePath)}</div>
        <div id="setNote" class="set-note">线程数对下一次开始下载生效（正在下的那批不动）</div>
      </div>
      <div class="overlay-foot">
        <button id="setReset" class="btn dark">恢复默认</button>
        <span class="spacer"></span>
        <button id="setCancel" class="btn dark">取消</button>
        <button id="setSave" class="btn primary">保存</button>
      </div>`;
    const noteEl = card.querySelector<HTMLElement>("#setNote")!;
    const cacheInfoEl = card.querySelector<HTMLElement>("#setCacheInfo")!;
    const cacheInput = card.querySelector<HTMLInputElement>("#setCacheDir")!;
    card.querySelector<HTMLSelectElement>("#setNameOrder")!.value = cur.nameorder === "artist_name" ? "artist_name" : "name_artist";
    const fsSel = card.querySelector<HTMLSelectElement>("#setFontScale")!;
    fsSel.value = cur.fontscale <= 95 ? "90" : cur.fontscale >= 108 ? "115" : "100";
    card.querySelector<HTMLSelectElement>("#setLyricMode")!.value = ["both", "orig", "trans"].includes(cur.lyricmode) ? cur.lyricmode : "both";
    const note = (msg: string) => {
      noteEl.textContent = msg;
    };
    card.querySelector(".overlay-x")!.addEventListener("click", close);
    card.querySelector("#setCancel")!.addEventListener("click", close);
    card.querySelector("#setCachePick")!.addEventListener("click", async () => {
      const chosen = await openDialog({ directory: true, defaultPath: cacheInput.value, title: "选择试听缓存目录" });
      if (chosen && typeof chosen === "string") {
        cacheInput.value = chosen;
        note(`缓存目录已选：${chosen}（点「保存」才写盘）`);
      }
    });
    card.querySelector("#setCacheDefault")!.addEventListener("click", () => {
      cacheInput.value = defaultCache;
      cacheInfoEl.textContent = "当前缓存占用：计算中…";
      void api.cacheInfo(defaultCache).then((ci) => {
        cacheInfoEl.textContent = `当前缓存占用：${ci.sizeText}`;
      });
      note("已填回默认缓存目录（点「保存」才写盘）");
    });
    card.querySelector("#setCacheOpen")!.addEventListener("click", async () => {
      const d = cacheInput.value.trim() || defaultCache;
      const ok = await api.openFolder(d);
      if (!ok) note(`打开缓存目录失败（可能还不存在）：${d}`);
    });
    card.querySelector("#setCacheClear")!.addEventListener("click", async () => {
      const d = cacheInput.value.trim() || defaultCache;
      const ci = await api.cacheInfo(d);
      const ok = await confirmDialog({
        title: "清空试听缓存",
        lines: ["会删除缓存目录里的文件（含歌词），不动手动下载目录。", d, `当前占用：${ci.sizeText}`],
        okText: "清空",
        danger: true,
      });
      if (!ok) return;
      const n = await api.clearCache(d);
      const ci2 = await api.cacheInfo(d);
      cacheInfoEl.textContent = `当前缓存占用：${ci2.sizeText}`;
      note(`已清空 ${n} 个缓存文件`);
    });
    card.querySelector("#setReset")!.addEventListener("click", () => {
      card.querySelector<HTMLInputElement>("#setWorkers")!.value = "4";
      card.querySelector<HTMLInputElement>("#setLyric")!.checked = true;
      card.querySelector<HTMLSelectElement>("#setNameOrder")!.value = "name_artist";
      card.querySelector<HTMLSelectElement>("#setFontScale")!.value = "100";
      card.querySelector<HTMLSelectElement>("#setLyricMode")!.value = "both";
      cacheInput.value = defaultCache;
      note("已填回默认值（点「保存」才写盘）");
    });
    card.querySelector("#setBatchRename")!.addEventListener("click", async () => {
      const sel = card.querySelector<HTMLSelectElement>("#setNameOrder")!;
      const order = sel.value === "artist_name" ? "artist_name" : "name_artist";
      const want = order === "artist_name" ? "歌手 - 歌名" : "歌名 - 歌手";
      const ok = await confirmDialog({
        title: "批量改名",
        lines: [
          `把下载历史里记录、且文件还在的音频改成：${want}。`,
          "同名 .lrc / .lrcx 一起改；目标已存在 / 找不到文件的会跳过。",
          "只改文件名，不重新下载、不动内容。",
        ],
        okText: "开始改名",
      });
      if (!ok) return;
      const r = await api.historyRename(order);
      note(`批量改名完成：成功 ${r.ok} 个，跳过 ${r.skip} 个`);
    });
    card.querySelector("#setSave")!.addEventListener("click", async () => {
      const workers = clampInt(Number(card.querySelector<HTMLInputElement>("#setWorkers")!.value), 1, 16, 4);
      const lyric = card.querySelector<HTMLInputElement>("#setLyric")!.checked;
      let cd = cacheInput.value.trim();
      if (cd === defaultCache) cd = "";
      const nameorder = card.querySelector<HTMLSelectElement>("#setNameOrder")!.value === "artist_name" ? "artist_name" : "name_artist";
      const fontscale = clampInt(Number(card.querySelector<HTMLSelectElement>("#setFontScale")!.value), 80, 120, 100);
      const lyricmode = card.querySelector<HTMLSelectElement>("#setLyricMode")!.value;
      const next: Settings = {
        ...(await api.getSettings()),
        workers,
        lyric,
        cachedir: cd,
        nameorder,
        fontscale,
        lyricmode: ["both", "orig", "trans"].includes(lyricmode) ? lyricmode : "both",
      };
      try {
        settings = await api.saveSettings(next);
      } catch {
        note(`保存失败（目录不可写？）：${storePath}`);
        return;
      }
      $<HTMLInputElement>("chkLyric").checked = settings.lyric;
      close();
      setStatus(
        `设置已保存：并行 ${settings.workers} 线程${settings.lyric ? "，默认带歌词" : ""}；试听缓存：${cacheDirNow()}`,
      );
    });
  }, 620);
}

async function openAbout(): Promise<void> {
  if (isModalOpen()) return;
  openOverlay((card, close) => {
    card.innerHTML = `
      <div class="overlay-head">
        <span class="overlay-title">关于 RustMusic 音乐下载器</span>
        <button class="overlay-x" title="关闭">✕</button>
      </div>
      <div class="overlay-body about-body">
        <div class="about-head">
          <img class="about-icon" src="/icon.png" alt="" />
          <div>
            <div class="about-name">RustMusic 音乐下载器</div>
            <div class="about-sub">v${escapeHtml(version)} · Apache-2.0 许可 · 搜索 / 试听 / 下载 / 播放</div>
          </div>
        </div>
        <hr />
        <div class="about-sec">致谢（这份工具的每一块都不是凭空来的）</div>
        <div class="about-text">· 原项目 LenoMusic（cheng8214）—— 音源接口、下载引擎与界面交互的来源<br/>· 相关榜单和数据接口来源于网络<br/>· 酷我 / 网易云 / QQ音乐 / 酷狗 的公开接口，以及公开的第三方聚合接口 —— 数据来源<br/>· 使用 Rust + Tauri 2.0 重写：Rust 原生后端 + 静态前端，无需单独安装 Node.js</div>
        <hr />
        <div class="about-sec">免责声明</div>
        <div class="about-text">· 本工具只做一件事：按你的要求，从各音乐平台的网页端 / 移动端接口取直链，保存到你自己的磁盘。<br/>· 不提供任何内容分发，软件本身不含任何音频；下载内容的版权归各平台与权利人所有。<br/>· 请仅用于个人学习、试听与已购内容的备份，并在 24 小时内删除。<br/>· 请遵守各平台的服务条款、勿用于商业用途；因使用本工具产生的后果由使用者自行承担。<br/>· 若权利人认为本工具不妥，请联系作者删除。</div>
        <hr />
        <div class="about-links">
          <button class="link-btn" data-url="https://github.com/cheng8214/LenoMusic">原项目 LenoMusic（GitHub）</button>
        </div>
      </div>
      <div class="overlay-foot"><span class="spacer"></span><button id="aboutClose" class="btn primary">关闭</button></div>`;
    card.querySelector(".overlay-x")!.addEventListener("click", close);
    card.querySelector("#aboutClose")!.addEventListener("click", close);
    card.querySelectorAll<HTMLButtonElement>(".link-btn").forEach((b) => {
      b.addEventListener("click", async () => {
        const ok = await api.openUrl(b.dataset.url || "");
        if (!ok) setStatus("打不开链接（系统没有可用浏览器？）");
      });
    });
    setStatus("关于：版本 / 致谢 / 免责声明");
  }, 580);
}

function escapeAttr(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");
}

// ==================== 事件绑定 ====================
function bindUi(): void {
  $("tbDownload").addEventListener("click", () => {
    void (async () => {
      await dlg.startDownload(pickedChecked());
    })();
  });
  $("tbSettings").addEventListener("click", () => {
    void openSettings();
  });
  $("tbAbout").addEventListener("click", () => {
    void openAbout();
  });
  $<HTMLInputElement>("kwInput").addEventListener("keydown", (ev) => {
    if (ev.key === "Enter") void startSearch();
  });
  $("btnSearch").addEventListener("click", () => {
    void startSearch();
  });
  $<HTMLSelectElement>("fmtSelect").addEventListener("change", onFmtChanged);
  $<HTMLInputElement>("chkShowHidden").addEventListener("change", (ev) => {
    showHidden = (ev.target as HTMLInputElement).checked;
    if (searching) return;
    if (allRows.length === 0 && keptRows.length === 0) return;
    applyVisibility();
    const hid = allRows.length - keptRows.length;
    if (showHidden) {
      setStatus(`显示全部 ${songs.length} 首（其中 ${hid} 首没拿到完整直链/只有试听片段，下载多半会失败）`);
    } else {
      setStatus(`已隐藏 ${hid} 首没拿到完整直链/只有试听片段的歌`);
    }
  });
  $("btnRetryHidden").addEventListener("click", () => {
    void retryHidden();
  });
  $<HTMLInputElement>("limitInput").addEventListener("change", (ev) => {
    const el = ev.target as HTMLInputElement;
    el.value = String(clampInt(Number(el.value), 5, 50, 20));
    markDirty();
  });
  $("btnPickDir").addEventListener("click", () => {
    void pickOutdir();
  });
  $("btnDownloadChecked").addEventListener("click", () => {
    void onDownloadChecked();
  });
  $("btnDownloadSelected").addEventListener("click", () => {
    void onDownloadSelected();
  });
  $<HTMLInputElement>("chkLyric").addEventListener("change", (ev) => {
    const on = (ev.target as HTMLInputElement).checked;
    settings.lyric = on;
    markDirty();
    setStatus(
      on ? "下载时将同时保存 .lrc 歌词（已记住）" : "下载时不再保存歌词（已记住；右键菜单仍可单独下歌词）",
    );
  });
  $("btnCheckAll").addEventListener("click", () => {
    for (const i of viewRows) checked.add(i);
    fillTable();
    updateCount();
  });
  $("btnUncheckAll").addEventListener("click", () => {
    checked.clear();
    fillTable();
    updateCount();
  });
  $<HTMLInputElement>("filterInput").addEventListener("input", (ev) => {
    filterText = (ev.target as HTMLInputElement).value;
    refillKeepChecks();
  });
  $("btnClearFilter").addEventListener("click", () => {
    $<HTMLInputElement>("filterInput").value = "";
    filterText = "";
    refillKeepChecks();
  });
  document.addEventListener("keydown", (ev) => {
    if (ev.key !== "Escape") return;
    if (isModalOpen()) {
      if (overlayClose) {
        overlayClose();
        ev.preventDefault();
      }
      return;
    }
    if (!document.getElementById("ctxMenu")!.classList.contains("hidden")) {
      hideContextMenu();
      ev.preventDefault();
      return;
    }
    if (bar.isPopOpen()) {
      bar.onEscape();
      ev.preventDefault();
      return;
    }
    if (dlg.open) {
      dlg.close();
      ev.preventDefault();
      return;
    }
    if (dlg.isDownloading()) {
      setStatus("还有下载在跑 —— 先在下载窗口点「取消」（或关掉它）再退出，免得留下半截文件");
      return;
    }
    flushSettings();
    bar.shutdown();
    void getCurrentWindow().close();
  });
}

// ==================== 启动 ====================
async function boot(): Promise<void> {
  try {
    version = await api.appVersion();
    $("tbVersion").textContent = `v${version}`;
  } catch {
    /* ignore */
  }
  sources = await api.getSources();
  paths = await api.appPaths();
  settings = await api.getSettings();
  outdir = settings.outdir?.trim() ? settings.outdir : paths.defaultOutdir;
  defaultOutdir = paths.defaultOutdir;
  fmtPref = settings.fmt || "";

  // 应用界面缩放（重启后生效）
  const scale = clampInt(settings.fontscale, 80, 120, 100) / 100;
  $("app").style.zoom = String(scale);

  buildSourcesUi();
  updateDirUi();
  $<HTMLInputElement>("limitInput").value = String(clampInt(settings.limit, 5, 50, 20));
  $<HTMLInputElement>("chkLyric").checked = settings.lyric;

  const dlHost: DownloadHost = {
    setStatus: (msg) => setStatus(msg),
    getOutdir: () => outdir,
    getWorkers: () => settings.workers,
    getLyricFlag: () => $<HTMLInputElement>("chkLyric").checked,
  };
  dlg = new DownloadPanel(dlHost);

  const playerHost: PlayerHost = {
    setStatus: (msg, flashMs) => setStatus(msg, flashMs || 0),
    getOutdir: () => outdir,
    getCacheDir: () => cacheDirNow(),
    requestStream: (index) => {
      void startStream(index);
    },
    isSearching: () => searching,
    onLyricFetch: async (tag) => {
      await api.ensureDir(cacheDirNow());
      const row = playRows.find(
        (r) => sanitizeFilename(nameBase(r.name, r.artist, settings.nameorder)) === tag,
      );
      if (row) {
        setStatus(`去下这首的歌词：${songLabel(row)}`);
        await dlg.openLyricOnly([row]);
      } else {
        setStatus(`这首不在搜索结果里（${tag}）-> 到搜索结果里右键「下载歌词」`);
      }
    },
    onClearQueueRows: () => {
      playRows = [];
    },
    onStateChange: () => {
      markDirty();
    },
  };
  bar = new PlayerBar(playerHost);
  bar.setVolumePct(settings.volume);
  bar.setLoopMode(settings.loop);

  bindTable();
  bindUi();
  refreshFmtItems();
  updateCount();
  updateSelectedBtn();
  refreshRetryBtn();
  setStatus(`就绪（并行 ${settings.workers} 线程；标题栏右上「下载 / 设置」两个图标）`);

  // 下载事件总线：播放器流任务走这里，下载面板任务走 DownloadPanel 自己的监听
  void onDlMsg((m) => {
    if (streamBatch && m.batchId === streamBatch) {
      void handleStreamMsg(m);
    }
  });
  void onDlDone((bid) => {
    if (streamBatch && bid === streamBatch) {
      streamRunning = false;
      streamBatch = "";
    }
  });

  // 120ms 主循环
  window.setInterval(() => {
    try {
      bar.onTick();
      if (flashUntil > 0) {
        if (Date.now() < flashUntil) stateLbl().textContent = flashMsg;
        else flashUntil = 0;
      }
    } catch (e) {
      setStatus(`刷新出错：${String(e)}`);
    }
  }, 120);

  // 退出前拦截：还有下载在跑时不允许关闭
  try {
    await getCurrentWindow().onCloseRequested((ev) => {
      if (dlg.isDownloading()) {
        ev.preventDefault();
        setStatus("还有下载在跑 —— 先在下载窗口点「取消」（或关掉它）再退出，免得留下半截文件");
        return;
      }
      flushSettings();
      bar.shutdown();
    });
  } catch {
    /* 测试环境无 Tauri 窗口时忽略 */
  }
  void defaultOutdir;
  void sleep;
  void stripExt;
}

void boot();
