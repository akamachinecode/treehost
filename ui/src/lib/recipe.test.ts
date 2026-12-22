import { describe, expect, it } from "vitest";
import type { Recipe, Step } from "../api/types";
import { columns, commandText, freeName, hasLoop, removeStep, rename, shortlist, splitArgs, suggestions, wouldCycle } from "./recipe";
import { apply } from "../api/store";

const step = (id: string, needs: string[] = []): Step => ({
  id,
  command: { type: "script", name: "dev" },
  kind: "service",
  ready: { type: "address" },
  needs,
});

const shop: Recipe = {
  steps: [step("install"), step("db"), step("api", ["install", "db"]), step("web", ["install", "api"]), step("docs")],
  actions: [{ id: "e2e", command: { type: "script", name: "e2e" }, needs: ["web"] }],
};

describe("recipe", () => {
  it("draws the same columns as the service", () => {
    expect(columns(shop)).toEqual([["install", "db", "docs"], ["api"], ["web"]]);
    expect(columns({ steps: [] })).toEqual([]);
  });

  it("spots loops before they exist", () => {
    expect(wouldCycle(shop, "db", "web")).toBe(true);
    expect(wouldCycle(shop, "docs", "web")).toBe(false);
    expect(hasLoop(shop)).toBe(false);
    const looped = { steps: shop.steps.map((s) => (s.id === "db" ? { ...s, needs: ["web"] } : s)) };
    expect(hasLoop(looped)).toBe(true);
  });

  it("renames and removes everywhere", () => {
    const r = rename(shop, "api", "backend");
    expect(r.steps.find((s) => s.id === "web")?.needs).toEqual(["install", "backend"]);
    const d = removeStep(shop, "web");
    expect(d.actions?.[0].needs).toEqual([]);
    expect(d.steps.map((s) => s.id)).not.toContain("web");
  });

  it("finds free names", () => {
    expect(freeName(shop, "Web")).toBe("web-2");
    expect(freeName(shop, "Admin Panel")).toBe("admin-panel");
  });

  it("reads and splits commands", () => {
    expect(commandText({ type: "script", name: "dev" })).toBe("pnpm run dev");
    expect(commandText({ type: "exec", argv: ["php", "-S", "127.0.0.1:$PORT"] })).toBe("php -S 127.0.0.1:$PORT");
    expect(splitArgs(`node -e "console.log('a b')"  x ''`)).toEqual(["node", "-e", "console.log('a b')", "x", ""]);
  });

  it("suggests what the repository has and the recipe lacks", () => {
    const proposal: Recipe = {
      steps: [{ ...step("admin"), folder: "apps/admin" }, step("web")],
      actions: [{ id: "test", command: { type: "script", name: "test" } }],
    };
    const s = suggestions({ steps: [{ ...step("web") }], actions: [] }, proposal);
    expect(s.steps.map((x) => x.id)).toEqual(["admin"]);
    expect(s.actions.map((x) => x.id)).toEqual(["test"]);
    // Its own step already starts it, from another folder.
    expect(suggestions({ steps: [{ ...step("admin"), folder: ".", command: { type: "script", name: "dev:admin" } }], actions: [] }, proposal).steps.map((x) => x.id)).toEqual(["web"]);
  });

  it("offers a few scripts of many, with the one in use", () => {
    const few = ["dev", "build"];
    expect(shortlist(few, "dev", "service")).toEqual(few);
    const many = ["build", "check:all", "db:up", "dev", "dev:api", "format", "lint", "notify", "start", "test"];
    expect(shortlist(many, "notify", "service")).toEqual(["dev", "dev:api", "notify", "start"]);
    expect(shortlist(many, undefined, "action")).toEqual(["build", "check:all", "format", "lint", "test"]);
  });
});

describe("store", () => {
  it("patches a worktree in place", () => {
    const w = { key: "k", label: "main", path: "/p", main: true, summary: "off" as const, keep_running: false, instances: {}, runs: {}, unseen: false, pictures: [] };
    const snap = {
      version: "0",
      settings: { folders: [], idle_minutes: 30, ready_timeout_seconds: 120, api_port: 1, proxy_port: 443, proxy: true, pictures: true },
      proxy: { running: false, trusted: false },
      camera: {},
      projects: [{ id: "p", label: "shop", name: "shop", path: "/p", recipe: { steps: [] }, pages: ["/"], problems: [], columns: [], history: [], worktrees: [w] }],
    };
    const next = apply(snap, { type: "worktree", project: "p", worktree: { ...w, summary: "running" } });
    expect(next?.projects[0].worktrees[0].summary).toBe("running");
    expect(snap.projects[0].worktrees[0].summary).toBe("off");
  });
});
