import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { startService, write, type Service } from "./fixture";

// Every screen, in light and dark, against WCAG 2.2 AA as axe can check it.

let svc: Service;

test.beforeAll(async () => {
  svc = await startService({ folders: true });
  write(`${svc.root}/worktrees/acme-redesign/apps/web/server.js`, 'require("left-pad-index");\n');
  const post = (path: string) => fetch(`${svc.url}/api${path}`, { method: "POST", headers: { "X-Treehost-Token": svc.token, "Content-Type": "application/json" }, body: "{}" });
  await expect.poll(async () => (await post("/projects/acme-shop/worktrees/main/start")).ok).toBe(true);
  await post("/projects/acme-shop/worktrees/redesign-checkout/start");
  await post("/projects/acme-shop/worktrees/main/actions/test");
});

test.afterAll(() => svc?.stop());

const screens: [string, string, RegExp | string][] = [
  ["a branch that runs", "#/p/acme-shop/w/main", /Running/],
  ["a branch that failed", "#/p/acme-shop/w/redesign-checkout", "The package left-pad-index is not installed."],
  ["the tree", "#/p/acme-shop", "Main checkout"],
  ["how it starts", "#/p/acme-shop/recipe", "Changes save as you make them"],
  ["agents", "#/agents", "Connect an agent"],
  ["settings", "#/settings", "Where your projects are"],
];

for (const scheme of ["light", "dark"] as const) {
  test(`every screen in ${scheme}`, async ({ browser }) => {
    const page = await (await browser.newContext({ colorScheme: scheme, viewport: { width: 1280, height: 820 } })).newPage();
    const check = async (name: string) => {
      const { violations } = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa", "best-practice"]).analyze();
      expect(violations.map((v) => `${name}: ${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`)).toEqual([]);
    };
    for (const [name, hash, text] of screens) {
      await page.goto(`${svc.url}/${hash}`);
      await expect(page.getByRole("main").getByText(text).first()).toBeVisible({ timeout: 30_000 });
      await check(name);
    }
    await page.keyboard.press("Control+k");
    await expect(page.getByRole("combobox", { name: /Find a branch/ })).toBeVisible();
    await check("finding");
  });
}
