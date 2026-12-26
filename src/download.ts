import {
  api,
  copyText,
  onDlDone,
  onDlMsg,
  fmtDate,
  fmtSize,
  songLabel,
  type DownloadedFile,
  type HistoryItem,
  type Song,
} from "./api";
import { showContextMenu, confirmDialog, type CtxItem } from "./ui";

export interface DownloadHost {
  setStatus(msg: string): void;
  getOutdir(): string;
  getWorkers(): number;
  getLyricFlag(): boolean;
}

function istaskdone(status: string): boolean {
  return status.includes("完成") || status.includes("失败") || status.includes("取消");
}

function pctOf(g: number, e: number, st: string, lyricOnly: boolean): number {
  const fin = st.includes("完成") || st.includes("歌词") || st.includes("失败") || st.includes("取消");
  if (lyricOnly) return fin ? 100 : 0;
  if (st.includes("完成")) return 100;
  if (e <= 0 || g <= 0) return 0;
  return Math.min(Math.floor((g * 100) / e), 100);
}

function dlWorkers(jobcount: number, maxworkers: number): number {
  const maxw = maxworkers < 1 ? 4 : Math.trunc(maxworkers);
  if (jobcount < 1) return 1;
  return Math.min(jobcount, maxw);
}

const AUDIO_EXTS = [".mp3", ".flac", ".wav", ".ogg", ".m4a", ".ape", ".wma", ".aac", ".opus"];
function isAudioName(name: string): boolean {
  const low = name.toLowerCase();
  return AUDIO_EXTS.some((e) => low.endsWith(e));
}

export class DownloadPanel {
  private host: DownloadHost;
  private el: HTMLElement;
  private titleEl: HTMLElement;
  private pages: HTMLElement[] = [];
  private tabBtns: HTMLButtonElement[] = [];

  // 任务状态
  jobs: Song[] = [];
  flags: string[] = [];
  outdir = "";
  status: string[] = [];
  got: number[] = [];
  exp: number[] = [];
  paths: string[] = [];
  active: number[] = []; // 本轮参与的任务下标（原始 idx）
  started = false;
  finished = false;
  paused = false;
  cancelling = false;
  lyricOnly = false;
  open = false;
  batchId = "";
  private roundOk = 0;
  private roundFail = 0;
  private roundLrc = 0;
  private maxWorkers = 4;
  private batchSeq = 0;

  // 历史与文件
  hist: HistoryItem[] = [];
  files: DownloadedFile[] = [];

  // 页面元素
  private taskListEl!: HTMLElement;
  private taskEmptyEl!: HTMLElement;
  private totalFill!: HTMLElement;
  private totalText!: HTMLElement;
  private infoEl!: HTMLElement;
  private statEl!: HTMLElement;
  private btnStart!: HTMLButtonElement;
  private btnPause!: HTMLButtonElement;
  private btnCancel!: HTMLButtonElement;
  private btnClear!: HTMLButtonElement;
  private histTbody!: HTMLElement;
  private histEmpty!: HTMLElement;
  private histLbl!: HTMLElement;
  private filesTbody!: HTMLElement;
  private filesEmpty!: HTMLElement;
  private filesLbl!: HTMLElement;
  private activeTab = 0;

  constructor(host: DownloadHost) {
    this.host = host;
    this.el = document.getElementById("dlPanel")!;
    this.titleEl = document.getElementById("dlTitle")!;
    this.pages = [
      document.getElementById("dlPage0")!,
      document.getElementById("dlPage1")!,
      document.getElementById("dlPage2")!,
    ];
    this.tabBtns = Array.from(document.querySelectorAll("#dlPanel .dl-tab")) as HTMLButtonElement[];
    this.tabBtns.forEach((b, i) => {
      b.addEventListener("click", () => this.switchTab(i));
    });
    document.getElementById("dlClose")!.addEventListener("click", () => this.close());
    this.buildPage0();
    this.buildPage1();
    this.buildPage2();
    void onDlMsg((m) => {
      if (this.open && m.batchId === this.batchId) this.onMsg(m);
    });
    void onDlDone((bid) => {
      if (this.open && bid === this.batchId) this.finalizeRound();
    });
  }

  // ============ 构建三页 ============
  private buildPage0(): void {
    const p = this.pages[0];
    p.innerHTML = `
      <div class="dl-table-wrap">
        <table class="dl-table">
          <thead><tr>
            <th style="width:360px" class="al">歌曲</th>
            <th style="width:64px">格式</th>
            <th style="width:96px" class="ar">大小</th>
            <th style="width:104px">进度</th>
            <th style="width:200px">状态</th>
          </tr></thead>
          <tbody id="dlTaskBody"></tbody>
        </table>
        <div id="dlTaskEmpty" class="dl-empty">还没有任务 —— 勾选歌曲后点「下载勾选」</div>
      </div>
      <div class="dl-total">
        <div class="dl-total-track"><div id="dlTotalFill" class="dl-total-fill"></div></div>
        <span id="dlTotalText">0%</span>
      </div>
      <div id="dlInfo" class="dl-info"></div>
      <div id="dlStat" class="dl-stat"></div>
      <div class="dl-btn-row">
        <button id="dlBtnStart" class="btn primary">开始下载</button>
        <button id="dlBtnPause" class="btn dark" disabled>暂停</button>
        <button id="dlBtnCancel" class="btn dark" disabled>取消</button>
        <button id="dlBtnClear" class="btn dark">清空</button>
        <button id="dlBtnOpen" class="btn dark">打开目录</button>
        <button id="dlBtnClose" class="btn dark">关闭</button>
      </div>`;
    this.taskListEl = p.querySelector("#dlTaskBody")!;
    this.taskEmptyEl = p.querySelector("#dlTaskEmpty")!;
    this.totalFill = p.querySelector("#dlTotalFill")!;
    this.totalText = p.querySelector("#dlTotalText")!;
    this.infoEl = p.querySelector("#dlInfo")!;
    this.statEl = p.querySelector("#dlStat")!;
    this.btnStart = p.querySelector("#dlBtnStart")!;
    this.btnPause = p.querySelector("#dlBtnPause")!;
    this.btnCancel = p.querySelector("#dlBtnCancel")!;
    this.btnClear = p.querySelector("#dlBtnClear")!;
    this.btnStart.addEventListener("click", () => this.startBatch());
    this.btnPause.addEventListener("click", () => void this.togglePause());
    this.btnCancel.addEventListener("click", () => void this.cancelRound());
    this.btnClear.addEventListener("click", () => void this.askClearTasks());
    p.querySelector("#dlBtnOpen")!.addEventListener("click", () => void this.openOutdir());
    p.querySelector("#dlBtnClose")!.addEventListener("click", () => this.close());
    this.taskListEl.addEventListener("contextmenu", (ev) => {
      ev.preventDefault();
      const rowEl = (ev.target as HTMLElement).closest("tr[data-idx]") as HTMLElement | null;
      const row = rowEl ? Number(rowEl.dataset.idx) : -1;
      this.openTaskMenu(row, ev.clientX, ev.clientY);
    });
  }

  private buildPage1(): void {
    const p = this.pages[1];
    p.innerHTML = `
      <div class="dl-toolbar">
        <button id="dlHistRefresh" class="btn dark sm" title="重新从磁盘读一遍历史（在别处改过文件时用）">刷新</button>
        <button id="dlHistClear" class="btn dark sm" title="删掉全部历史记录（不动已经下载好的文件）">清空历史</button>
        <button id="dlHistOpen" class="btn dark sm" title="打开下载目录（历史里的文件都在那儿）">打开目录</button>
      </div>
      <div class="dl-table-wrap">
        <table class="dl-table">
          <thead><tr>
            <th style="width:380px" class="al">歌曲</th>
            <th style="width:64px">格式</th>
            <th style="width:96px" class="ar">大小</th>
            <th style="width:134px">状态</th>
            <th style="width:150px">完成时间</th>
          </tr></thead>
          <tbody id="dlHistBody"></tbody>
        </table>
        <div id="dlHistEmpty" class="dl-empty">还没有下载记录 —— 下完一首就会自动记在这儿</div>
      </div>
      <div id="dlHistLbl" class="dl-stat">正在读历史…</div>`;
    this.histTbody = p.querySelector("#dlHistBody")!;
    this.histEmpty = p.querySelector("#dlHistEmpty")!;
    this.histLbl = p.querySelector("#dlHistLbl")!;
    p.querySelector("#dlHistRefresh")!.addEventListener("click", () => void this.reloadHistory());
    p.querySelector("#dlHistClear")!.addEventListener("click", () => void this.askClearHistory());
    p.querySelector("#dlHistOpen")!.addEventListener("click", () => void this.openOutdir());
    this.histTbody.addEventListener("contextmenu", (ev) => {
      ev.preventDefault();
      const rowEl = (ev.target as HTMLElement).closest("tr[data-row]") as HTMLElement | null;
      const row = rowEl ? Number(rowEl.dataset.row) : -1;
      this.openHistMenu(row, ev.clientX, ev.clientY);
    });
  }

  private buildPage2(): void {
    const p = this.pages[2];
    p.innerHTML = `
      <div class="dl-toolbar">
        <button id="dlFilesRefresh" class="btn dark sm" title="重新扫一遍下载目录（在别处增删过文件时用）">刷新</button>
        <button id="dlFilesOpen" class="btn dark sm" title="打开下载目录">打开目录</button>
        <button id="dlFilesOrganize" class="btn dark sm" title="把旧 .lrc 里的 <mm,dd> 逐字标签去掉；逐字数据另存 .lrcx，本应用照样跟唱">整理歌词</button>
      </div>
      <div class="dl-table-wrap">
        <table class="dl-table">
          <thead><tr>
            <th style="width:520px" class="al">文件名</th>
            <th style="width:110px" class="ar">大小</th>
            <th style="width:190px">修改时间</th>
          </tr></thead>
          <tbody id="dlFilesBody"></tbody>
        </table>
        <div id="dlFilesEmpty" class="dl-empty">下载目录里还没有音频文件</div>
      </div>
      <div id="dlFilesLbl" class="dl-stat">正在扫描下载目录…</div>`;
    this.filesTbody = p.querySelector("#dlFilesBody")!;
    this.filesEmpty = p.querySelector("#dlFilesEmpty")!;
    this.filesLbl = p.querySelector("#dlFilesLbl")!;
    p.querySelector("#dlFilesRefresh")!.addEventListener("click", () => void this.reloadFiles());
    p.querySelector("#dlFilesOpen")!.addEventListener("click", () => void this.openOutdir());
    p.querySelector("#dlFilesOrganize")!.addEventListener("click", () => void this.askOrganizeLyrics());
    this.filesTbody.addEventListener("contextmenu", (ev) => {
      ev.preventDefault();
      const rowEl = (ev.target as HTMLElement).closest("tr[data-row]") as HTMLElement | null;
      const row = rowEl ? Number(rowEl.dataset.row) : -1;
      this.openFilesMenu(row, ev.clientX, ev.clientY);
    });
  }

  // ============ 打开 / 关闭 / 批次 ============
  isDownloading(): boolean {
    return this.open && this.started && !this.finished;
  }

  private show(lyricOnly: boolean): void {
    this.open = true;
    this.lyricOnly = lyricOnly;
    this.titleEl.textContent = lyricOnly ? "下载歌词" : "下载";
    this.el.classList.remove("hidden");
    this.switchTab(0);
  }

  bringToFront(): void {
    this.el.classList.remove("hidden");
    this.el.style.zIndex = "60";
    setTimeout(() => {
      this.el.style.zIndex = "";
    }, 100);
  }

  async startDownload(jobs: Song[]): Promise<void> {
    this.maxWorkers = this.host.getWorkers();
    const outdir = this.host.getOutdir();
    if (this.open && !(this.started && !this.finished) && !this.lyricOnly) {
      this.resetBatch(jobs, this.host.getLyricFlag() ? ["lyric"] : []);
      this.host.setStatus(
        jobs.length === 0
          ? "下载窗口已清空任务 —— 勾选歌曲后再点「下载勾选」"
          : `下载窗口已换成本批 ${jobs.length} 首 —— 点「开始下载」开始`,
      );
      this.bringToFront();
      return;
    }
    if (this.open) {
      if (this.jobs.length === 0 && !this.started) {
        this.close();
      } else {
        this.bringToFront();
        this.host.setStatus(
          this.lyricOnly
            ? "下载歌词窗口已经开着（已切到前台）—— 要开始新的一批，请先关掉它"
            : "下载窗口已经开着（已切到前台）—— 要开始新的一批，请先关掉它",
        );
        return;
      }
    }
    await api.ensureDir(outdir);
    this.jobs = [...jobs];
    this.flags = this.host.getLyricFlag() ? ["lyric"] : [];
    this.outdir = outdir;
    this.resetStateArrays();
    this.show(false);
    if (jobs.length === 0) {
      this.host.setStatus("下载窗口已打开（还没有任务 —— 勾选歌曲后点「下载勾选」）");
    }
    this.renderAll();
  }

  async openLyricOnly(jobs: Song[]): Promise<void> {
    this.maxWorkers = this.host.getWorkers();
    const outdir = this.host.getOutdir();
    if (this.open && !(this.started && !this.finished) && this.lyricOnly) {
      this.resetBatch(jobs, ["lyriconly"]);
      this.host.setStatus(`下载歌词窗口已换成本批 ${jobs.length} 首 —— 点「开始下载歌词」开始`);
      this.bringToFront();
      return;
    }
    if (this.open) {
      if (this.jobs.length === 0 && !this.started) {
        this.close();
      } else {
        this.bringToFront();
        this.host.setStatus(
          this.lyricOnly
            ? "下载歌词窗口已经开着（已切到前台）—— 要开始新的一批，请先关掉它"
            : "下载窗口已经开着（已切到前台）—— 要开始新的一批，请先关掉它",
        );
        return;
      }
    }
    await api.ensureDir(outdir);
    this.jobs = [...jobs];
    this.flags = ["lyriconly"];
    this.outdir = outdir;
    this.resetStateArrays();
    this.show(true);
    this.renderAll();
  }

  private resetStateArrays(): void {
    const n = this.jobs.length;
    this.status = this.jobs.map(() => "等待中");
    this.got = new Array(n).fill(0);
    this.exp = this.jobs.map((j) => Math.max(j.bytes, 0));
    this.paths = new Array(n).fill("");
    this.started = false;
    this.finished = false;
    this.paused = false;
    this.cancelling = false;
    this.active = [];
    this.roundOk = 0;
    this.roundFail = 0;
    this.roundLrc = 0;
    this.batchId = "";
  }

  private resetBatch(jobs: Song[], flags: string[]): void {
    this.jobs = [...jobs];
    this.flags = flags;
    this.outdir = this.host.getOutdir();
    this.maxWorkers = this.host.getWorkers();
    this.lyricOnly = flags.includes("lyriconly");
    this.titleEl.textContent = this.lyricOnly ? "下载歌词" : "下载";
    this.resetStateArrays();
    this.switchTab(0);
    this.statEl.textContent = jobs.length === 0 ? "任务列表已清空 —— 勾选歌曲后再点「下载勾选」" : `已换成本批 ${jobs.length} 首 —— 点「开始下载」开始`;
    this.renderAll();
  }

  close(): void {
    if (this.started && !this.finished && this.batchId) {
      void api.cancelDownload(this.batchId);
    }
    this.open = false;
    this.batchId = "";
    this.el.classList.add("hidden");
    this.jobs = [];
    this.status = [];
    this.got = [];
    this.exp = [];
    this.paths = [];
    this.active = [];
    this.started = false;
    this.finished = false;
  }

  private switchTab(i: number): void {
    this.activeTab = i;
    this.tabBtns.forEach((b, k) => b.classList.toggle("active", k === i));
    this.pages.forEach((p, k) => p.classList.toggle("hidden", k !== i));
    if (i === 1) void this.reloadHistory();
    if (i === 2) void this.reloadFiles();
  }

  // ============ 任务控制 ============
  private setRunningUi(running: boolean): void {
    this.btnStart.disabled = running || this.jobs.length === 0;
    this.btnPause.disabled = !running;
    this.btnCancel.disabled = !running;
    this.btnClear.disabled = false;
    if (!running) {
      this.paused = false;
      this.btnPause.textContent = "暂停";
    }
  }

  private beginRound(indices: number[], resetStats: boolean): void {
    if (resetStats) {
      this.roundOk = 0;
      this.roundFail = 0;
      this.roundLrc = 0;
    }
    this.active = [...indices];
    this.batchSeq += 1;
    this.batchId = `batch-${Date.now()}-${this.batchSeq}`;
    this.started = true;
    this.finished = false;
    this.cancelling = false;
    this.paused = false;
    this.setRunningUi(true);
    void api.startDownload(
      this.batchId,
      indices.map((i) => ({ idx: i, song: this.jobs[i] })),
      this.outdir,
      this.flags,
    );
  }

  private startBatch(): void {
    if (this.started || this.jobs.length === 0) return;
    this.statEl.textContent = "开始下载…";
    this.beginRound(this.jobs.map((_, i) => i), true);
    this.renderAll();
  }

  private async togglePause(): Promise<void> {
    if (!this.started || this.finished) return;
    if (this.paused) {
      this.paused = false;
      this.btnPause.textContent = "暂停";
      this.statEl.textContent = "已继续";
      await api.resumeDownload(this.batchId);
    } else {
      this.paused = true;
      this.btnPause.textContent = "继续";
      this.statEl.textContent = "已暂停（当前分片下完后停在原处，可继续）";
      await api.pauseDownload(this.batchId);
    }
  }

  private async cancelRound(): Promise<void> {
    if (!this.started || this.finished) return;
    this.cancelling = true;
    this.statEl.textContent = "正在取消…";
    await api.cancelDownload(this.batchId);
  }

  private onMsg(m: { kind: string; idx: number; got: number; total: number; text: string }): void {
    const idx = m.idx;
    if (idx < 0 || idx >= this.jobs.length) return;
    const kind = m.kind;
    if (kind === "resolve") {
      this.status[idx] = "取直链…";
    } else if (kind === "start") {
      this.status[idx] = "下载中…";
      if (m.total > 0) this.exp[idx] = m.total;
      this.paths[idx] = m.text;
      this.infoEl.textContent = `正在下载：${songLabel(this.jobs[idx])}`;
    } else if (kind === "progress") {
      this.got[idx] = m.got;
      if (m.total > 0) this.exp[idx] = m.total;
    } else if (kind === "lyric") {
      this.roundLrc += 1;
      const cur = this.status[idx] || "等待中";
      if (cur === "等待中" || cur === "下载中…") this.status[idx] = `歌词 ${fmtSize(m.got)}`;
      else this.status[idx] = `${cur} +歌词`;
    } else if (kind === "done") {
      const gotb = m.got;
      this.got[idx] = gotb;
      if (gotb > 0) this.exp[idx] = gotb;
      this.status[idx] = `完成 ${fmtSize(gotb)}`;
      this.roundOk += 1;
      const outp = m.text || this.paths[idx] || "";
      this.paths[idx] = outp;
      void this.noteHistory(idx, "完成", outp, gotb);
    } else if (kind === "fail") {
      this.status[idx] = `失败：${m.text}`;
      this.roundFail += 1;
      void this.noteHistory(idx, `失败：${m.text}`, this.paths[idx] || "", -1);
    } else if (kind === "cancelled") {
      this.status[idx] = "已取消";
      this.roundFail += 1;
      this.infoEl.textContent = "已取消剩余任务（已下完的文件保留）";
      void this.noteHistory(idx, "已取消", this.paths[idx] || "", -1);
    } else if (kind === "fatal") {
      this.statEl.textContent = `下载器出错：${m.text}`;
    }
    this.renderTasks();
    this.refreshProgress();
  }

  private finalizeRound(): void {
    if (!this.started || this.finished) return;
    this.finished = true;
    const sum = `成功 ${this.roundOk} 首，失败 ${this.roundFail} 首，歌词 ${this.roundLrc} 首`;
    this.totalFill.style.width = "100%";
    this.totalText.textContent = "100%";
    if (this.cancelling) {
      this.statEl.textContent = `已取消：${sum}（已下完的文件保留在 ${this.outdir}）`;
    } else {
      this.statEl.textContent = `下载结束：${sum}（文件在 ${this.outdir}）`;
    }
    this.infoEl.textContent = "全部任务已处理完，可「打开目录」查看";
    this.host.setStatus(`下载结束：${sum}`);
    this.setRunningUi(false);
    void this.reloadHistory();
    void this.reloadFiles();
    this.renderAll();
  }

  private noteHistory(idx: number, statusText: string, path: string, nbytes: number): Promise<void> {
    const job = this.jobs[idx];
    if (!job) return Promise.resolve();
    const ext = this.lyricOnly ? "lrc" : job.ext || "";
    const item: HistoryItem = {
      label: songLabel(job),
      ext,
      size: nbytes > 0 ? fmtSize(nbytes) : "-",
      status: statusText,
      path,
      time: String(Math.floor(Date.now() / 1000)),
    };
    this.hist.unshift(item);
    if (this.activeTab === 1) this.renderHistory();
    return api
      .historyAppend([item])
      .then(() => {
        void this.reloadHistory();
        void this.reloadFiles();
      })
      .catch(() => undefined);
  }

  // ============ 任务页渲染 ============
  private infoLine(): string {
    const n = this.jobs.length;
    if (n === 0) return "还没有任务 —— 回结果表勾选歌曲（或右键某一行「下载这一首」），再点「下载勾选」";
    const nw = dlWorkers(n, this.maxWorkers);
    let s = `共 ${n} 首`;
    if (nw > 1) s += `，${nw} 个线程并行下`;
    if (this.lyricOnly) {
      s += "，点「开始下载歌词」开始（只抓 .lrc，不碰音频）";
    } else {
      const sumBytes = this.jobs.reduce((a, j) => a + Math.max(j.bytes, 0), 0);
      s += `，点「开始下载」开始（合计约 ${fmtSize(sumBytes)}）`;
      if (this.flags.includes("lyric")) s += "，并顺带下载歌词";
    }
    return s;
  }

  private renderTasks(): void {
    const n = this.jobs.length;
    this.taskEmptyEl.classList.toggle("hidden", n > 0);
    let html = "";
    for (let i = 0; i < n; i++) {
      const job = this.jobs[i];
      const st = this.status[i] || "等待中";
      const pct = pctOf(this.got[i] || 0, this.exp[i] || 0, st, this.lyricOnly);
      const ext = this.lyricOnly ? "-" : job.ext || "-";
      const size = this.lyricOnly ? "-" : job.sizetext || "-";
      html += `<tr data-idx="${i}">
        <td class="al"><span class="note-ico">♪</span>${escapeHtml(songLabel(job))}</td>
        <td>${escapeHtml(ext)}</td>
        <td class="ar">${escapeHtml(size)}</td>
        <td><div class="row-progress"><div class="row-progress-fill" style="width:${pct}%"></div><span>${pct}%</span></div></td>
        <td>${escapeHtml(st)}</td>
      </tr>`;
    }
    this.taskListEl.innerHTML = html;
  }

  private refreshProgress(): void {
    let gotb = 0;
    let expb = 0;
    let ndone = 0;
    for (let i = 0; i < this.jobs.length; i++) {
      const st = this.status[i] || "等待中";
      if (this.exp[i] > 0) {
        gotb += Math.min(this.got[i] || 0, this.exp[i]);
        expb += this.exp[i];
      }
      if (istaskdone(st) || st.includes("歌词")) ndone += 1;
    }
    let pct = 0;
    if (this.jobs.length > 0) {
      if (this.lyricOnly) pct = Math.floor((100 * ndone) / this.jobs.length);
      else if (expb > 0) pct = Math.floor((100 * gotb) / expb);
    }
    pct = Math.max(0, Math.min(100, pct));
    if (!this.finished) {
      this.totalFill.style.width = `${pct}%`;
      this.totalText.textContent = `${pct}%`;
    }
  }

  private renderAll(): void {
    this.btnStart.textContent = this.lyricOnly ? "开始下载歌词" : "开始下载";
    this.setRunningUi(this.started && !this.finished);
    this.renderTasks();
    this.refreshProgress();
    this.infoEl.textContent = this.infoLine();
    if (!this.statEl.textContent) {
      this.statEl.textContent =
        this.jobs.length > 0
          ? "下载中会实时显示每一首的进度；暂停/取消随时可用"
          : "「历史」页签里是以前下载过的记录（可复制文件名 / 定位文件 / 删记录 / 清空）";
    }
  }

  private openTaskMenu(row: number, x: number, y: number): void {
    if (row < 0 || row >= this.jobs.length) return;
    const st = this.status[row] || "";
    const canRetry = this.started && this.finished;
    const items: CtxItem[] = [
      { label: "重试这一首", id: "retryrow", disabled: !(canRetry && (st.includes("失败") || st.includes("取消"))) },
      {
        label: "重试全部失败项",
        id: "retryfail",
        disabled: !(canRetry && this.status.some((s) => s.includes("失败") || s.includes("取消"))),
      },
      { sep: true },
      { label: "复制文件名", id: "copyrow" },
      { label: "打开下载目录", id: "openfolder" },
    ];
    showContextMenu(items, x, y, (id) => {
      void this.onTaskMenu(id, row);
    });
  }

  private async onTaskMenu(id: string, row: number): Promise<void> {
    if (id === "copyrow") {
      const job = this.jobs[row];
      let nm = songLabel(job);
      if (!this.lyricOnly && job.ext) nm += `.${job.ext}`;
      await copyText(nm);
      this.statEl.textContent = `已复制文件名：${nm}`;
    } else if (id === "openfolder") {
      await this.openOutdir();
    } else if (id === "retryrow") {
      this.queueRetry([row]);
    } else if (id === "retryfail") {
      const idxs = this.status.map((s, i) => (s.includes("失败") || s.includes("取消") ? i : -1)).filter((i) => i >= 0);
      this.queueRetry(idxs);
    }
  }

  private queueRetry(idxs: number[]): void {
    if (idxs.length === 0) return;
    if (!this.finished) {
      this.statEl.textContent = "先等这一轮跑完再重试（免得把正在跑的线程顶掉）";
      return;
    }
    for (const idx of idxs) {
      this.status[idx] = "等待中";
      this.got[idx] = 0;
    }
    this.infoEl.textContent = `准备重试 ${idxs.length} 首…`;
    this.statEl.textContent = `正在重试 ${idxs.length} 首`;
    this.beginRound(idxs, true);
    this.renderAll();
  }

  private async askClearTasks(): Promise<void> {
    if (this.jobs.length === 0) {
      this.statEl.textContent = "任务列表本来就是空的";
      return;
    }
    const pending = this.status.filter((s) => !istaskdone(s)).length;
    const busy = this.started && !this.finished;
    const ok = await confirmDialog({
      title: "清空任务列表",
      lines: busy
        ? [
            `⚠ 当前还有下载在跑（${pending} 首未完成）—— 清空会取消它们。`,
            "已经下完的部分文件会保留在磁盘上（不删除、不回退）。",
          ]
        : [
            `列表里 ${this.jobs.length} 条任务会从表里移除。`,
            "已经下载好的文件不受影响（「历史」页签里仍能查到这些记录）。",
          ],
      okText: "清空",
      danger: true,
    });
    if (!ok) return;
    const wasBusy = busy;
    if (busy && this.batchId) {
      this.cancelling = true;
      void api.cancelDownload(this.batchId);
    }
    this.open = true;
    this.batchId = "";
    this.jobs = [];
    this.status = [];
    this.got = [];
    this.exp = [];
    this.paths = [];
    this.active = [];
    this.started = false;
    this.finished = false;
    this.paused = false;
    this.cancelling = false;
    this.totalFill.style.width = "0%";
    this.totalText.textContent = "0%";
    this.setRunningUi(false);
    this.infoEl.textContent = wasBusy
      ? `已清空任务列表 —— 正在下载的已取消（已下完的文件保留在 ${this.outdir}）`
      : `已清空任务列表（已下载的文件保留在 ${this.outdir}）`;
    this.statEl.textContent = "任务列表已清空 —— 「历史」页签里仍能查到以前的记录";
    this.renderTasks();
    this.btnStart.textContent = this.lyricOnly ? "开始下载歌词" : "开始下载";
  }

  private async openOutdir(): Promise<void> {
    const ok = await api.openFolder(this.outdir);
    if (!ok) {
      this.statEl.textContent = `打开目录失败：${this.outdir}`;
    }
  }

  // ============ 历史页 ============
  private async reloadHistory(): Promise<void> {
    try {
      this.hist = await api.historyList();
    } catch {
      this.hist = [];
    }
    this.renderHistory();
  }

  private renderHistory(): void {
    const rows = this.hist;
    this.histEmpty.classList.toggle("hidden", rows.length > 0);
    let html = "";
    rows.forEach((h, i) => {
      const t = Number(h.time) || 0;
      html += `<tr data-row="${i}">
        <td class="al">${escapeHtml(h.label)}</td>
        <td>${escapeHtml(h.ext || "-")}</td>
        <td class="ar">${escapeHtml(h.size || "-")}</td>
        <td>${escapeHtml(h.status)}</td>
        <td>${escapeHtml(fmtDate(t))}</td>
      </tr>`;
    });
    this.histTbody.innerHTML = html;
    this.histLbl.textContent = `共 ${rows.length} 条记录（新的在前；右键某行可复制 / 定位 / 删这一条）`;
  }

  private openHistMenu(row: number, x: number, y: number): void {
    if (row < 0 || row >= this.hist.length) return;
    const h = this.hist[row];
    showContextMenu(
      [
        { label: "复制文件名", id: "hcopy" },
        { label: "在资源管理器里定位", id: "hreveal", disabled: !h.path },
        { sep: true },
        { label: "删除这一条记录", id: "hdel" },
      ],
      x,
      y,
      (id) => {
        void this.onHistMenu(id, row);
      },
    );
  }

  private async onHistMenu(id: string, row: number): Promise<void> {
    const h = this.hist[row];
    if (!h) return;
    if (id === "hcopy") {
      let nm = h.label;
      if (h.ext) nm += `.${h.ext}`;
      await copyText(nm);
      this.statEl.textContent = `已复制文件名：${nm}`;
    } else if (id === "hreveal") {
      const ok = await api.revealInFolder(h.path);
      if (!ok) this.statEl.textContent = `找不到这个文件：${h.path}`;
    } else if (id === "hdel") {
      const ok = await api.historyRemove(row);
      if (ok) {
        await this.reloadHistory();
        this.statEl.textContent = "已删除 1 条历史记录";
      } else {
        this.statEl.textContent = "删除失败（历史文件不可写？）";
      }
    }
  }

  private async askClearHistory(): Promise<void> {
    if (this.hist.length === 0) {
      this.statEl.textContent = "历史本来就是空的";
      return;
    }
    const ok = await confirmDialog({
      title: "清空下载历史",
      lines: [
        `会删掉全部 ${this.hist.length} 条记录。`,
        "已经下载好的文件不受影响（历史只是个记录本）",
      ],
      okText: "清空",
      danger: true,
    });
    if (!ok) return;
    const ok2 = await api.historyClear();
    if (ok2) {
      await this.reloadHistory();
      this.statEl.textContent = "历史已清空（文件没动）";
    } else {
      this.statEl.textContent = "清空失败：历史文件不可写？";
    }
  }

  // ============ 已下载页 ============
  private async reloadFiles(): Promise<void> {
    try {
      const files = await api.listDownloaded(this.host.getOutdir());
      this.files = files.filter((f) => f.isAudio && isAudioName(f.name));
      this.files.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
    } catch {
      this.files = [];
    }
    this.renderFiles();
  }

  private renderFiles(): void {
    this.filesEmpty.classList.toggle("hidden", this.files.length > 0);
    let html = "";
    this.files.forEach((f, i) => {
      html += `<tr data-row="${i}">
        <td class="al">${escapeHtml(f.name)}</td>
        <td class="ar">${escapeHtml(fmtSize(f.size))}</td>
        <td>${escapeHtml(fmtDate(Math.floor(f.modified / 1000)))}</td>
      </tr>`;
    });
    this.filesTbody.innerHTML = html;
    this.filesLbl.textContent = `共 ${this.files.length} 个音频（右键可复制文件名 / 定位 / 删除）`;
  }

  private openFilesMenu(row: number, x: number, y: number): void {
    if (row < 0 || row >= this.files.length) return;
    showContextMenu(
      [
        { label: "复制文件名", id: "fcopy" },
        { label: "在资源管理器里定位", id: "freveal" },
        { sep: true },
        { label: "删除这个文件…", id: "fdel" },
      ],
      x,
      y,
      (id) => {
        void this.onFilesMenu(id, row);
      },
    );
  }

  private async onFilesMenu(id: string, row: number): Promise<void> {
    const f = this.files[row];
    if (!f) return;
    if (id === "fcopy") {
      await copyText(f.name);
      this.statEl.textContent = `已复制文件名：${f.name}`;
    } else if (id === "freveal") {
      const ok = await api.revealInFolder(f.path);
      if (!ok) this.statEl.textContent = `找不到这个文件：${f.path}`;
    } else if (id === "fdel") {
      const ok = await confirmDialog({
        title: "删除文件",
        lines: [
          "会删除这个音频文件（以及同名 .lrc 歌词）：",
          f.name,
          "删掉后可以重新下载；此操作不可撤销。",
        ],
        okText: "删除",
        danger: true,
      });
      if (!ok) return;
      const n = await api.deleteFiles([f.path]);
      if (n === 0) {
        this.statEl.textContent = `删除失败（文件被占用？）：${f.name}`;
        return;
      }
      const stem = f.path.replace(/\.[^.\\/]+$/, "");
      await api.deleteFiles([`${stem}.lrc`, `${stem}.lrcx`]);
      this.statEl.textContent = `已删除：${f.name}`;
      await this.reloadFiles();
    }
  }

  private async askOrganizeLyrics(): Promise<void> {
    const ok = await confirmDialog({
      title: "整理歌词",
      lines: [
        "会把下载目录里带逐字标签的 .lrc 整理成：",
        "· 同名 .lrc（去掉 <mm,dd>，任何播放器都能看）",
        "· 同名 .lrcx（保留逐字时间，本应用跟唱用）",
        "已经干净的歌词不会动。",
      ],
      okText: "开始整理",
    });
    if (!ok) return;
    const n = await api.organizeLyrics(this.host.getOutdir());
    this.statEl.textContent = `已整理 ${n} 个歌词（.lrc 去标签，逐字数据移到 .lrcx）`;
  }
}

export function escapeHtml(s: string): string {
  return s.replace(/[&<>"']/g, (c) =>
    c === "&" ? "&amp;" : c === "<" ? "&lt;" : c === ">" ? "&gt;" : c === '"' ? "&quot;" : "&#39;",
  );
}
