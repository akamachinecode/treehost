import { existsSync } from "node:fs";
import { chromium, expect, test, type Page } from "@playwright/test";
import { shots, startService, type Service } from "./fixture";
import { makeSample, type Sample } from "./sample";

// The README's pictures, from made-up projects: SHOTS=<folder> pnpm e2e shots
test.skip(!shots, "only when asked for");

let svc: Service;
let sample: Sample;

test.afterAll(async () => {
  await svc?.stop();
});

const call = async (method: string, path: string, body?: unknown, who = "you") => {
  const r = await fetch(`${svc.url}/api${path}`, { method, headers: { "X-Treehost-Token": svc.token, "X-Treehost-Client": who, "Content-Type": "application/json" }, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await r.text();
  if (!r.ok) throw new Error(`${method} ${path}: ${r.status} ${text}`);
  return text.startsWith("{") ? JSON.parse(text) : null;
};

/* eslint-disable @typescript-eslint/no-explicit-any */
const state = () => call("GET", "/state") as Promise<any>;
const tree = async (project: string, label: string) => (await state()).projects.find((p: any) => p.label === project)?.worktrees.find((w: any) => w.label === label);
const until = (what: () => Promise<unknown>) => expect.poll(async () => Boolean(await what()), { timeout: 60_000, intervals: [300] }).toBe(true);
const pictured = (project: string, label: string, pages = 1) => until(async () => (await tree(project, label))?.pictures.length >= pages);

test("the README's pictures", async ({ browser }) => {
  test.setTimeout(300_000);
  const shell = chromium.executablePath();
  const camera = [shell, shell.replace("chromium-", "chromium_headless_shell-").replace("chrome-linux64/chrome", "chrome-headless-shell-linux64/chrome-headless-shell")].find((p) => existsSync(p));
  svc = await startService({ folders: true, fill: (root) => void (sample = makeSample(root)), browser: camera, proxy: true });
  await until(async () => (await state()).projects.length === 3 && (await tree("acme-shop", "evening-theme"))?.work);

  const ctx = async (scheme: "light" | "dark", width = 1280, height = 820) => (await browser.newContext({ viewport: { width, height }, colorScheme: scheme, deviceScaleFactor: 2 })).newPage();
  const take = async (page: Page, name: string, to?: string) => {
    if (to !== undefined) await page.goto(`${svc.url}/${to}`);
    await page.waitForLoadState("networkidle").catch(() => undefined);
    await page.waitForTimeout(700);
    await page.screenshot({ path: `${shots}/${name}.png` });
  };

  await call("PUT", "/projects/acme-shop/pages", { pages: ["/", "/cart"] });
  const start = (project: string, w: string, who?: string) => call("POST", `/projects/${project}/worktrees/${w}/start`, {}, who);
  await start("acme-shop", "main");
  await start("acme-shop", "evening-theme");
  await pictured("acme-shop", "main", 2);
  await pictured("acme-shop", "evening-theme", 2);
  await call("POST", "/projects/acme-shop/worktrees/evening-theme/stop", {});
  await start("acme-shop", "feat-gift-cards");
  await start("field-notes", "main");
  await pictured("acme-shop", "feat-gift-cards", 2);
  await pictured("field-notes", "main");
  await start("acme-shop", "codex-search-by-glaze", "Codex");
  await until(async () => (await tree("acme-shop", "codex-search-by-glaze"))?.summary === "failed");
  await call("POST", "/projects/acme-shop/worktrees/feat-gift-cards/actions/test", { wait: true }, "Claude Code");

  sample.later();
  await until(async () => (await tree("acme-shop", "claude-checkout-in-steps"))?.unseen);
  await start("acme-shop", "claude-checkout-in-steps", "Claude Code");
  await call("POST", "/projects/acme-shop/worktrees/claude-checkout-in-steps/actions/test", { wait: true }, "Claude Code");
  await pictured("acme-shop", "claude-checkout-in-steps", 2);
  await until(async () => !(await tree("acme-shop", "claude-checkout-in-steps")).taking_picture);

  const p = await ctx("light");
  await take(p, "desk", "#/");
  const d = await ctx("dark");
  await take(d, "desk-dark", "#/");
  await take(p, "tree", "#/p/acme-shop");
  await take(d, "tree-dark", "#/p/acme-shop");
  await take(p, "failed", "#/p/acme-shop/w/codex-search-by-glaze");
  await take(p, "off", "#/p/acme-shop/w/evening-theme");
  await take(p, "main", "#/p/acme-shop/w/main");
  await take(p, "recipe", "#/p/acme-shop/recipe");
  await p.locator(".flow.big .node").first().click();
  await take(p, "recipe-step");
  await take(p, "no-app", "#/p/glaze-kit");
  await take(p, "agents", "#/agents");
  await take(p, "settings", "#/settings");
  await take(p, "desk-2", "#/p/acme-shop/w/claude-checkout-in-steps");
  await p.getByRole("button", { name: "/cart" }).first().click();
  await p.getByRole("button", { name: "Beside main" }).click();
  await take(p, "beside");
  await p.getByRole("button", { name: "Over main" }).click();
  await take(p, "over");
  await p.keyboard.press("Control+k");
  await take(p, "palette");
  const n = await ctx("light", 420, 820);
  await take(n, "narrow-list", "#/");
  await take(n, "narrow-branch", "#/p/acme-shop/w/claude-checkout-in-steps");
  await take(n, "narrow-tree", "#/p/acme-shop");
  // The page a browser sees at an address while its branch starts, or failed.
  const b = await (await browser.newContext({ viewport: { width: 1000, height: 900 }, colorScheme: "light", ignoreHTTPSErrors: true, deviceScaleFactor: 2 })).newPage();
  await b.goto((await tree("acme-shop", "evening-theme")).url);
  await b.waitForTimeout(500);
  await b.screenshot({ path: `${shots}/address-starting.png` });
  await b.goto((await tree("acme-shop", "codex-search-by-glaze")).url);
  await b.waitForTimeout(900);
  await b.screenshot({ path: `${shots}/address-failed.png` });
  // Starting, in the window.
  await p.keyboard.press("Escape");
  await p.goto(`${svc.url}/#/p/field-notes/w/feat-rss-feed`);
  await call("POST", "/projects/field-notes/worktrees/feat-rss-feed/start", {});
  await p.waitForTimeout(200);
  await p.screenshot({ path: `${shots}/starting.png` });
  // What a long page looks like, whole.
  const tall = await ctx("light", 1280, 1700);
  await take(tall, "branch-whole", "#/p/acme-shop/w/claude-checkout-in-steps");
});
