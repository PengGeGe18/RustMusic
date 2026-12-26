import {
  api,
  fileUrl,
  fmtTime,
  copyText,
  type Lyric,
  type Song,
} from "./api";
import {
  lrcIndexAt,
  lyricProgress,
  lyricSung,
  lyricStage,
  baseName,
  stripExt,
  splitTitleArtist,
} from "./lyric";
import { confirmDialog } from "./ui";

export const LOOP_OFF = 0;
export const LOOP_ALL = 1;
export const LOOP_ONE = 2;

export interface PlayerHost {
  setStatus(msg: string, flashMs?: number): void;
  getOutdir(): string;
  getCacheDir(): string;
  requestStream(index: number): void;
  isSearching(): boolean;
  onLyricFetch(tag: string): void;
  onClearQueueRows(): void;
  onStateChange(): void;
}

const emptyLyric = (): Lyric => ({
  secs: [],
  texts: [],
  wtLine: [],
  wtSec: [],
  wtEnd: [],
  untimed: false,
});

export class PlayerCore {
  audio: HTMLAudioElement;
  qName: string[] = [];
  qLocal: string[] = [];
  qTag: string[] = [];
  legacy: string[] = [];
  outDir = "";
  index = -1;
  playing = false;
  volume = 0.8;
  muted = false;
  loopMode: number = LOOP_ALL;
  hasAudio = false;
  err = "";
  streaming = false;
  streamPath = "";
  streamGot = 0;
  streamTotal = 0;
  streamDone = false;
  streamDur = 0;
  localDur = 0;
  wantStream = false;
  wantIndex = -1;
  waiting = false;
  waitPos = 0;
  waitForSeek = false;
  waitTicks = 0;
  lastGot = 0;
  openTicks = 0;
  streamBuiltBytes = 0;
  shadowPos = 0;
  streamOpened = false;
  opening = false;
  endedCount = 0;
  lyric: Lyric = emptyLyric();
  lyricExists = false;
  lyricKey = "";
  private lyricCheckedAt = 0;
  private lyricBusy = false;
  private openToken = 0;
  private lastAttemptBytes = -1;
  private localToken = 0;

  constructor() {
    this.audio = new Audio();
    this.audio.preload = "metadata";
    this.audio.volume = this.volume;
    this.audio.addEventListener("loadedmetadata", () => {
      const d = this.audio.duration;
      if (isFinite(d) && d > 0) {
        if (this.streaming) this.streamDur = d;
        else this.localDur = d;
      }
    });
    this.audio.addEventListener("error", () => {
      if (this.streaming) return;
      if (!this.hasAudio) return;
      this.hasAudio = false;
      this.playing = false;
      this.err = "打不开这首音频（文件坏了？或本机没有可用的音频设备）";
    });
  }

  hasQueue(): boolean {
    return this.qName.length > 0;
  }
  count(): number {
    return this.hasQueue() ? this.qName.length : this.legacy.length;
  }
  localAt(i: number): string {
    if (this.hasQueue()) return this.qLocal[i] ?? "";
    return this.legacy[i] ?? "";
  }
  tagAt(i: number): string {
    return this.hasQueue() ? this.qTag[i] ?? "" : "";
  }
  nameAt(i: number): string {
    if (this.hasQueue()) return this.qName[i] ?? "";
    const p = this.legacy[i] ?? "";
    return baseName(p);
  }
  currentLocal(): string {
    return this.localAt(this.index);
  }
  currentName(): string {
    return this.index >= 0 ? this.nameAt(this.index) : "";
  }
  localFileAt(i: number): string {
    return this.localAt(i);
  }
  localCount(): number {
    if (!this.hasQueue()) return this.legacy.length;
    return this.qLocal.filter((x) => x !== "").length;
  }
  effectiveVolume(): number {
    return this.muted ? 0 : this.volume;
  }
  applyVolume(): void {
    this.audio.volume = this.effectiveVolume();
  }
  setVolume(v: number): void {
    this.volume = Math.max(0, Math.min(1, v));
    this.applyVolume();
  }
  setMuted(m: boolean): void {
    this.muted = m;
    this.applyVolume();
  }

  resetStream(): void {
    this.streaming = false;
    this.streamOpened = false;
    this.streamBuiltBytes = 0;
    this.streamPath = "";
    this.streamGot = 0;
    this.streamTotal = 0;
    this.streamDone = false;
    this.streamDur = 0;
    this.wantStream = false;
    this.wantIndex = -1;
    this.waiting = false;
    this.waitPos = 0;
    this.waitForSeek = false;
    this.waitTicks = 0;
    this.lastGot = 0;
    this.openTicks = 0;
    this.shadowPos = 0;
    this.opening = false;
    this.openToken += 1;
    this.lastAttemptBytes = -1;
  }

  closeAudio(): void {
    this.openToken += 1;
    this.localToken += 1;
    this.audio.pause();
    this.audio.removeAttribute("src");
    this.audio.load();
    this.hasAudio = false;
    this.streamOpened = false;
    this.opening = false;
  }

  stopSoundOnly(): void {
    this.audio.pause();
  }

  setQueue(names: string[], locals: string[], tags: string[], outdir: string): void {
    this.stopAll();
    this.qName = [...names];
    this.qLocal = [...locals];
    this.qTag = [...tags];
    this.outDir = outdir;
    this.legacy = [];
    this.index = -1;
    this.err = "";
    this.lyricKey = "";
  }

  setLocals(locals: string[]): void {
    if (locals.length === this.qName.length) this.qLocal = [...locals];
  }

  setScanList(paths: string[]): void {
    this.close();
    this.qName = [];
    this.qLocal = [];
    this.qTag = [];
    this.outDir = "";
    this.legacy = [...paths].sort((a, b) =>
      baseName(a).toLowerCase() < baseName(b).toLowerCase() ? -1 : 1,
    );
    this.index = this.legacy.length > 0 ? 0 : -1;
  }

  clearQueue(): void {
    this.close();
    this.qName = [];
    this.qLocal = [];
    this.qTag = [];
    this.legacy = [];
    this.index = -1;
  }

  private openLocal(path: string): boolean {
    this.openToken += 1;
    const token = ++this.localToken;
    this.opening = false;
    this.streamOpened = false;
    this.localDur = 0;
    const a = this.audio;
    a.pause();
    a.src = fileUrl(path, true);
    a.load();
    a.volume = this.effectiveVolume();
    this.hasAudio = true;
    this.playing = true;
    this.err = "";
    const p = a.play();
    if (p && typeof p.catch === "function") {
      p.catch(() => {
        if (token === this.localToken && !this.streaming) {
          // 错误事件会给出最终判定；这里只记录失败
        }
      });
    }
    return true;
  }

  playIndex(i: number): boolean {
    const n = this.count();
    if (i < 0 || i >= n) return false;
    this.stopSoundOnly();
    this.resetStream();
    this.index = i;
    this.err = "";
    this.waiting = false;
    if (!this.hasQueue()) {
      this.openLocal(this.legacy[i]);
      return true;
    }
    const lp = this.localAt(i);
    if (lp !== "") {
      this.openLocal(lp);
      return true;
    }
    this.streaming = true;
    this.streamDone = false;
    this.streamGot = 0;
    this.streamTotal = 0;
    this.streamDur = 0;
    this.streamPath = "";
    this.wantStream = true;
    this.wantIndex = i;
    this.playing = true;
    return true;
  }

  toggle(): boolean {
    if (this.playing) {
      this.audio.pause();
      this.playing = false;
      return true;
    }
    if (this.waiting) {
      this.playing = true;
      return true;
    }
    if (this.hasAudio && (!this.streaming || this.streamOpened)) {
      const p = this.audio.play();
      if (p && typeof p.catch === "function") p.catch(() => undefined);
      this.playing = true;
      return true;
    }
    if (this.index < 0 && this.count() > 0) return this.playIndex(0);
    return this.playIndex(this.index);
  }

  nextIndexOnEnd(): number {
    const n = this.count();
    if (n === 0) return -1;
    if (this.loopMode === LOOP_ONE) return this.index;
    const nxt = this.index + 1;
    if (nxt < n) return nxt;
    if (this.loopMode === LOOP_ALL) return 0;
    return -1;
  }

  nextIndex(): number {
    const n = this.count();
    if (n === 0) return -1;
    const nxt = this.index + 1;
    if (nxt >= n) return this.loopMode === LOOP_OFF ? -1 : 0;
    return nxt;
  }

  prevIndex(): number {
    const n = this.count();
    if (n === 0) return -1;
    const p = this.index - 1;
    if (p < 0) return this.loopMode === LOOP_OFF ? -1 : n - 1;
    return p;
  }

  next(): boolean {
    const i = this.nextIndex();
    if (i < 0) return false;
    return this.playIndex(i);
  }

  prev(): boolean {
    const i = this.prevIndex();
    if (i < 0) return false;
    return this.playIndex(i);
  }

  stop(): void {
    this.audio.pause();
    this.playing = false;
  }

  stopAll(): void {
    this.stop();
    this.resetStream();
  }

  close(): void {
    this.stop();
    this.resetStream();
    this.closeAudio();
  }

  seekSeconds(s: number): boolean {
    if (s < 0) s = 0;
    if (this.streaming && !this.streamDone && s > this.availSeconds() - 0.3) {
      this.beginWait(s, true);
      return true;
    }
    if (!this.hasAudio || (this.streaming && !this.streamOpened)) return false;
    try {
      this.audio.currentTime = s;
      if (this.playing) {
        const p = this.audio.play();
        if (p && typeof p.catch === "function") p.catch(() => undefined);
      }
      return true;
    } catch {
      return false;
    }
  }

  seekRatio(r: number): boolean {
    const d = this.duration();
    if (d <= 0) return false;
    const rr = Math.max(0, Math.min(1, r));
    return this.seekSeconds(d * rr);
  }

  canSeek(): boolean {
    if (this.streaming) return true;
    return this.hasAudio && this.index >= 0;
  }

  duration(): number {
    const a = this.audio;
    if (this.streaming) {
      if (this.streamDur > 0) return this.streamDur;
      if (!this.streamOpened) return 0;
      if (this.hasAudio && isFinite(a.duration) && a.duration > 0) return a.duration;
      return 0;
    }
    if (!this.hasAudio) return 0;
    if (isFinite(a.duration) && a.duration > 0) return a.duration;
    return this.localDur || 0;
  }

  position(): number {
    if (this.waiting) return this.waitPos;
    if (this.streaming && !this.streamOpened) return this.shadowPos;
    if (!this.hasAudio) return this.streaming ? this.shadowPos : 0;
    return this.audio.currentTime || 0;
  }

  ratio(): number {
    const d = this.duration();
    if (d <= 0) return 0;
    return Math.max(0, Math.min(1, this.position() / d));
  }

  bufRatio(): number {
    if (this.streamDone) return 1;
    if (this.streamTotal <= 0) return 1;
    return Math.max(0, Math.min(1, this.streamGot / this.streamTotal));
  }

  availSeconds(): number {
    const d = this.duration();
    if (this.streamDone) return d;
    return d * this.bufRatio();
  }

  takeStreamRequest(): number {
    if (!this.wantStream) return -1;
    this.wantStream = false;
    return this.wantIndex;
  }

  private openStreamAt(pos: number): void {
    if (!this.streamPath) return;
    const token = ++this.openToken;
    this.opening = true;
    this.lastAttemptBytes = this.streamGot;
    const a = this.audio;
    a.pause();
    a.src = fileUrl(this.streamPath, true);
    a.load();
    a.volume = this.effectiveVolume();
    const onMeta = () => {
      if (token !== this.openToken) return;
      const d = a.duration;
      if (isFinite(d) && d > 0) this.streamDur = d;
      if (pos > 0) {
        try {
          a.currentTime = pos;
        } catch {
          /* ignore */
        }
      }
      const p = a.play();
      const ok = () => {
        if (token !== this.openToken) return;
        this.opening = false;
        this.hasAudio = true;
        this.streamOpened = true;
        this.streamBuiltBytes = this.streamGot;
        this.playing = true;
        this.err = "";
        this.openTicks = 0;
        this.waiting = false;
      };
      const fail = () => {
        if (token !== this.openToken) return;
        this.opening = false;
        if (this.streaming && !this.waiting) {
          this.waiting = true;
          this.waitTicks = 0;
          this.waitPos = pos;
        }
      };
      if (p && typeof p.then === "function") p.then(ok).catch(fail);
      else ok();
    };
    const onErr = () => {
      if (token !== this.openToken) return;
      a.removeEventListener("loadedmetadata", onMeta);
      this.opening = false;
      if (this.streaming && !this.waiting) {
        this.waiting = true;
        this.waitTicks = 0;
        this.waitPos = pos;
      }
    };
    a.addEventListener("loadedmetadata", onMeta, { once: true });
    a.addEventListener("error", onErr, { once: true });
  }

  private tryOpenStream(): void {
    if (!this.streaming || !this.streamPath || this.streamOpened || this.waiting || this.opening) return;
    if (this.streamGot <= 0) return;
    this.openStreamAt(0);
  }

  beginStream(path: string): void {
    if (!this.streaming) return;
    this.streamPath = path;
    this.tryOpenStream();
  }

  feedBuffer(got: number, total: number): void {
    if (!this.streaming) return;
    this.streamGot = got;
    if (total > 0) this.streamTotal = total;
    if (!this.streamOpened && !this.waiting && !this.opening && this.streamPath) {
      if (got > 0 && got !== this.lastAttemptBytes) this.openStreamAt(0);
    }
  }

  finishStream(path: string): void {
    if (!this.streaming) return;
    this.streamDone = true;
    this.streamGot = this.streamTotal;
    if (path) {
      this.streamPath = path;
      if (this.index >= 0 && this.index < this.qLocal.length) this.qLocal[this.index] = path;
    }
    if (this.waiting) {
      this.resumeAt(this.waitPos);
      return;
    }
    if (this.playing && this.streamPath) this.resumeAt(this.position());
  }

  failStream(why: string): void {
    if (why) this.err = why;
    if (this.streaming && this.streamGot > 0) {
      this.waiting = false;
      this.streamDone = true;
      if (this.playing && !this.streamOpened && this.streamPath) this.resumeAt(this.shadowPos);
      return;
    }
    this.streaming = false;
    this.waiting = false;
    this.playing = false;
    this.closeAudio();
  }

  streamPauseForRename(): number {
    if (!this.streaming) return -1;
    if ((!this.hasAudio || !this.streamOpened) && !this.waiting) return -1;
    const pos = this.position();
    this.closeAudio();
    this.streamOpened = false;
    this.waiting = false;
    this.lastGot = this.streamGot;
    return pos;
  }

  streamSwitched(path: string, pos: number): void {
    if (this.index >= 0 && this.index < this.qLocal.length) this.qLocal[this.index] = path;
    if (!this.streaming) return;
    this.streamPath = path;
    this.streamDone = true;
    this.shadowPos = pos;
    this.waitPos = pos;
    if (this.playing) {
      this.resumeAt(pos);
      if (!this.hasAudio && !this.waiting) {
        this.waiting = true;
        this.waitTicks = 0;
      }
    } else {
      this.waiting = false;
    }
  }

  private beginWait(pos: number, forSeek: boolean): void {
    this.waitPos = pos;
    this.shadowPos = pos;
    this.waitForSeek = forSeek;
    this.waitTicks = 0;
    this.lastGot = this.streamGot;
    this.waiting = true;
    this.playing = true;
    this.audio.pause();
  }

  private tickWait(): void {
    if (!this.playing) return;
    if (!this.streamPath) {
      this.waiting = false;
      return;
    }
    this.waitTicks += 1;
    if (this.waitTicks < 1) return;
    this.waitTicks = 0;
    if (this.streamDone) {
      this.resumeAt(this.waitPos);
      return;
    }
    if (this.streamGot <= this.lastGot) return;
    this.lastGot = this.streamGot;
    if (this.waitForSeek && this.waitPos > this.availSeconds() - 0.5) return;
    this.resumeAt(this.waitPos);
  }

  private resumeAt(pos: number): void {
    this.streamOpened = false;
    this.waiting = false;
    this.waitPos = pos;
    this.shadowPos = pos;
    if (!this.streamPath) {
      this.closeAudio();
      return;
    }
    this.openStreamAt(pos);
  }

  tick(): void {
    if (this.waiting) {
      this.tickWait();
      return;
    }
    if (!this.playing) return;
    if (!this.hasAudio || (this.streaming && !this.streamOpened)) {
      if (this.streaming && this.streamPath) {
        if (this.opening) return;
        this.openTicks += 1;
        if (this.openTicks >= 8) {
          this.openTicks = 0;
          this.resumeAt(this.shadowPos);
        }
      }
      return;
    }
    this.openTicks = 0;
    const a = this.audio;
    this.shadowPos = a.currentTime || 0;
    if (this.streaming) {
      const dd = a.duration;
      if (isFinite(dd) && dd > 0) this.streamDur = dd;
    } else if (this.localDur <= 0 && isFinite(a.duration) && a.duration > 0) {
      this.localDur = a.duration;
    }
    if (!a.ended) return;
    if (this.streaming && this.streamGot > this.streamBuiltBytes) {
      this.resumeAt(this.position());
      return;
    }
    if (this.streaming && !this.streamDone) {
      this.beginWait(this.position(), false);
      return;
    }
    const i = this.nextIndexOnEnd();
    this.endedCount += 1;
    if (i < 0) {
      this.playing = false;
      return;
    }
    this.playIndex(i);
  }

  // ===== 歌词 =====
  lyricPos(): number {
    return this.position();
  }
  lyricIndex(): number {
    return lrcIndexAt(this.lyric.secs, this.lyricPos());
  }
  lyricSungNow(): number {
    return lyricSung(this.lyric, this.lyricPos());
  }
  lyricCount(): number {
    return this.lyric.secs.length;
  }
  lyricTime(i: number): number {
    return i >= 0 && i < this.lyric.secs.length ? this.lyric.secs[i] : -1;
  }
  lyricStageNow(): number {
    const li = this.lyricIndex();
    const hasCur = li >= 0;
    const curT = li >= 0 ? this.lyricTime(li) : this.lyricCount() > 0 ? this.lyricTime(0) : -1;
    const hasNext = li >= 0 && li + 1 < this.lyricCount();
    const nextT = hasNext ? this.lyricTime(li + 1) : -1;
    return lyricStage(this.position(), curT, nextT, hasCur, hasNext);
  }
  lyricProgressNow(): number {
    return lyricProgress(this.lyric, this.lyricPos());
  }

  /** 当前曲目变化后异步加载/刷新歌词（文件可能稍后才落盘，所以会定期重查） */
  async ensureLyric(force = false): Promise<boolean> {
    if (this.lyricBusy) return false;
    const local = this.currentLocal();
    const tag = this.tagAt(this.index);
    const key = `${local}|${this.outDir}|${tag}`;
    const now = Date.now();
    if (!force && key === this.lyricKey && now - this.lyricCheckedAt < 2000) return false;
    if (local === "" && (this.outDir === "" || tag === "")) {
      if (this.lyricKey !== key) {
        this.lyricKey = key;
        this.lyric = emptyLyric();
        this.lyricExists = false;
        this.lyricCheckedAt = now;
        return true;
      }
      return false;
    }
    this.lyricBusy = true;
    try {
      const res = await api.loadLyricFor(local, this.outDir, tag);
      this.lyricBusy = false;
      this.lyricCheckedAt = now;
      const curKey = `${this.currentLocal()}|${this.outDir}|${this.tagAt(this.index)}`;
      if (key !== curKey) return false;
      const changed =
        res.path !== this.lyricKey ||
        res.exists !== this.lyricExists ||
        force;
      this.lyricKey = res.path || key;
      this.lyricExists = res.exists;
      if (changed || res.exists) {
        this.lyric = res.lyric;
        return true;
      }
      return false;
    } catch {
      this.lyricBusy = false;
      return false;
    }
  }
}

export class PlayerBar {
  core: PlayerCore;
  host: PlayerHost;
  private el: HTMLElement;
  private songLbl: HTMLElement;
  private artistLbl: HTMLElement;
  private seekBar: HTMLElement;
  private seekFill: HTMLElement;
  private seekHead: HTMLElement;
  private seekHint: HTMLElement;
  private timeLbl: HTMLElement;
  private btnPlay: HTMLButtonElement;
  private btnLoop: HTMLButtonElement;
  private volLbl: HTMLElement;
  private volSld: HTMLInputElement;
  private btnLyr: HTMLButtonElement;
  private btnList: HTMLButtonElement;
  private playlistPop: HTMLElement;
  private lyricPop: HTMLElement;
  private lrcList: HTMLElement;
  private lrcPin: HTMLElement;
  private lrcBack: HTMLElement;
  private lrcEmpty: HTMLElement;
  private lrcStage: HTMLElement;

  private popOpen: "none" | "list" | "lyric" = "none";
  private lrcPinned = false;
  private lrcWheel = 0;
  private lastLrcLine = -999;
  private lastTrackKey = "";
  private lrcLines: { el: HTMLElement; line: number; chars: number; text: string }[] = [];
  private lyricBuiltFor: Lyric | null = null;
  private lyricRefreshPending = false;

  constructor(host: PlayerHost) {
    this.host = host;
    this.core = new PlayerCore();
    this.el = document.getElementById("pbar")!;
    this.songLbl = document.getElementById("songLbl")!;
    this.artistLbl = document.getElementById("artistLbl")!;
    this.seekBar = document.getElementById("seekBar")!;
    this.seekFill = document.getElementById("seekFill")!;
    this.seekHead = document.getElementById("seekHead")!;
    this.seekHint = document.getElementById("seekHint")!;
    this.timeLbl = document.getElementById("timeLbl")!;
    this.btnPlay = document.getElementById("btnPlay") as HTMLButtonElement;
    this.btnLoop = document.getElementById("btnLoop") as HTMLButtonElement;
    this.volLbl = document.getElementById("volLbl")!;
    this.volSld = document.getElementById("volSld") as HTMLInputElement;
    this.btnLyr = document.getElementById("btnLyr") as HTMLButtonElement;
    this.btnList = document.getElementById("btnList") as HTMLButtonElement;
    this.playlistPop = document.getElementById("playlistPop")!;
    this.lyricPop = document.getElementById("lyricPop")!;
    this.lrcList = document.getElementById("lrcList")!;
    this.lrcPin = document.getElementById("lrcPin")!;
    this.lrcBack = document.getElementById("lrcBack")!;
    this.lrcEmpty = document.getElementById("lrcEmpty")!;
    this.lrcStage = document.getElementById("lrcStage")!;

    document.getElementById("btnPrev")!.addEventListener("click", () => {
      this.core.prev();
      this.afterAction();
    });
    this.btnPlay.addEventListener("click", () => {
      this.core.toggle();
      this.afterAction();
    });
    document.getElementById("btnNext")!.addEventListener("click", () => {
      this.core.next();
      this.afterAction();
    });
    this.btnLoop.addEventListener("click", () => {
      this.core.loopMode = (this.core.loopMode + 1) % 3;
      this.applyLoopVisual();
      this.host.onStateChange();
      const names = ["关", "列表", "单曲"];
      this.host.setStatus(`循环模式：${names[this.core.loopMode]}`);
    });
    this.volSld.addEventListener("input", () => {
      const v = Number(this.volSld.value);
      this.core.setVolume(v / 100);
      this.volLbl.textContent = `${v}%`;
      this.host.onStateChange();
    });
    document.getElementById("btnRescan")!.addEventListener("click", () => {
      void this.rescan();
    });
    this.btnLyr.addEventListener("click", () => {
      this.togglePop("lyric");
    });
    this.btnList.addEventListener("click", () => {
      this.togglePop("list");
    });

    // 进度条交互
    this.seekBar.addEventListener("click", (ev) => {
      const rect = this.seekBar.getBoundingClientRect();
      const rr = Math.max(0, Math.min(1, (ev.clientX - rect.left) / rect.width));
      const cy = ev.clientY - rect.top;
      const h = rect.height;
      const barCenter = h / 2 - 4;
      if (Math.abs(cy - barCenter) <= 4 + 5) {
        if (this.core.canSeek()) {
          const ok = this.core.seekRatio(rr);
          if (ok) {
            this.host.setStatus(
              `已跳到 ${fmtTime(this.core.position())} / ${fmtTime(this.core.duration())}（${Math.round(rr * 100)}%）`,
            );
          } else {
            this.host.setStatus("这次没跳成（这首没读出时长？）");
          }
        } else if (this.core.streaming) {
          this.host.setStatus(
            `这首还在边下边播（已下 ${Math.round(this.core.bufRatio() * 100)}%）-> 拖到还没下到的地方会自动停下等缓冲`,
          );
        } else {
          this.host.setStatus("先播一首再拖进度");
        }
      }
    });

    // 歌词面板交互
    this.lyricPop.addEventListener("wheel", (ev) => {
      ev.preventDefault();
      const l = this.core.lyric;
      const max = l.untimed ? this.lrcLines.length + 2 : 60;
      this.lrcWheel += (ev.deltaY / 100) * 0.6 * 3;
      this.lrcWheel = Math.max(-max, Math.min(max, this.lrcWheel));
      this.renderLyricScroll();
    });
    this.lrcPin.addEventListener("click", (ev) => {
      ev.stopPropagation();
      this.lrcPinned = !this.lrcPinned;
      this.lrcPin.textContent = this.lrcPinned ? "已固定" : "固定";
      this.lrcPin.classList.toggle("pinned", this.lrcPinned);
    });
    this.lrcBack.addEventListener("click", (ev) => {
      ev.stopPropagation();
      this.lrcWheel = 0;
      this.renderLyricScroll();
    });
    document.getElementById("btnFetchLyric")!.addEventListener("click", (ev) => {
      ev.stopPropagation();
      const tag = this.curTag() || stripExt(baseName(this.core.currentName()));
      this.host.onLyricFetch(tag);
    });
    this.lrcList.addEventListener("click", (ev) => {
      const target = (ev.target as HTMLElement).closest(".lrc-line") as HTMLElement | null;
      if (!target) return;
      const line = Number(target.dataset.line);
      if (line < 0 || Number.isNaN(line)) return;
      const t = this.core.lyricTime(line);
      if (t < 0) return;
      if (this.core.canSeek()) {
        const ok = this.core.seekSeconds(t);
        if (ok) this.host.setStatus(`跳到第 ${line + 1} 句（${fmtTime(t)}）`);
      } else {
        this.host.setStatus("先播一首，再点歌词跳");
      }
    });
    // 点击面板外关闭弹层（固定状态除外）
    document.addEventListener("mousedown", (ev) => {
      if (this.popOpen === "none") return;
      const target = ev.target as HTMLElement;
      if (this.playlistPop.contains(target) || this.lyricPop.contains(target)) return;
      if (target.closest("#btnLyr") || target.closest("#btnList")) return;
      if (this.popOpen === "lyric" && this.lrcPinned) return;
      this.closePop();
    });
    this.playlistPop.addEventListener("contextmenu", (ev) => {
      ev.preventDefault();
      const el = (ev.target as HTMLElement).closest(".pl-item") as HTMLElement | null;
      const row = el ? Number(el.dataset.row) : -1;
      this.openPlaylistMenu(row, ev.clientX, ev.clientY);
    });
    this.playlistPop.addEventListener("dblclick", (ev) => {
      const el = (ev.target as HTMLElement).closest(".pl-item") as HTMLElement | null;
      if (!el) return;
      const row = Number(el.dataset.row);
      if (row >= 0 && row < this.core.count()) {
        this.core.playIndex(row);
        this.afterAction();
      }
    });
    this.applyLoopVisual();
    this.updateVolumeUi();
  }

  isPopOpen(): boolean {
    return this.popOpen !== "none";
  }

  closePop(): void {
    this.popOpen = "none";
    this.playlistPop.classList.add("hidden");
    this.lyricPop.classList.add("hidden");
  }

  togglePop(kind: "list" | "lyric"): void {
    if (this.popOpen === kind) {
      this.closePop();
      return;
    }
    this.popOpen = kind;
    this.playlistPop.classList.toggle("hidden", kind !== "list");
    this.lyricPop.classList.toggle("hidden", kind !== "lyric");
    if (kind === "list") this.renderPlaylist();
    if (kind === "lyric") {
      this.lrcWheel = 0;
      this.lastLrcLine = -999;
      this.lyricBuiltFor = null;
      void this.refreshLyric(true);
    }
  }

  onEscape(): boolean {
    if (this.popOpen !== "none" && !(this.popOpen === "lyric" && false)) {
      this.closePop();
      return true;
    }
    return false;
  }

  private afterAction(): void {
    this.refreshTrackStatus(true);
    this.updateUi();
  }

  setVolumePct(v: number): void {
    const vv = Math.max(0, Math.min(100, Math.round(v)));
    this.core.setVolume(vv / 100);
    this.volSld.value = String(vv);
    this.volLbl.textContent = `${vv}%`;
  }

  setLoopMode(m: number): void {
    this.core.loopMode = Math.max(0, Math.min(2, Math.round(m)));
    this.applyLoopVisual();
  }

  private applyLoopVisual(): void {
    const m = this.core.loopMode;
    this.btnLoop.textContent = ["关", "列表", "单曲"][m];
    this.btnLoop.classList.toggle("active", m !== LOOP_OFF);
    this.btnLoop.title = `循环：${["关", "列表", "单曲"][m]}（点一下切一档）`;
  }

  private updateVolumeUi(): void {
    this.volSld.value = String(Math.round(this.core.volume * 100));
    this.volLbl.textContent = `${Math.round(this.core.volume * 100)}%`;
  }

  async rescan(): Promise<void> {
    const outdir = this.host.getOutdir();
    this.host.setStatus("正在扫描下载目录…", 1200);
    await this.core.close();
    try {
      await api.ensureDir(outdir);
      const files = await api.listDownloaded(outdir);
      const audio = files.filter((f) => f.isAudio).map((f) => f.path);
      audio.sort((a, b) => {
        const na = baseName(a).toLowerCase();
        const nb = baseName(b).toLowerCase();
        return na < nb ? -1 : na > nb ? 1 : 0;
      });
      this.core.setScanList(audio);
      this.host.setStatus(`播放列表已刷新：找到 ${audio.length} 首`);
    } catch {
      this.host.setStatus("扫描下载目录失败");
    }
  }

  playTable(rows: Song[], start: number, locals: string[], outdir: string, tags: string[]): boolean {
    const names = rows.map((s) => `${s.name} - ${s.artist}`);
    this.core.setQueue(names, locals, tags, outdir);
    const ok = this.core.playIndex(start);
    if (ok) {
      this.lastTrackKey = "";
      this.refreshTrackStatus(true);
    }
    this.updateUi();
    return ok;
  }

  setLocals(locals: string[]): void {
    this.core.setLocals(locals);
    if (this.popOpen === "list") this.renderPlaylist();
  }

  queueLocal(i: number): string {
    return this.core.localFileAt(i);
  }

  curTag(): string {
    return this.core.tagAt(this.core.index);
  }

  clearPlaylist(): void {
    this.core.clearQueue();
    this.renderPlaylist();
  }

  shutdown(): void {
    this.core.close();
  }

  fillStream(got: number, total: number): void {
    this.core.feedBuffer(got, total);
  }

  onTick(): void {
    this.core.tick();
    const want = this.core.takeStreamRequest();
    if (want >= 0) {
      this.host.requestStream(want);
    }
    this.updateUi();
    if (this.popOpen === "lyric") {
      void this.refreshLyric(false);
    }
    this.refreshTrackStatus(false);
  }

  private refreshTrackStatus(force: boolean): void {
    const name = this.core.currentName();
    const key = `${this.core.index}|${name}`;
    if (this.core.err) {
      this.host.setStatus(this.core.err, 2000);
      return;
    }
    if (this.core.index >= 0 && (force || key !== this.lastTrackKey)) {
      this.lastTrackKey = key;
      this.host.setStatus(`正在播：${name}`, 2500);
      this.lastLrcLine = -999;
      this.lyricBuiltFor = null;
      this.lrcWheel = 0;
    }
  }

  private updateUi(): void {
    const c = this.core;
    const playing = c.playing && !c.waiting;
    this.el.classList.toggle("playing", playing);
    // 曲目信息
    if (c.count() === 0) {
      this.songLbl.textContent = "双击表格里的一首就能听（没下过的会边下边播）";
      this.artistLbl.textContent = "下几首就有得听了（也可以双击表格里的一首）";
    } else {
      const [title, artist] = splitTitleArtist(c.currentName());
      this.songLbl.textContent = title || c.currentName() || "准备好了";
      if (c.err && !c.playing) this.artistLbl.textContent = c.err;
      else if (artist === "") this.artistLbl.textContent = c.playing ? "正在播放" : "已暂停";
      else this.artistLbl.textContent = artist;
    }
    const dur = c.duration();
    const pos = c.position();
    this.timeLbl.textContent = `${fmtTime(pos)} / ${fmtTime(dur)}`;
    const ratio = c.ratio();
    this.seekFill.style.width = `${(ratio * 100).toFixed(2)}%`;
    this.seekHead.style.left = `${(ratio * 100).toFixed(2)}%`;
    if (c.streaming) {
      const pct = Math.floor(c.bufRatio() * 100);
      this.seekHint.textContent = c.waiting
        ? `缓冲中 ${pct}%（够了自动接着播）`
        : `边下边播 ${pct}%（下完就能随便拖）`;
    } else {
      this.seekHint.textContent = "";
    }
    this.btnPlay.innerHTML = playing
      ? `<svg viewBox="0 0 24 24" width="18" height="18"><path d="M7 5h4v14H7zM13 5h4v14h-4z" fill="currentColor"/></svg>`
      : `<svg viewBox="0 0 24 24" width="18" height="18"><path d="M8 5l11 7-11 7z" fill="currentColor"/></svg>`;
    this.btnPlay.title = "播放 / 暂停";
    // 音量与循环可能被外部改
    if (Math.round(c.volume * 100) !== Number(this.volSld.value)) this.updateVolumeUi();
    if (this.popOpen === "lyric") this.renderLyric();
  }

  private async refreshLyric(force: boolean): Promise<void> {
    if (this.lyricRefreshPending) return;
    this.lyricRefreshPending = true;
    try {
      await this.core.ensureLyric(force);
    } finally {
      this.lyricRefreshPending = false;
    }
    if (this.popOpen === "lyric") this.renderLyric();
  }

  private renderPlaylist(): void {
    const c = this.core;
    const n = c.count();
    this.playlistPop.innerHTML = "";
    if (n === 0) {
      const empty = document.createElement("div");
      empty.className = "pl-empty";
      empty.textContent = "播放列表是空的（双击搜索结果里的歌，或点「重扫」）";
      this.playlistPop.appendChild(empty);
      return;
    }
    for (let i = 0; i < n; i++) {
      const item = document.createElement("div");
      item.className = "pl-item" + (i === c.index ? " current" : "");
      item.dataset.row = String(i);
      item.textContent = `${i + 1}. ${c.nameAt(i)}${c.localAt(i) ? "" : "（边下边播）"}`;
      this.playlistPop.appendChild(item);
    }
  }

  private openPlaylistMenu(row: number, x: number, y: number): void {
    import("./ui").then(({ showContextMenu }) => {
      void (async () => {
        const c = this.core;
        const hasRow = row >= 0 && row < c.count();
        const path = hasRow ? c.localAt(row) : "";
        const items: import("./ui").CtxItem[] = [];
        if (hasRow) {
          items.push({ label: "播放这首", id: "play", disabled: row === c.index });
          items.push({ label: "复制「歌名 - 歌手」", id: "copy" });
          items.push({ sep: true });
          items.push({ label: "在资源管理器里定位", id: "reveal", disabled: !path });
          items.push({ label: "删除本地文件…", id: "delfile", disabled: !path });
          items.push({ sep: true });
        }
        items.push({ label: "打开下载目录", id: "open" });
        items.push({ sep: true });
        items.push({ label: "清空列表（不动文件）", id: "clearall", disabled: c.count() === 0 });
        items.push({ label: "删除全部本地文件…", id: "delall", disabled: c.localCount() === 0 });
        showContextMenu(items, x, y, (id) => {
          void this.onPlaylistMenu(id, row, path);
        });
      })();
    });
  }

  private async onPlaylistMenu(id: string, row: number, path: string): Promise<void> {
    const c = this.core;
    const outdir = this.host.getOutdir();
    if (id === "play") {
      if (row >= 0 && row < c.count()) {
        c.playIndex(row);
        this.afterAction();
      }
      this.closePop();
    } else if (id === "copy") {
      const nm = c.nameAt(row);
      await copyText(nm);
      this.host.setStatus(`已复制：${nm}`);
    } else if (id === "open") {
      const ok = await api.openFolder(outdir);
      if (!ok) this.host.setStatus(`打开目录失败：${outdir}`);
    } else if (id === "reveal") {
      if (!path) return;
      const ok = await api.revealInFolder(path);
      this.host.setStatus(ok ? `已在资源管理器里定位：${path}` : `定位失败：${path}`);
    } else if (id === "delfile") {
      if (!path) return;
      const ok = await confirmDialog({
        title: "删除本地文件",
        lines: [
          "要删掉这一首的本地文件吗？",
          baseName(path),
          path,
          "（会同时删掉同名 .lrc 歌词；不进回收站，删了就没了）",
        ],
        okText: "删除",
        danger: true,
      });
      if (!ok) return;
      const n = await api.deleteFiles([path]);
      if (n > 0) {
        const stem = stripExt(path);
        let ldn = 0;
        ldn += await api.deleteFiles([`${stem}.lrc`]);
        await api.deleteFiles([`${stem}.lrcx`]);
        await this.rescan();
        this.host.setStatus(`已删除：${path}${ldn > 0 ? "（含同名歌词）" : ""}`);
      } else {
        this.host.setStatus(`删除失败：${path}（若正在播放它 -> 先切到别的歌再删）`);
      }
      this.closePop();
    } else if (id === "clearall") {
      this.clearPlaylist();
      this.host.setStatus("播放列表已清空（文件没动；想重新载入下载目录就点「重扫」）");
      this.closePop();
    } else if (id === "delall") {
      const files: string[] = [];
      for (let i = 0; i < c.count(); i++) {
        const lp = c.localFileAt(i);
        if (lp) files.push(lp);
      }
      const uniq = Array.from(new Set(files));
      if (uniq.length === 0) {
        this.host.setStatus("列表里没有已下载的文件");
        return;
      }
      const ok = await confirmDialog({
        title: "删除全部本地文件",
        lines: [
          `会删掉列表里 ${uniq.length} 个已下载的文件及其同名 .lrc 歌词（不可撤销）。`,
          "删完会清空播放列表；下载目录里不在这个列表的文件、历史记录都不受影响。",
        ],
        okText: "删除",
        danger: true,
      });
      if (!ok) return;
      this.host.onClearQueueRows();
      c.clearQueue();
      let dn = 0;
      let ln = 0;
      for (const f of uniq) {
        dn += await api.deleteFiles([f]);
        ln += await api.deleteFiles([`${stripExt(f)}.lrc`]);
        await api.deleteFiles([`${stripExt(f)}.lrcx`]);
      }
      this.host.setStatus(
        `已删除音频 ${dn} 个${ln > 0 ? `，歌词 ${ln} 个` : ""}；播放列表已清空（历史保留）`,
      );
      this.closePop();
    }
  }

  private buildLyricDom(): void {
    const l = this.core.lyric;
    this.lyricBuiltFor = l;
    this.lrcList.innerHTML = "";
    this.lrcLines = [];
    const has = l.secs.length > 0;
    this.lrcEmpty.classList.toggle("hidden", has);
    this.lrcList.classList.toggle("hidden", !has);
    this.lrcStage.classList.toggle("hidden", !has || l.untimed);
    this.lrcPin.classList.toggle("hidden", !has);
    if (!has) return;
    for (let i = 0; i < l.texts.length; i++) {
      const el = document.createElement("div");
      el.className = "lrc-line";
      el.dataset.line = String(l.untimed ? -1 : i);
      el.textContent = l.texts[i] || " ";
      const chars = Array.from(l.texts[i]).length;
      this.lrcList.appendChild(el);
      this.lrcLines.push({ el, line: l.untimed ? -1 : i, chars, text: l.texts[i] });
    }
  }

  private renderLyric(): void {
    const c = this.core;
    const l = c.lyric;
    if (this.lyricBuiltFor !== l) {
      this.buildLyricDom();
      this.lastLrcLine = -999;
    }
    const has = l.secs.length > 0;
    if (!has) {
      this.lrcBack.classList.add("hidden");
      return;
    }
    const li = l.untimed ? -1 : c.lyricIndex();
    if (li !== this.lastLrcLine) {
      this.lastLrcLine = li;
      this.lrcWheel *= 0.5;
    }
    const sung = c.lyricSungNow();
    let curEl: HTMLElement | null = null;
    let charsBefore = 0;
    for (let i = 0; i < this.lrcLines.length; i++) {
      const row = this.lrcLines[i];
      row.el.classList.remove("cur", "near");
      if (l.untimed) {
        row.el.style.removeProperty("--sung");
        continue;
      }
      if (row.line === li) {
        curEl = row.el;
        row.el.classList.add("cur");
        const rch = Math.max(1, row.chars);
        const here = Math.max(0, Math.min(rch, sung - charsBefore));
        const pct = (here / rch) * 100;
        row.el.style.setProperty("--sung", `${pct.toFixed(1)}%`);
        charsBefore += row.chars;
      } else {
        row.el.style.removeProperty("--sung");
        if (Math.abs(row.line - li) === 1) row.el.classList.add("near");
      }
    }
    // 滚动定位
    const containerH = this.lrcList.clientHeight;
    let offset = 0;
    if (li >= 0 && curEl) {
      offset = curEl.offsetTop + curEl.offsetHeight / 2 - containerH / 2;
    }
    offset += this.lrcWheel * 26;
    if (l.untimed) offset = this.lrcWheel * 26;
    this.lrcList.style.transform = `translateY(${-offset}px)`;
    this.lrcBack.classList.toggle("hidden", Math.abs(this.lrcWheel) <= 2);
    this.lrcBack.textContent = l.untimed ? "回到开头" : "回到当前句";
    // 前奏 / 间奏提示
    const stage = c.lyricStageNow();
    this.lrcStage.textContent = stage === 1 ? "前奏中…" : stage === 2 ? "间奏中…" : "";
  }

  private renderLyricScroll(): void {
    this.renderLyric();
  }
}
