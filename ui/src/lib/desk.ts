// The desk: which branches matter now, in what order, and why, in words
// (ADR-0004). Pure functions over the snapshot.

import type { ProjectView, WorktreeView } from "../api/types";
import { ago, duration, stateWord, type Tone } from "./format";
import { mainStep } from "./recipe";

export type Group = "look" | "on" | "recent";

export interface Item {
  id: string;
  project: ProjectView;
  w: WorktreeView;
  group: Group;
  title: string;
  /** Under the title: the project, or for a main checkout, that it is one. */
  where: string;
  reason: string;
  tone: Tone;
}

/** How long a branch stays among the recent ones. */
export const RECENT = 14 * 86_400;
/** Changes this fresh, not committed yet, mean someone is at it. */
const AT_IT = 120;

/** Prefixes that say who or what kind, not what it is about. */
const KINDS = /^(feat|feature|fix|bugfix|hotfix|chore|docs|refactor|perf|test|tests|build|ci|style|wip|claude|codex|cursor|copilot|gemini|jules|devin|opencode|amp|grok|t3|t3code|agent|agents|worktree|users?)$/i;

/** Words that are said letter by letter. */
const LETTERS = new Set(["ai", "api", "cdn", "cli", "cms", "css", "csv", "db", "dns", "html", "http", "json", "jwt", "mcp", "pdf", "rss", "sdk", "seo", "sql", "sso", "svg", "ui", "url", "ux", "xml"]);

/** A branch as a title: "feat/update-button" is "Update button". Null when the
 *  name says nothing (a hash). */
export function branchTitle(branch: string | undefined): string | null {
  if (!branch) return null;
  const parts = branch.split("/").filter(Boolean);
  while (parts.length > 1 && KINDS.test(parts[0])) parts.shift();
  const words = parts
    .join(" / ")
    // The random ending some tools add: "-1f3a9c2e".
    .replace(/[-_](?=[0-9a-f]*\d)[0-9a-f]{6,}$/i, "")
    .replace(/(?<=[^\s])[-_]+(?=[^\s])/g, " ")
    .trim();
  if (!words || /^(?=.*\d)[0-9a-f]{6,}$/i.test(words)) return null;
  const said = words.replace(/\b[a-z]+\b/g, (x) => (LETTERS.has(x) ? x.toUpperCase() : x));
  return said[0].toUpperCase() + said.slice(1);
}

export function title(w: WorktreeView): string {
  if (w.main) return "Main checkout";
  return branchTitle(w.branch) ?? (w.work && w.work.ahead > 0 && w.work.subject ? w.work.subject : w.label);
}

/** The step that failed, or that others wait for. */
export function failedStep(w: WorktreeView): string | undefined {
  return Object.entries(w.instances).find(([, i]) => i.state === "failed")?.[0];
}

/** What the last run of each action left broken. */
export function failedRun(w: WorktreeView): string | undefined {
  return Object.entries(w.runs).find(([, r]) => r.status === "failed")?.[0];
}

/** Why a step failed, to finish "web didn’t start: …". */
export function why(w: WorktreeView, step: string): string {
  const i = w.instances[step];
  return i ? (i.cause ?? stateWord(i)) : "";
}

export function changedBy(w: WorktreeView, now: number): string | null {
  const k = w.work;
  if (!k) return null;
  if (k.uncommitted > 0 && now - k.changed_at < AT_IT) return k.agent ? `${k.agent} is working on it` : "Being changed right now";
  return k.agent && (k.ahead > 0 || k.uncommitted > 0) ? `${k.agent} changed it ${ago(k.changed_at, now)}` : `Changed ${ago(k.changed_at, now)}`;
}

/** What its page said, when that is a problem. */
export function pageProblem(w: WorktreeView): string | null {
  const bad = w.pictures.find((p) => (p.status ?? 200) >= 400);
  if (!bad) return null;
  return `${bad.page === "/" ? "Its page" : bad.page} answers ${bad.status}`;
}

/** "Running, stops in 24 min". */
export function runningText(w: WorktreeView, now: number): string {
  if (w.keep_running) return "Running until you stop it";
  if (w.stops_at) return `Running, stops in ${duration(Math.max(0, w.stops_at - now))}`;
  return w.since ? `Running for ${duration(now - w.since)}` : "Running";
}

/** The one line that says why a branch is where it is, and its colour. */
export function reason(w: WorktreeView, now: number): { text: string; tone: Tone } {
  const step = failedStep(w);
  if (step) {
    const cause = why(w, step);
    return { text: `${step} didn’t start${cause ? `: ${cause}` : ""}`, tone: "bad" };
  }
  if (w.summary === "starting") return { text: "Starting", tone: "busy" };
  const on = w.summary === "running";
  if (on) {
    const problem = pageProblem(w);
    if (problem) return { text: problem, tone: "bad" };
  }
  if (w.unseen) return { text: changedBy(w, now) ?? "New", tone: on ? "on" : "off" };
  if (on) return { text: runningText(w, now), tone: "on" };
  const run = failedRun(w);
  if (run) return { text: `${run} failed ${ago(w.runs[run].finished_at ?? w.runs[run].started_at, now)}`, tone: "bad" };
  if (w.work?.merged) return { text: "Finished: its work is in the main branch", tone: "off" };
  return { text: changedBy(w, now) ?? "", tone: "off" };
}

export function hasApp(p: ProjectView): boolean {
  return mainStep(p.recipe) !== undefined;
}

/** In a list of several projects, a main checkout goes by its project's name:
 *  "Main checkout" five times tells nothing apart. */
function names(p: ProjectView, w: WorktreeView): { title: string; where: string } {
  return w.main ? { title: p.label, where: title(w) } : { title: title(w), where: p.label };
}

export function itemId(p: ProjectView, w: WorktreeView): string {
  return `${p.id}/${w.key}`;
}

/** Everything the desk lists. `held` keeps the open branch where it was when it
 *  was opened, so looking at it does not make it jump away. */
export function desk(projects: ProjectView[], now: number, held?: { id: string; group: Group } | null): Record<Group, Item[]> {
  const out: Record<Group, Item[]> = { look: [], on: [], recent: [] };
  for (const project of projects) {
    for (const w of project.worktrees) {
      const id = itemId(project, w);
      const active = w.summary === "running" || w.summary === "starting";
      const changed = w.work?.changed_at ?? 0;
      let group: Group | null = null;
      if (w.unseen || w.summary === "failed") group = "look";
      else if (active) group = "on";
      else if (!w.work?.merged && now - changed < RECENT && (!w.main || hasApp(project))) group = "recent";
      if (held?.id === id) group = held.group;
      if (!group) continue;
      const r = reason(w, now);
      const step = failedStep(w);
      // Short, so the time is never cut: the heading says it runs, the red
      // picture that it failed, and the row that someone changed it.
      const cause = step && why(w, step);
      const text = cause ? cause[0].toUpperCase() + cause.slice(1) : r.text.replace(/^Running, s/, "S").replace(/^(\w+) changed it /, "By $1 ");
      out[group].push({ id, project, w, group, ...names(project, w), reason: text, tone: r.tone });
    }
  }
  const at = (i: Item) => Math.max(i.w.work?.changed_at ?? 0, i.w.summary === "failed" ? (i.w.instances[failedStep(i.w) ?? ""]?.since ?? 0) : 0);
  out.look.sort((a, b) => at(b) - at(a));
  // What runs keeps its place: the newest start last would make rows jump.
  out.on.sort((a, b) => a.project.label.localeCompare(b.project.label) || Number(b.w.main) - Number(a.w.main) || a.title.localeCompare(b.title));
  out.recent.sort((a, b) => at(b) - at(a));
  return out;
}

/** What to show when nothing is chosen: the first that wants a look, else what
 *  runs, else the latest work. */
export function first(d: Record<Group, Item[]>): Item | undefined {
  return d.look[0] ?? d.on[0] ?? d.recent[0];
}

export function count(n: number, one: string, many = `${one}s`): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** "3 commits, 7 files, 2 not committed". */
export function facts(w: WorktreeView): string {
  const k = w.work;
  if (!k) return "";
  const out: string[] = [];
  if (!w.main && k.ahead > 0) out.push(count(k.ahead, "commit"), count(k.files, "file"));
  if (k.uncommitted > 0) out.push(`${count(k.uncommitted, "file")} not committed`);
  if (out.length === 0 && !w.main) out.push("nothing of its own yet");
  return out.join(", ");
}

/** Finds branches and projects by words, in any order: every word must be there. */
export function search(projects: ProjectView[], text: string, now: number): Item[] {
  const words = text.toLowerCase().split(/[\s/]+/).filter(Boolean);
  const all: { item: Item; score: number }[] = [];
  for (const project of projects) {
    for (const w of project.worktrees) {
      // "checkout" looks for a branch about it, not for every main checkout.
      const name = `${w.main ? "" : title(w)} ${w.branch ?? ""} ${w.label}`.toLowerCase().trim();
      const rest = `${project.label} ${w.work?.subject ?? ""} ${w.work?.agent ?? ""}`.toLowerCase();
      if (!words.every((x) => name.includes(x) || rest.includes(x))) continue;
      const r = reason(w, now);
      const recent = Math.max(0, 1 - (now - (w.work?.changed_at ?? 0)) / RECENT);
      const starts = words.filter((x) => name.startsWith(x) || project.label.toLowerCase().startsWith(x)).length;
      const score = starts * 3 + words.filter((x) => name.includes(x)).length * 2 + (w.unseen ? 2 : 0) + (w.summary !== "off" ? 1.5 : 0) + recent + (w.main ? 0.2 : 0);
      all.push({ item: { id: itemId(project, w), project, w, group: "recent", ...names(project, w), reason: r.text, tone: r.tone }, score });
    }
  }
  return all.sort((a, b) => b.score - a.score).map((x) => x.item);
}
