import type { Lyric } from "./api";

export function lrcIndexAt(secs: number[], sec: number): number {
  let hit = -1;
  for (let i = 0; i < secs.length; i++) {
    if (secs[i] >= 0) {
      if (secs[i] <= sec) hit = i;
      else return hit;
    }
  }
  return hit;
}

export function wordSung(ws: number[], we: number[], p: number, cnt: number): number {
  const n = ws.length;
  if (n <= 0) return 0;
  let res = 0;
  for (let m = 0; m < n; m++) {
    if (ws[m] <= p) {
      let e = m < we.length ? we[m] : -1;
      const nx = m + 1 < n ? ws[m + 1] : -1;
      if (e <= ws[m] + 0.001) e = nx;
      if (e > ws[m] + 0.001 && nx > ws[m] && e > nx) e = nx;
      if (e <= ws[m] + 0.001) res = m + 1;
      else if (p >= e) res = m + 1;
      else {
        let pr = (p - ws[m]) / (e - ws[m]);
        if (pr > 1) pr = 1;
        res = m + pr;
      }
    }
  }
  return Math.min(res, cnt);
}

export function lyricProgress(l: Lyric, p: number): number {
  const i = lrcIndexAt(l.secs, p);
  if (i < 0) return 0;
  const t0 = l.secs[i];
  const t1 = i + 1 < l.secs.length ? l.secs[i + 1] : t0 + 4;
  const span = t1 - t0;
  if (span <= 0.05) return 0;
  const v = (p - t0) / span;
  return Math.max(0, Math.min(1, v));
}

export function lyricSung(l: Lyric, p: number): number {
  const i = lrcIndexAt(l.secs, p);
  if (i < 0 || i >= l.texts.length) return 0;
  const text = l.texts[i];
  const cnt = Array.from(text).length;
  if (cnt === 0) return 0;
  const ws: number[] = [];
  const we: number[] = [];
  for (let k = 0; k < l.wtLine.length; k++) {
    if (l.wtLine[k] === i) {
      ws.push(l.wtSec[k]);
      we.push(l.wtEnd[k]);
    }
  }
  if (ws.length > 0) return wordSung(ws, we, p, cnt);
  return lyricProgress(l, p) * cnt;
}

export function lyricStage(
  pos: number,
  curT: number,
  nextT: number,
  hasCur: boolean,
  hasNext: boolean,
): number {
  if (!hasCur) return curT - pos > 1.5 ? 1 : 0;
  if (!hasNext) return 0;
  return nextT - pos > 6.0 && pos - curT > 2.5 ? 2 : 0;
}

export function isWideCp(cp: number): boolean {
  if (cp < 0) return false;
  return (
    (cp >= 4352 && cp <= 4447) ||
    (cp >= 11904 && cp <= 42191) ||
    (cp >= 44032 && cp <= 55203) ||
    (cp >= 63744 && cp <= 64255) ||
    (cp >= 65072 && cp <= 65135) ||
    (cp >= 65280 && cp <= 65376) ||
    (cp >= 65504 && cp <= 65510) ||
    cp >= 131072
  );
}

export function wrapUnits(text: string, maxUnits: number): string[] {
  const out: string[] = [];
  if (!text) return out;
  const limit = maxUnits < 4 ? 4 : maxUnits;
  let cur = "";
  let w = 0;
  for (const ch of Array.from(text)) {
    const cw = isWideCp(ch.codePointAt(0) ?? 0) ? 2 : 1;
    if (w + cw > limit && cur !== "") {
      out.push(cur);
      cur = "";
      w = 0;
    }
    cur += ch;
    w += cw;
  }
  if (cur !== "") out.push(cur);
  return out;
}

export function stripExt(name: string): string {
  const base = name.replace(/^.*[\\/]/, "");
  const i = base.lastIndexOf(".");
  if (i <= 0) return base;
  return base.slice(0, i);
}

export function baseName(path: string): string {
  return path.replace(/^.*[\\/]/, "");
}

export function splitTitleArtist(name: string): [string, string] {
  const base = stripExt(name);
  const i = base.lastIndexOf(" - ");
  if (i > 0 && i + 3 < base.length) {
    return [base.slice(0, i), base.slice(i + 3)];
  }
  return [base, ""];
}
