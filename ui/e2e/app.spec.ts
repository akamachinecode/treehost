import { expect, test, type Locator, type Page } from "@playwright/test";
import { git, startService, write, type Service } from "./fixture";

let svc: Service | undefined;

test.afterEach(async () => {
  await svc?.stop();
  svc = undefined;
});

const state = async () => (await fetch(`${svc!.url}/api/state`, { headers: { "X-Treehost-Token": svc!.token } })).json();
const post = (path: string, body: unknown = {}, who = "you") =>
  fetch(`${svc!.url}/api${path}`, { method: "POST", headers: { "X-Treehost-Token": svc!.token, "X-Treehost-Client": who, "Content-Type": "application/json" }, body: JSON.stringify(body) });
const put = (path: string, body: unknown) => fetch(`${svc!.url}/api${path}`, { method: "PUT", headers: { "X-Treehost-Token": svc!.token, "Content-Type": "application/json" }, body: JSON.stringify(body) });
const errors = (page: Page) => {
  const list: string[] = [];
  page.on("pageerror", (e) => list.push(e.message));
  page.on("console", (m) => m.type() === "error" && list.push(`${m.text()} ${new URL(m.location().url || svc!.url).pathname}`));
  return list;
};
const commit = (cwd: string, message: string) => {
  git(cwd, "add", ".");
  git(cwd, "commit", "-q", "-m", message);
};

test("first run: say where the projects are, and the latest branch is there to open", async ({ page }) => {
  svc = await startService({ folders: false });
  await page.goto(svc.url);
  await expect(page.getByRole("heading", { name: "Where do your projects live?" })).toBeVisible();
  await page.getByLabel("Folder").fill(`${svc.root}/projects`);
  await page.getByRole("button", { name: "Find projects" }).click();
  const list = page.getByRole("navigation", { name: "Branches and projects" });
  await expect(list.getByRole("link", { name: /Redesign/ })).toBeVisible({ timeout: 15_000 });
  // The latest work is on the right already, with one thing to press.
  await expect(page.getByText(/It has not run here yet/)).toBeVisible();
  await expect(page.getByRole("main").getByRole("button", { name: "Open", exact: true })).toHaveCount(1);
});

test("a branch: start, its steps, its checks, its output, stop", async ({ page }) => {
  const bad = errors(page);
  svc = await startService({ folders: true });
  await page.goto(`${svc.url}/#/p/acme-shop/w/main`);
  await expect(page.getByRole("heading", { name: "Main checkout" })).toBeVisible({ timeout: 15_000 });
  await post("/projects/acme-shop/worktrees/main/start");
  await expect(page.locator(".branch-line")).toContainText("Running", { timeout: 30_000 });
  // The list has it among what runs, under its project's name.
  await expect(page.getByRole("navigation", { name: "Branches and projects" }).getByRole("link", { name: /acme-shop Main checkout/ })).toBeVisible();
  // The web app got the API's address.
  const url = (await state()).projects[0].worktrees.find((w: { main: boolean }) => w.main).url;
  const html = await (await fetch(url)).text();
  expect(html).toContain("Acme web");
  expect(html).toContain("http://127.0.0.1:");

  await page.getByRole("button", { name: "Run test", exact: true }).click();
  await expect(page.getByText("12 passed (12)")).toBeVisible({ timeout: 20_000 });

  const steps = page.getByRole("group", { name: "Steps and their output" });
  await steps.getByRole("button", { name: /web/ }).click();
  const output = page.getByRole("dialog", { name: /Output of web/ });
  await expect(output).toContainText("Acme web ready on");
  await expect(output.getByRole("button", { name: "Close" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(output).toBeHidden();

  await page.getByRole("button", { name: "Stop", exact: true }).click();
  await expect(page.locator(".branch-line").getByText("Off")).toBeVisible({ timeout: 15_000 });
  expect(bad).toEqual([]);
});

test("new work asks to be looked at, and looking is enough", async ({ page }) => {
  svc = await startService({ folders: true });
  await page.goto(`${svc.url}/#/p/acme-shop/w/main`);
  const list = page.getByRole("navigation", { name: "Branches and projects" });
  await expect(list.getByRole("link", { name: /Redesign/ })).toBeVisible({ timeout: 15_000 });
  await page.waitForTimeout(1500);
  write(`${svc.root}/worktrees/acme-redesign/apps/web/cart.js`, "export const cart = [];\n");
  commit(`${svc.root}/worktrees/acme-redesign`, "Keep the cart between visits\n\nCo-Authored-By: Claude <agent@example.com>");
  await expect(list.getByRole("heading", { name: /New since you looked/ })).toBeVisible({ timeout: 40_000 });
  const row = list.getByRole("link", { name: /Redesign/ });
  await expect(row).toContainText("By Claude just now");
  await expect(row.getByRole("img", { name: "new" })).toBeVisible();
  // Open it with the keyboard.
  await page.keyboard.press("k");
  await expect(page.getByRole("heading", { name: /Redesign/ })).toBeVisible();
  await expect(page.getByText("Keep the cart between visits")).toBeVisible();
  await expect(page.locator(".files")).toContainText("cart.js");
  await expect(row.getByRole("img", { name: "new" })).toBeHidden({ timeout: 10_000 });
  // It stays where it was while it is open, and leaves with the next one.
  await expect(list.getByRole("heading", { name: /New since you looked/ })).toBeVisible();
  await page.goto(`${svc.url}/#/p/acme-shop/w/main`);
  await expect(list.getByRole("heading", { name: /New since you looked/ })).toBeHidden();
});

test("a failure says which step, why, and what to press", async ({ page }) => {
  svc = await startService({ folders: true });
  write(`${svc.root}/worktrees/acme-redesign/apps/web/server.js`, 'require("left-pad-index");\n');
  await page.goto(`${svc.url}/#/p/acme-shop/w/redesign-checkout`);
  await expect(page.getByRole("heading", { name: /Redesign/ })).toBeVisible({ timeout: 15_000 });
  await post("/projects/acme-shop/worktrees/redesign-checkout/start");
  await expect(page.getByRole("heading", { name: "web didn’t start" })).toBeVisible({ timeout: 30_000 });
  const stage = page.getByRole("region", { name: "web didn’t start" });
  await expect(stage).toContainText("The package left-pad-index is not installed.");
  await expect(stage).not.toContainText("npm error");
  // Fixed: the same button starts it.
  write(`${svc.root}/worktrees/acme-redesign/apps/web/server.js`, `require("http").createServer((q, s) => s.end("ok")).listen(process.env.PORT, "127.0.0.1");\n`);
  await stage.getByRole("button", { name: "Try again" }).click();
  await expect(page.locator(".branch-line")).toContainText("Running", { timeout: 30_000 });
});

test("how it starts: the drawing follows the clicks, loops are refused, undo works", async ({ page }) => {
  svc = await startService({ folders: true });
  await page.goto(`${svc.url}/#/p/acme-shop/recipe`);
  const flow = page.getByRole("group", { name: "Start order" });
  const api = flow.getByRole("button", { name: /^api/ });
  const web = flow.getByRole("button", { name: /^web/ });
  await expect(web).toBeVisible({ timeout: 15_000 });
  const left = async (l: typeof api) => (await l.boundingBox())!.x;
  // Proposed: api first, then web, which waits for it.
  expect(await left(api)).toBeLessThan(await left(web));
  await api.click();
  // web waits for api already, so api cannot wait for web.
  await expect(page.locator(".panel").getByRole("button", { name: "web" })).toBeDisabled();
  await web.click();
  await page.locator(".panel").getByRole("button", { name: "api" }).click();
  await expect.poll(async () => (await left(api)) === (await left(web))).toBe(true);
  // Saved: the service has it, and undo puts it back.
  await expect.poll(async () => (await state()).projects[0].recipe.steps.find((s: { id: string }) => s.id === "web").needs ?? []).toEqual([]);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(async () => (await left(api)) < (await left(web))).toBe(true);
  // Any command, typed.
  await web.click();
  await page.locator(".panel").getByRole("button", { name: "Other…" }).click();
  await page.locator(".panel").getByLabel("Command").fill("node server.js --verbose");
  await page.locator(".panel").getByLabel("Command").press("Enter");
  await expect(web).toContainText("node server.js --verbose");
  // Pages to take pictures of.
  await page.getByLabel("Add a page").fill("pricing");
  await page.getByRole("button", { name: "Add page" }).click();
  await expect.poll(async () => (await state()).projects[0].pages).toEqual(["/", "/pricing"]);
  await page.getByRole("button", { name: "Stop taking pictures of /pricing" }).click();
  await expect.poll(async () => (await state()).projects[0].pages).toEqual(["/"]);
});

test("the tree: a finished branch folds away and its worktree can go", async ({ page }) => {
  svc = await startService({ folders: true });
  const wt = `${svc.root}/worktrees/acme-done`;
  git(svc.repo, "worktree", "add", "-q", "-b", "fix/typo", wt);
  write(`${wt}/README.md`, "# Acme shop\n");
  commit(wt, "Fix a typo");
  git(svc.repo, "merge", "-q", "--ff-only", "fix/typo");
  await page.goto(`${svc.url}/#/p/acme-shop`);
  await page.getByText("1 finished branch: its work is in main").click({ timeout: 40_000 });
  await page.getByRole("button", { name: /Remove its worktree/ }).click();
  const ask = page.getByRole("dialog", { name: "Remove Typo?" });
  await expect(ask).toContainText("The branch and its commits stay");
  await ask.getByRole("button", { name: "Remove worktree" }).click();
  await expect(page.getByText("Removed Typo")).toBeVisible();
  await expect(page.getByText("1 finished branch")).toBeHidden({ timeout: 15_000 });
});

test("find anything: by words, from the keyboard", async ({ page }) => {
  svc = await startService({ folders: true });
  await page.goto(`${svc.url}/#/p/acme-shop/w/main`);
  await expect(page.getByRole("heading", { name: "Main checkout" })).toBeVisible({ timeout: 15_000 });
  await page.keyboard.press("Control+k");
  const box = page.getByRole("combobox", { name: /Find a branch/ });
  await expect(box).toBeFocused();
  await box.fill("shop checkout");
  await expect(page.getByRole("option").first()).toContainText("checkout", { ignoreCase: true });
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/redesign-checkout/);
  await expect(box).toBeHidden();
  await page.keyboard.press("/");
  await box.fill("settings");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Settings" })).toBeVisible();
  await page.keyboard.press("/");
  await box.fill("zzz");
  await expect(page.getByText(/Nothing matches/)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(box).toBeHidden();
});

test("agents and settings", async ({ page }) => {
  svc = await startService({ folders: true });
  await page.goto(`${svc.url}/#/agents`);
  await expect(page.locator(".code pre")).toContainText("claude mcp add", { timeout: 15_000 });
  await page.getByRole("button", { name: "Another" }).click();
  await expect(page.locator(".code pre")).toContainText("mcpServers");
  await post("/projects/acme-shop/worktrees/main/actions/test", { wait: true }, "Claude Code");
  await expect(page.locator(".did")).toContainText("Claude Code ran test in acme-shop");
  await page.goto(`${svc.url}/#/settings`);
  await expect(page.getByText(`${svc.root}/projects`)).toBeVisible();
  await page.getByLabel("Take pictures of each branch").click();
  await expect.poll(async () => (await state()).settings.pictures).toBe(false);
  await page.getByLabel("Stop a branch when nobody uses it").selectOption("60");
  await expect.poll(async () => (await state()).settings.idle_minutes).toBe(60);
});

test("many projects with long names: every row on its line, and it scrolls", async ({ page }) => {
  const bad = errors(page);
  svc = await startService({ folders: true });
  for (let i = 1; i <= 14; i++) {
    const repo = `${svc.root}/projects/a-project-with-quite-a-long-name-${i}`;
    write(`${repo}/package.json`, JSON.stringify({ name: `p${i}`, scripts: { dev: "node server.js" } }));
    if (i === 1) write(`${repo}/public/favicon.svg`, '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="400"><rect width="40" height="400"/></svg>');
    git(repo, "init", "-q");
    commit(repo, "first");
  }
  await post("/rescan");
  await page.setViewportSize({ width: 1000, height: 420 });
  await page.goto(svc.url);
  const rows = page.locator(".project-row");
  await expect(rows).toHaveCount(15, { timeout: 20_000 });
  const heights = await rows.evaluateAll((els) => els.map((e) => e.getBoundingClientRect().height));
  for (const h of heights) expect(h).toBeLessThan(40);
  const icons = await page.locator(".project-row .icon-tile img").evaluateAll((els) => els.map((e) => e.getBoundingClientRect().height));
  expect(icons.length).toBeGreaterThan(0);
  for (const h of icons) expect(h).toBeLessThanOrEqual(24);
  const over = await page.locator(".desk").evaluate((e) => e.scrollWidth > e.clientWidth);
  expect(over).toBe(false);
  // Fifteen changed just now: five show, the rest one click away.
  await expect(page.locator(".branch-row")).toHaveCount(5);
  await page.getByRole("button", { name: /\d+ more/ }).click();
  expect(await page.locator(".branch-row").count()).toBeGreaterThan(14);
  // Projects without an icon show their initials, and that is no error.
  await expect(page.locator(".project-row .icon-tile").getByText(/^A/).first()).toBeVisible();
  expect(bad).toEqual([]);
});

test("a narrow window shows the list or the page, and the way back", async ({ page }) => {
  svc = await startService({ folders: true });
  await page.setViewportSize({ width: 420, height: 760 });
  await page.goto(svc.url);
  const row = page.locator(".branch-row").filter({ hasText: "Redesign" });
  await row.click({ timeout: 15_000 });
  await expect(page.getByRole("heading", { name: /Redesign/ })).toBeVisible();
  await expect(row).toBeHidden();
  const over = await page.locator(".sheet").evaluate((e) => e.scrollWidth > e.clientWidth);
  expect(over).toBe(false);
  // The menu is beside the title, not on a line of its own.
  const top = async (l: Locator) => (await l.boundingBox())!.y;
  expect(await top(page.locator(".branch-do"))).toBeLessThan(await top(page.locator(".branch-line")));
  // A step with a long name keeps its state in its box.
  const { recipe } = (await state()).projects[0];
  recipe.steps.push({ ...recipe.steps[0], id: "build-the-packages-and-their-types", needs: [] });
  expect((await put("/projects/acme-shop/recipe", { recipe })).status).toBe(200);
  const node = page.getByRole("group", { name: "Steps and their output" }).getByRole("button", { name: /build-the-packages/ });
  await expect(node).toBeVisible();
  const [box, says] = [(await node.boundingBox())!, (await node.locator(".node-says").boundingBox())!];
  expect(says.height).toBeGreaterThan(12);
  expect(says.y + says.height).toBeLessThanOrEqual(box.y + box.height);
  await page.getByRole("link", { name: "All branches" }).click();
  await expect(row).toBeVisible();
});
