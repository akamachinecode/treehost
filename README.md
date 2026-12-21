<div align="center">

<img src="ui/public/favicon.svg" alt="" width="72" height="72">

# Treehost

**Every worktree gets an address that always works.**

Open `https://redesign.shop.localhost` and the `redesign` branch of your shop starts: install, API and web, in order, and the page loads when it's ready. Nobody uses it for half an hour, and it stops.

[![CI](https://github.com/akamachinecode/treehost/actions/workflows/ci.yml/badge.svg)](https://github.com/akamachinecode/treehost/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-5b5e67)](LICENSE)

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/branch-dark.webp">
  <img src="docs/images/branch-light.webp" alt="A list of branches, each with a small picture and a reason to look at it. One is open: how it looks on a desktop and on a phone, where it differs from main, its commits and its passing tests">
</picture>

> **Early development.** There are no packages to download yet: build it from source. It is developed on Linux. CI also runs the service and the CLI end to end on macOS, and their unit tests on Windows. Neither has daily use yet.

## Why

You and your coding agents work on several branches at once, each in its own git worktree. Every one of them needs its dev servers to be looked at, and each project starts differently: an install first, a database, an API, then the web app, with the right ports and addresses.

Treehost does that for every worktree, from one recipe per project:

- **An address per worktree that starts it.** `https://shop.localhost` for the main checkout, `https://redesign.shop.localhost` and `https://api.redesign.shop.localhost` for a branch. Real HTTPS with Treehost's own local certificate authority. Opening an address that is off shows the steps coming up, then the app.
- **A picture of every branch.** Treehost lists the branches that changed since you looked, shows how each one looks on a desktop and on a phone, and says where it differs from main. It takes the pictures itself, with a browser you already have, and they stay on your computer.
- **A recipe you set with clicks, not YAML.** Treehost proposes it from your `package.json` workspaces, Compose files or an existing `dekit.yaml`, and draws it. Press a step to change it: its folder, its command (picked from your scripts), what it waits for, when it counts as ready. Every change saves at once and can be undone.
- **Tests and builds as buttons.** Each branch shows the project's checks and how the last run went. A check can need services: end-to-end tests start the web app first and run against its address.
- **Agents use it the way you do.** `treehost mcp` gives Claude Code, Codex, Cursor or any MCP client the same powers: `preview` returns a worktree's address (starting it if needed) instead of starting a second server, `picture` shows an agent its own work, `run` runs its tests, `change_recipe` changes a recipe with a dry run. The Agents page shows what they did.
- **Calm.** Little on screen until you ask, one thing to press, and a reason in words for everything that wants your attention.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/tree-dark.webp">
  <img src="docs/images/tree-light.webp" alt="A project drawn as a tree: the main checkout is the trunk, and each branch is a limb with its commits and its picture at the end">
</picture>

## Build from source

You need [mise](https://mise.jdx.dev) (or Node 24 and pnpm 12) and [rustup](https://rustup.rs).

```sh
git clone https://github.com/akamachinecode/treehost && cd treehost
mise install                 # Node and pnpm; Rust comes from rust-toolchain.toml
mise run build               # the UI, then target/release/treehost with the UI inside
./target/release/treehost folders add ~/Repos
./target/release/treehost install    # start the service at login, and now
```

Then open `http://127.0.0.1:17480`. Once, run `treehost trust`: it makes your system and browsers trust Treehost's certificates (and, on Linux, lets it serve port 443). It asks for your password. Until then, browsers warn about the certificate, and on Linux addresses carry a port number.

The desktop app is a window and a tray icon. On Linux it needs the system web view's development files (`libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`):

```sh
mise run app:build           # target/debug/treehost-app
mise run app:bundle          # .dmg, .msi, .deb/.rpm with the treehost binary inside (needs `cargo install tauri-cli`)
```

## From a terminal

Inside a worktree's folder, commands act on that worktree:

```sh
treehost status             # every project and worktree, what runs, at which address
treehost open               # start this worktree and open it in the browser
treehost preview            # start it, wait until it answers, print its address
treehost run test           # run an action and wait for its result
treehost logs web           # a step's last output
treehost stop               # stop it (web before api before db)
treehost recipe show        # the recipe as JSON; also `check`, `apply`, `undo`, `import-dekit`
treehost mcp                # the MCP server, for agents
```

## How it works

```mermaid
flowchart LR
  W[Window and tray] --> S
  C[treehost CLI] --> S
  M[treehost mcp] --> S
  S["Treehost service<br/>recipes · supervisor · proxy · API"] --> A[your dev servers]
```

One background service, started at login, runs everything: it finds the git repositories in your folders and their worktrees, keeps each project's recipe, starts steps in order once what they need is ready, gives each a free port (with the flags Vite, Astro and friends need), a clean environment and its siblings' addresses, and serves `*.localhost` through its own proxy. Apps outlive the service: it adopts them again when it restarts. The window, the CLI and agents are clients of its API on 127.0.0.1, protected by a token only you can read.

More in the [decision records](docs/adr/README.md), starting with [the concept](docs/adr/0001-worktree-previews.md).

## Promises

- **Local-first.** No accounts, no cloud, no telemetry.
- **Nothing listening on your network.** The API and the proxy listen on loopback only.
- **Your apps keep running.** Closing the window, quitting the app or restarting the service stops nothing.

## Where it comes from

Treehost follows [Portplane](https://github.com/akamachinecode/portplane), a window onto [dekit](https://dekit.run) and [portless](https://github.com/vercel-labs/portless). Using it every day showed that the useful unit is the worktree, not the task, so Treehost starts from there, in Rust, with its own supervisor and proxy. The two can be installed side by side.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md). Report security issues privately: [SECURITY.md](SECURITY.md).

## License

[Apache-2.0](LICENSE)
