# Field notes

Lessons from running about twenty dev servers by hand and through other tools: several JavaScript monorepos with git worktrees, a PHP site, and Next.js, Astro, Vite, Sanity, Remotion, NestJS and Hono apps. Each one is a default Treehost applies on its own, or a case it should detect and explain. Add yours.

Versions observed: pnpm 11–12, Astro 7, Next.js 16, dekit 0.10.3, portless 0.16.0, macOS.

## Ports

- **Run a command from the app's own folder** (for example `apps/web`), not from the monorepo root. Flags passed through `pnpm --filter <app> dev` do not always reach the framework.
- **Spell out `run`.** `pnpm run dev --port 4000` passes the flag on; shorthands and npm (which needs `--`) differ. Always generate `<package manager> run <script>`.
- **A hard-coded port wins.** A script with `--port 3001` ignores `PORT`. Treehost reads the port from the script or the command and uses it as the step's fixed port.
- **Some tools never read `PORT`.** Vite, Astro, Sanity and Remotion are examples: they need `--port` and `--host`.
- **Some servers have one fixed port by design,** such as `php -S` or a shared database. Two worktrees cannot both run them; a shared TCP service is reused, and an HTTP server of another worktree is a clash with a message.

## Installing

- **pnpm 11+ installs before every `run` when dependencies are stale.** Several apps of one monorepo starting together run several installs at once, and they fail (exit 254 in `runDepsStatusCheck`). One install step per lockfile, which every app waits for, fixes it. This was the real cause of "start all fails in the monorepo".

## Ready

- **A running process is not a ready app.** Its port may not listen yet, and a port that listens may not answer yet. Dependents must wait for an answer.
- **Show "starting" separately from "on",** and during an install or a build, show which step is running.

## Coding agents

- **Some tools change behaviour when they detect an AI agent.** Astro 7 moves `astro dev` to the background, so whoever started it loses the process. Detection reads variables such as `AI_AGENT`, `CLAUDECODE`, `AGENT`, `CODEX_THREAD_ID` and `CURSOR_TRACE_ID`, and also the process ancestry. Dev servers must never inherit them.

## Addresses between services

- **Put them in the environment.** Values such as `API_URL`, `APP_URL` and `NEXT_PUBLIC_*` override `.env` files in Next.js, Vite, Astro and Node's `--env-file`, so the repository's own files stay untouched.
- **Apps on sibling subdomains need a parent cookie domain.** `web.x.localhost` and `api.x.localhost` share a session only when the cookie domain is `x.localhost` (for example Better Auth's `crossSubDomainCookies`). Without it, login breaks silently.
- **External allowlists need the new origins.** CMS CORS settings and the CORS of cloud storage buckets are examples. Treehost cannot fix these.

## Discovery

- **Worktrees** appear in `git worktree list --porcelain`. The first entry is the main checkout.
- **Many repositories run nothing** (dotfiles, notes). Keep them out of the way, not hidden.

## Importing from dekit

- **States:** a dekit task can be `ready` while its port does not listen yet, so an import gives every service a real ready check.
- **`!js` values cannot be read without running them.** They are skipped.
- **Alternatives that share a port** (two ways to run the same app) are common. An import keeps the first and names the ones it left out.
- **The `portless` wrapper is dropped:** Treehost picks the port and serves the address.
