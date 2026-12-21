import { expect, test, type Page } from "@playwright/test";
import { git, shots, startService, write, type Service } from "./fixture";

let svc: Service;

test.afterEach(async () => {
  svc?.stop();
  await new Promise((r) => setTimeout(r, 2000));
});

async function shot(page: Page, name: string) {
  if (shots) await page.screenshot({ path: `${shots}/${name}.png` });
}

test("first run: add a folder, see the project", async ({ page }) => {
  svc = await startService({ folders: false });
  await page.goto(svc.url);
  await expect(page.getByRole("heading", { name: "Where do your projects live?" })).toBeVisible();
  await shot(page, "01-welcome");
  await page.getByLabel("Folder").fill(`${svc.root}/projects`);
  await page.getByRole("button", { name: "Add" }).click();
  await expect(page.getByRole("heading", { name: "acme-shop" })).toBeVisible({ timeout: 15_000 });
  await expect(page.getByText("redesign-checkout")).toBeVisible();
});

test("worktrees: start, see the steps, run the tests, stop", async ({ page }) => {
  svc = await startService({ folders: true });
  await page.goto(svc.url);
  await expect(page.getByRole("heading", { name: "acme-shop" })).toBeVisible({ timeout: 15_000 });
  const main = page.locator(".row").filter({ hasText: "main checkout" });
  await main.locator(".row-head").hover();
  await main.getByRole("button", { name: "Start", exact: true }).click();
  await expect(main.getByRole("img", { name: "running" })).toBeVisible({ timeout: 30_000 });
  await main.locator(".row-head").click();
  await expect(main.locator(".step-line").filter({ hasText: "api" })).toBeVisible();
  await main.getByRole("button", { name: "test", exact: true }).click();
  await expect(main.getByText("12 passed (12)")).toBeVisible({ timeout: 20_000 });
  await shot(page, "02-worktrees");
  // The web app got the API's address.
  const href = await main.locator("a.address").getAttribute("href");
  const html = await (await fetch(href!)).text();
  expect(html).toContain("Acme web");
  expect(html).toContain("http://127.0.0.1:");
  // Output panel.
  await main.locator(".step-line").filter({ hasText: "web" }).getByRole("button", { name: "Output" }).click();
  await expect(page.getByRole("dialog")).toContainText("Acme web ready on");
  await shot(page, "03-output");
  await page.keyboard.press("Escape");
  await main.getByRole("button", { name: "Stop", exact: true }).click();
  await expect(main.getByRole("img", { name: "off" })).toBeVisible({ timeout: 15_000 });
});

test("recipe: the drawing follows the clicks, loops are refused, undo works", async ({ page }) => {
  svc = await startService({ folders: true });
  await page.goto(`${svc.url}/#/p/acme-shop/recipe`);
  const order = page.getByLabel("Start order");
  await expect(order).toBeVisible({ timeout: 15_000 });
  // Proposed: api first, then web, which waits for it.
  await expect(order.locator(".order-col").nth(0)).toContainText("api");
  await expect(order.locator(".order-col").nth(1)).toContainText("web");
  await shot(page, "04-recipe");
  // Select api: web already waits for api, so api can't wait for web.
  await page.locator(".card").filter({ hasText: "api" }).first().click();
  const inspector = page.getByRole("complementary", { name: "Step api" });
  await expect(inspector.getByRole("button", { name: "web" })).toBeDisabled();
  // Select web and stop it waiting for api: both start together.
  await page.locator(".card").filter({ hasText: "main address" }).click();
  const web = page.getByRole("complementary", { name: "Step web" });
  await web.getByRole("button", { name: "api" }).click();
  await expect(order.locator(".order-col")).toHaveCount(1);
  // Saved: the service has it, and undo puts it back.
  await expect.poll(async () => (await (await fetch(`${svc.url}/api/state`, { headers: { "X-Treehost-Token": svc.token } })).json()).projects[0].recipe.steps.find((s: { id: string }) => s.id === "web").needs ?? []).toEqual([]);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(order.locator(".order-col")).toHaveCount(2);
  // Change web's command to its build script and back, through the chips.
  await page.locator(".card").filter({ hasText: "main address" }).click();
  await web.getByRole("button", { name: "Other…" }).click();
  await web.getByLabel("Command").fill("node server.js --verbose");
  await web.getByLabel("Command").press("Enter");
  await expect(page.locator(".card").filter({ hasText: "main address" })).toContainText("node server.js --verbose");
  await shot(page, "05-recipe-edited");
});

test("agents and settings", async ({ page }) => {
  svc = await startService({ folders: true });
  await fetch(`${svc.url}/api/projects/acme-shop/worktrees/main/actions/test`, {
    method: "POST",
    headers: { "X-Treehost-Token": svc.token, "X-Treehost-Client": "Claude Code", "Content-Type": "application/json" },
    body: JSON.stringify({ wait: true }),
  }).catch(() => undefined);
  await page.goto(`${svc.url}/#/agents`);
  await expect(page.getByText("Claude Code", { exact: true })).toBeVisible({ timeout: 15_000 });
  await expect(page.locator("pre.code")).toContainText("mcpServers");
  await shot(page, "06-agents");
  await page.goto(`${svc.url}/#/settings`);
  await expect(page.getByText(`${svc.root}/projects`)).toBeVisible();
  await shot(page, "07-settings");
});

test("sidebar: many projects with long names scroll and never overlap", async ({ page }) => {
  svc = await startService({ folders: true });
  for (let i = 1; i <= 14; i++) {
    const repo = `${svc.root}/projects/a-project-with-quite-a-long-name-${i}`;
    write(`${repo}/package.json`, JSON.stringify({ name: `p${i}`, scripts: { dev: "node server.js" } }));
    if (i === 1) write(`${repo}/public/favicon.svg`, '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="400"><rect width="40" height="400"/></svg>');
    git(repo, "init", "-q");
    git(repo, "add", ".");
    git(repo, "commit", "-q", "-m", "first");
  }
  await fetch(`${svc.url}/api/rescan`, { method: "POST", headers: { "X-Treehost-Token": svc.token } });
  await page.setViewportSize({ width: 1000, height: 420 });
  await page.goto(svc.url);
  const rows = page.locator(".sidebar a.nav");
  await expect(rows).toHaveCount(17, { timeout: 20_000 });
  await shot(page, "08-sidebar");
  // Each name stays inside its row, on one line.
  const names = await rows.evaluateAll((els) =>
    els.map((e) => ({ row: e.getBoundingClientRect().height, name: (e.children[1] ?? e).getBoundingClientRect().height })),
  );
  for (const n of names) {
    expect(n.row).toBeLessThan(40);
    expect(n.name).toBeLessThanOrEqual(n.row);
  }
  const images = await page.locator(".sidebar .icon-tile img").evaluateAll((els) => els.map((e) => e.getBoundingClientRect().height));
  expect(images.length).toBeGreaterThan(0);
  for (const h of images) expect(h).toBeLessThanOrEqual(24);
});
