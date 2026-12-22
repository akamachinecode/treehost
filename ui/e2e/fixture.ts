import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

export interface Service {
  url: string;
  home: string;
  root: string;
  repo: string;
  token: string;
  stop: () => Promise<void>;
}

const server = (name: string) => `const http = require("http");
http.createServer((q, s) => { s.setHeader("content-type", "text/html"); s.end("<h1>${name}</h1><p>" + (process.env.API_URL || "") + "</p>"); })
  .listen(process.env.PORT, "127.0.0.1", () => console.log("${name} ready on " + process.env.PORT));
`;

export function write(path: string, text: string) {
  mkdirSync(resolve(path, ".."), { recursive: true });
  writeFileSync(path, text);
}

export function git(cwd: string, ...args: string[]) {
  execFileSync("git", ["-c", "user.email=t@example.com", "-c", "user.name=t", "-c", "init.defaultBranch=main", ...args], { cwd, stdio: "ignore" });
}

/** A monorepo with a web app and an API, one commit, and a worktree. */
export function makeRepo(root: string): string {
  const repo = join(root, "projects", "acme-shop");
  write(join(repo, "package.json"), JSON.stringify({ name: "acme-shop", private: true, workspaces: ["apps/*"], scripts: { test: "node -e \"console.log('      Tests  12 passed (12)')\"" } }));
  write(join(repo, "apps/web/package.json"), JSON.stringify({ name: "web", scripts: { dev: "node server.js", build: "node -e 1" } }));
  write(join(repo, "apps/web/server.js"), server("Acme web"));
  write(join(repo, "apps/api/package.json"), JSON.stringify({ name: "api", scripts: { dev: "node server.js" } }));
  write(join(repo, "apps/api/server.js"), server("Acme api"));
  git(repo, "init", "-q");
  git(repo, "add", ".");
  git(repo, "commit", "-q", "-m", "first");
  git(repo, "worktree", "add", "-q", "-b", "redesign/checkout", join(root, "worktrees", "acme-redesign"));
  return repo;
}

async function freePort(): Promise<number> {
  return new Promise((ok) => {
    const s = createServer();
    s.listen(0, "127.0.0.1", () => {
      const port = (s.address() as { port: number }).port;
      s.close(() => ok(port));
    });
  });
}

export async function startService(opts: { folders: boolean; fill?: (root: string) => void; browser?: string; proxy?: boolean }): Promise<Service> {
  const root = realpathSync(mkdtempSync(join(tmpdir(), "treehost-ui-")));
  const home = join(root, "home");
  mkdirSync(home, { recursive: true });
  const repo = opts.fill ? "" : makeRepo(root);
  opts.fill?.(root);
  writeFileSync(join(home, "settings.json"), JSON.stringify({ folders: opts.folders ? [join(root, "projects")] : [], proxy: opts.proxy ?? false }));
  const port = await freePort();
  const bin = resolve(import.meta.dirname, "../../target/debug/treehost");
  const child: ChildProcess = spawn(bin, ["service", "--port", String(port)], {
    env: { ...process.env, TREEHOST_HOME: home, TREEHOST_LOGIN_SHELL: "0", TREEHOST_BROWSER: opts.browser ?? "none", RUST_LOG: "warn" },
    stdio: "ignore",
  });
  const url = `http://127.0.0.1:${port}`;
  for (let i = 0; i < 100; i++) {
    try {
      const token = readFileSync(join(home, "token"), "utf8").trim();
      const r = await fetch(`${url}/api/info`, { headers: { "X-Treehost-Token": token } });
      if (r.ok) {
        return {
          url,
          home,
          root,
          repo,
          token,
          // The apps first: they outlive the service on purpose.
          stop: async () => {
            const headers = { "X-Treehost-Token": token, "Content-Type": "application/json" };
            const state = async () => (await (await fetch(`${url}/api/state`, { headers })).json()) as { projects: { id: string; worktrees: { key: string; summary: string }[] }[] };
            try {
              for (const p of (await state()).projects) for (const w of p.worktrees) await fetch(`${url}/api/projects/${p.id}/worktrees/${w.key}/stop`, { method: "POST", headers, body: "{}" });
              for (let i = 0; i < 50 && (await state()).projects.some((p) => p.worktrees.some((w) => w.summary !== "off")); i++) await new Promise((r) => setTimeout(r, 100));
            } finally {
              child.kill();
              await new Promise((r) => (child.exitCode === null && child.signalCode === null ? child.once("exit", r) : r(null)));
              rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
            }
          },
        };
      }
    } catch {
      // not yet
    }
    await new Promise((r) => setTimeout(r, 100));
  }
  child.kill();
  throw new Error("the service did not start");
}

export const shots = process.env.SHOTS;
