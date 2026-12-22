import { describe, expect, it } from "vitest";
import type { ProjectView, WorktreeView } from "../api/types";
import { branchTitle, desk, facts, first, reason, search, title } from "./desk";

const NOW = 1_000_000_000;

function wt(over: Partial<WorktreeView> = {}): WorktreeView {
  return {
    key: over.label ?? "k",
    label: "x",
    branch: "feat/x",
    path: "/w/x",
    main: false,
    summary: "off",
    keep_running: false,
    instances: {},
    runs: {},
    unseen: false,
    pictures: [],
    work: { commit: "c", subject: "s", committed_at: NOW - 600, changed_at: NOW - 600, ahead: 2, behind: 0, uncommitted: 0, files: 3, added: 1, removed: 1, merged: false },
    ...over,
  };
}

function project(label: string, worktrees: WorktreeView[]): ProjectView {
  return { id: label, label, name: label, path: `/r/${label}`, recipe: { steps: [] }, problems: [], columns: [], history: [], pages: ["/"], worktrees };
}

describe("branch titles", () => {
  it("reads as words, without who or what kind", () => {
    expect(branchTitle("feat/update-button")).toBe("Update button");
    expect(branchTitle("t3/finish-m5-milestone")).toBe("Finish m5 milestone");
    expect(branchTitle("claude/fix/login-loop")).toBe("Login loop");
    expect(branchTitle("search_box")).toBe("Search box");
    expect(branchTitle("sam/checkout")).toBe("Sam / checkout");
  });

  it("drops the random ending some tools add, and gives up on a hash", () => {
    expect(branchTitle("claude/teal-page-1f3a9c2e")).toBe("Teal page");
    expect(branchTitle("codex/0d818072")).toBeNull();
    expect(branchTitle("release-2026")).toBe("Release 2026");
    expect(branchTitle("fix/facade")).toBe("Facade");
    expect(branchTitle(undefined)).toBeNull();
  });

  it("falls back to its own last commit", () => {
    expect(title(wt({ branch: "codex/0d818072", work: { ...wt().work!, subject: "Add dark mode" } }))).toBe("Add dark mode");
    expect(title(wt({ main: true, branch: "main" }))).toBe("Main checkout");
  });
});

describe("reasons", () => {
  it("say the most urgent thing first", () => {
    const failed = wt({ unseen: true, summary: "failed", instances: { web: { state: "failed", reason: { type: "exited", code: 1 }, since: NOW, cause: "port 3000 is already in use" } } });
    expect(reason(failed, NOW)).toEqual({ text: "web didn’t start: port 3000 is already in use", tone: "bad" });
    const broken = wt({ summary: "running", unseen: true, pictures: [{ page: "/", at: 1, commit: "", phone: true, status: 500 }] });
    expect(reason(broken, NOW).text).toBe("Its page answers 500");
    expect(reason(wt({ unseen: true, work: { ...wt().work!, agent: "Claude" } }), NOW).text).toBe("Claude changed it 10 min ago");
    expect(reason(wt({ unseen: true, work: { ...wt().work!, agent: "Claude", uncommitted: 2, changed_at: NOW - 20 } }), NOW).text).toBe("Claude is working on it");
    expect(reason(wt({ summary: "running", stops_at: NOW + 24 * 60 }), NOW)).toEqual({ text: "Running, stops in 24 min", tone: "on" });
  });
});

describe("the desk", () => {
  const a = wt({ label: "a", unseen: true });
  const b = wt({ label: "b", summary: "running", since: NOW - 60 });
  const c = wt({ label: "c", work: { ...wt().work!, changed_at: NOW - 3600 } });
  const old = wt({ label: "old", work: { ...wt().work!, changed_at: NOW - 40 * 86_400 } });
  const done = wt({ label: "done", work: { ...wt().work!, merged: true } });
  const main = wt({ label: "main", main: true });
  const projects = [project("shop", [main, a, b, c, old, done])];

  it("puts each branch in one place, and leaves out what is old or finished", () => {
    const d = desk(projects, NOW);
    expect(d.look.map((i) => i.w.label)).toEqual(["a"]);
    expect(d.on.map((i) => i.w.label)).toEqual(["b"]);
    expect(d.recent.map((i) => i.w.label)).toEqual(["c"]);
    expect(first(d)?.w.label).toBe("a");
  });

  it("says who and when in few words, so the time is never cut", () => {
    const claude = { ...wt().work!, agent: "Claude", changed_at: NOW - 21 * 60 };
    const d = desk([project("shop", [wt({ label: "a", work: claude }), wt({ label: "b", summary: "running", stops_at: NOW + 24 * 60 })])], NOW);
    expect(d.recent[0].reason).toBe("By Claude 21 min ago");
    expect(d.on[0].reason).toBe("Stops in 24 min");
  });

  it("keeps the open branch where it was", () => {
    const seen = [project("shop", [{ ...a, unseen: false }, b])];
    const d = desk(seen, NOW, { id: "shop/a", group: "look" });
    expect(d.look.map((i) => i.w.label)).toEqual(["a"]);
  });

  it("finds by words in any order", () => {
    const list = [project("shop", [main, a]), project("blog", [wt({ label: "teal", branch: "codex/teal-page" })])];
    expect(search(list, "page blog", NOW).map((i) => i.w.label)).toEqual(["teal"]);
    expect(search(list, "shop", NOW).length).toBe(2);
    expect(search(list, "nothing", NOW)).toEqual([]);
  });

  it("sums a branch up", () => {
    expect(facts(a)).toBe("2 commits, 3 files");
    expect(facts(wt({ work: { ...wt().work!, ahead: 0, files: 0 } }))).toBe("nothing of its own yet");
  });
});
