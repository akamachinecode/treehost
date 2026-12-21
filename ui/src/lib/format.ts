import type { InstanceView, RunRecord, Summary } from "../api/types";

/** "2 h", "40 min", "a moment". */
export function duration(seconds: number): string {
  if (seconds < 60) return "a moment";
  const m = Math.floor(seconds / 60);
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60);
  if (h < 48) return `${h} h`;
  return `${Math.floor(h / 24)} days`;
}

export function ago(at: number, now = Date.now() / 1000): string {
  const d = Math.max(0, now - at);
  if (d < 60) return "just now";
  return `${duration(d)} ago`;
}

export type Tone = "on" | "busy" | "bad" | "off";

/** The dot's colour for an instance. */
export function tone(i: Pick<InstanceView, "state">): Tone {
  switch (i.state) {
    case "ready":
      return "on";
    case "done":
      return "on";
    case "waiting":
    case "starting":
    case "stopping":
      return "busy";
    case "failed":
    case "blocked":
      return "bad";
    default:
      return "off";
  }
}

export function summaryTone(s: Summary): Tone {
  return s === "running" ? "on" : s === "starting" ? "busy" : s === "failed" ? "bad" : "off";
}

/** The word for an instance's state, when one is needed (ADR-0003: running
 *  is the green dot and a live address, off is neither). */
export function stateWord(i: InstanceView): string {
  switch (i.state) {
    case "waiting":
      return "waiting";
    case "starting":
      return "starting";
    case "stopping":
      return "stopping";
    case "blocked":
      return `waiting for ${i.by}, which failed`;
    case "failed": {
      const r = i.reason;
      if (r.type === "timed_out") return `no answer after ${r.seconds} s`;
      if (r.type === "spawn") return r.message;
      if (r.signal) return `stopped by signal ${r.signal}`;
      return r.code === undefined ? "exited" : `exited with ${r.code}`;
    }
    case "done":
      return "done";
    case "ready":
      return i.external ? "already running" : "";
    default:
      return "";
  }
}

export function runWord(r: RunRecord): string {
  switch (r.status) {
    case "waiting":
      return "waiting for its services…";
    case "running":
      return "running…";
    case "passed":
      return r.summary ?? (r.finished_at ? `passed in ${secs(r.finished_at - r.started_at)}` : "passed");
    case "failed":
      return r.note ?? r.summary ?? (r.exit_code === undefined ? "failed" : `failed with ${r.exit_code}`);
    case "cancelled":
      return "stopped";
  }
}

function secs(s: number): string {
  return s < 60 ? `${s} s` : duration(s);
}

export interface Span {
  text: string;
  classes: string[];
}

/** Turns terminal output into spans with colour classes; drops other codes. */
export function ansi(text: string): Span[] {
  const out: Span[] = [];
  let classes: string[] = [];
  // eslint-disable-next-line no-control-regex
  const re = /\u001b\[([0-9;?]*)([A-Za-z])|\u001b\][^\u0007\u001b]*(\u0007|\u001b\\)|\u001b[^[\]]|\r/g;
  let last = 0;
  for (let m = re.exec(text); m; m = re.exec(text)) {
    if (m.index > last) out.push({ text: text.slice(last, m.index), classes });
    last = re.lastIndex;
    if (m[2] !== "m") continue;
    const codes = (m[1] || "0").split(";").map((c) => Number(c) || 0);
    let next = [...classes];
    for (const c of codes) {
      if (c === 0) next = [];
      else if (c === 1) next.push("ansi-bold");
      else if (c === 2) next.push("ansi-dim");
      else if (c === 22) next = next.filter((x) => x !== "ansi-bold" && x !== "ansi-dim");
      else if ((c >= 30 && c <= 37) || (c >= 90 && c <= 97)) next = [...next.filter((x) => !/^ansi-\d/.test(x)), `ansi-${c}`];
      else if (c === 39) next = next.filter((x) => !/^ansi-\d/.test(x));
    }
    classes = next;
  }
  if (last < text.length) out.push({ text: text.slice(last), classes });
  return out;
}

/** Initials for a project's tile. */
export function initials(name: string): string {
  const parts = name.split(/[-_\s.]+/).filter(Boolean);
  const s = parts.length > 1 ? parts[0][0] + parts[1][0] : name.slice(0, 2);
  return s.toUpperCase();
}
