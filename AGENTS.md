# AGENTS.md

Guidance for AI coding agents working on this repository (Claude Code, Codex, Cursor…).

## What this is

Treehost gives every git worktree an address that always works: it runs a project's dev servers from a recipe, in order, and serves them at `https://<step>.<worktree>.<project>.localhost` through its own proxy, starting them on visit and stopping them when idle. People use it through a window and a tray icon, the CLI, and agents through MCP. See [ADR-0001](docs/adr/0001-worktree-previews.md) (the concept), [ADR-0002](docs/adr/0002-rust-and-tauri.md) (Rust, Tauri) [ADR-0003](docs/adr/0003-calm-interface.md) (the rules of the interface) and [ADR-0004](docs/adr/0004-the-desk.md) (what it shows and how it looks).

Read `docs/field-notes.md` and the ADRs before changing architecture. New decisions become ADRs using the template in `docs/adr/README.md`; pending ones are in `docs/open-questions.md`.

## Layout and commands

- `crates/core`: the model, with no input or output: recipes, checks, start order, addresses, states, how a step is launched. Fully unit-tested.
- `crates/service`: the background service as a library: discovery (`git.rs`), proposals and dekit import (`scan.rs`, `dekit.rs`), the supervisor actor (`supervisor.rs`), what each branch holds (`work.rs`), its pictures (`camera.rs`), processes, ready checks, logs, the API (`api.rs`), the proxy and its certificate authority (`proxy.rs`, `ca.rs`, `trust.rs`).
- `crates/cli`: the `treehost` binary: the CLI, `treehost service`, `treehost mcp`, `install`, `trust`. End-to-end tests in `crates/cli/tests/` drive the real binary.
- `app/`: the Tauri window and tray, a client of the service. Outside the default workspace members: it needs the system web view's development files.
- `ui/`: the React + Vite UI the service embeds from `ui/dist` (`pnpm -C ui build|test|typecheck|e2e`). Playwright tests in `ui/e2e/` run against the real service. `SHOTS=<folder> pnpm -C ui e2e shots` takes the pictures of the README from made-up projects (`ui/e2e/sample.ts`): use it to look at a change.
- `mise run test|lint|e2e|build|app:build|app:bundle`. CI (`.github/workflows/ci.yml`) runs them on Linux, macOS and Windows; the end-to-end tests of the binary need Unix, and Playwright runs on Linux only.
- Environment: `TREEHOST_HOME` points the service and the CLI at another data folder; tests and development use it, so they never touch the installed one. `TREEHOST_LOGIN_SHELL=0` skips reading the login shell, `TREEHOST_IDLE_SECONDS` shortens the idle time, and `TREEHOST_BROWSER` names the browser for pictures (`none` for no pictures).

## Rules

- Everything in the repo is public and in English. Never commit names of clients, employers, private projects, hostnames or personal paths. Use generic examples (`web`, `api`, `my-monorepo`).
- Commits: Conventional Commits, signed off (`git commit -s`).
