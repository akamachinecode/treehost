# ADR-0034: Build the new Portplane from scratch in Rust, with a Tauri window and the React UI, local first

- **Status:** Accepted
- **Date:** 2026-12-21
- **Builds on:** [ADR-0033](0033-worktree-previews.md) (the concept: worktree previews, Portplane's own supervisor and proxy)
- **Supersedes, once the new app replaces today's:** [ADR-0002](0002-language-go.md) (Go), [ADR-0004](0004-desktop-shell.md) (browser UI and tray), [ADR-0017](0017-native-window-macos.md) and [ADR-0018](0018-native-window-linux-windows.md) (native windows)
- **Amends:** [ADR-0012](0012-tooling-and-releases.md): mise and release-please stay; cargo and Tauri's bundler replace goreleaser for the new app

## What it has to do

ADR-0033 asks for three things that today's app does not have:

- **A service that is always on and headless.** It supervises processes on macOS, Linux and Windows: process groups, Job Objects, terminals for the tools that need one. It also runs a TLS proxy with its own CA and a certificate per host, an API and an MCP server. On remote machines it is the same binary, copied over SSH, with nothing else installed.
- **A desktop app that is a client of that service**: window, tray or menu-bar icon, start at login and self-update, on the three systems.
- **A CLI**, run in a terminal or by an agent.

The owner asked for the new app to be **written from zero, in its own worktree, and kept local** until it is ready.

Three things changed since [ADR-0002](0002-language-go.md) chose Go and [ADR-0004](0004-desktop-shell.md) turned down app frameworks:

1. **Nothing is reused by line.** Today's 48,000 lines of Go were the main reason to stay in Go. A new app starts empty.
2. **The window is no longer the service.** ADR-0004 turned down Wails and Tauri because the desktop binary also had to run headless on remote machines. ADR-0033 splits the always-on service from the window, so the window can be a real app framework.
3. **The hard parts moved.** Today's hard part is parsing other tools. The new hard parts are a supervisor with terminals on three systems, and a TLS proxy that issues certificates on the fly.

## Criteria

| Criterion | Weight | Why |
|---|---|---|
| A native-feeling app on three systems, without platform code of our own | High | The owner's bar since [ADR-0017](0017-native-window-macos.md); ADR-0018 needed GTK through purego, a second binary and WebView2 scripts |
| Terminals, process trees and TLS done well on three systems | High | The core of ADR-0033 |
| One static, headless service binary | High | Remote machines over SSH |
| Light enough to stay on all day | Medium | A background tool |
| One language for the service and the shell | Medium | Model types shared, one toolchain |
| Familiarity | Medium | The owner reads and reviews the code; agents write most of it |

## Options

| | Rust + Tauri 2 | Go + Wails 3 | TypeScript + Electron, with a Node service |
|---|---|---|---|
| Window, tray, updater, start at login, single instance | Tauri 2.13 and its official plugins | Wails 3: first stable release on 2026-11-01 (ADR-0004), fewer ready-made pieces | Electron and `electron-updater`, mature |
| Web view | The system's: WKWebView, WebKitGTK, WebView2 (as today) | The system's | A bundled Chromium in every window |
| Package and memory | A few MB plus the system web view | Small | About 100 MB per package (ADR-0018); a Chromium process per window |
| Terminals | `portable-pty` (from WezTerm): Unix PTYs and Windows ConPTY | `creack/pty` is Unix only; ConPTY libraries are less maintained | `node-pty`: native module rebuilt per Electron version |
| TLS and a local CA | `rustls`, `rcgen` | Standard library `crypto/tls`, `crypto/x509` | Node `tls`; CA through a library |
| Static service for remote machines | `musl` target | `CGO_ENABLED=0` | A bundled Node runtime, 40–90 MB (ADR-0002) |
| MCP SDK | Official (`rmcp`) | Official (`go-sdk`) | Official (TypeScript) |
| Familiarity | Low | High | High: the UI is TypeScript already |

## Verdict

**Rust for the service and the CLI, Tauri 2 for the desktop app, React with Vite and TypeScript for the UI.** Electron is ruled out for an always-on background tool: it ships a browser to show one window, and the service would still be a second runtime. Go with Wails 3 is the close second. Rust wins because of terminals on Windows, certificates on the fly, and the more mature app framework.

### Layout

```
Cargo.toml          the workspace
crates/core         the model of ADR-0033: projects, worktrees, recipes, steps, actions,
                    states, start order, addresses. No input or output, fully unit-tested
crates/service      supervisor, proxy, API, store, as a library
crates/cli          the `portplane` binary: the CLI, `portplane service`, `portplane mcp`
app/                the Tauri shell: window, tray, start at login, updates. A client of the service
ui/                 the React UI, shared by the window and https://portplane.localhost
docs/, site/        as today
```

```mermaid
flowchart LR
  core["crates/core<br/>model, no I/O"] --> service["crates/service<br/>supervisor · proxy · API"]
  core --> cli["crates/cli<br/>portplane"]
  service --> cli
  ui["ui/<br/>React"] --> app["app/<br/>Tauri shell"]
  app -. "API" .-> cli
  ui -. "API" .-> cli
```

- **Toolchain:** pinned in `mise.toml` (Rust, Node, pnpm).
- **Checks:** `cargo test`, `cargo clippy -- -D warnings` and `cargo fmt --check` for Rust; `pnpm -C ui test` and `typecheck` for the UI.
- **Dependencies:** a dependency is added when a stage needs it, pinned in `Cargo.lock` and `pnpm-lock.yaml`. `core` depends on nothing but `serde`.

### Where and in what order

The new app is written on the branch `next`, in its own worktree, and stays local until it runs the owner's projects every day. Then it replaces today's code on `main`. The Go app stays in git history and in its last release.

| Stage | What | Proves |
|---|---|---|
| 1 | `core`: the model, recipe checks, start order, addresses | The concept fits in types, with tests |
| 2 | `service` and `cli`: supervisor, once-steps, ready checks, output, adoption; the API with events. Addresses are `127.0.0.1:<port>` for now | Real projects start in order, and the state is exact |
| 3 | `ui`: Worktrees and Recipe, in a browser tab served by the service | The recipe editor works on real repositories |
| 4 | The proxy: CA, port 443, start on visit, idle stop, after spikes S6–S9 | Addresses that always work |
| 5 | Actions and tests, MCP, the Agents page | Agents and tests |
| 6 | `app`: the Tauri window, tray, start at login, updates; packages for the three systems | The native app |
| 7 | Import from `dekit.yaml`; daily use on the owner's projects; the switch | It replaces today's app |

The window comes late on purpose. The UI runs in a browser tab against the service until stage 6, so the first stages need no desktop libraries. Tauri on Linux needs WebKitGTK 4.1 development packages, which this machine does not have yet.

**Cost we accept:**

- **Today's Go code is not reused.** What carries over is what it taught: the field notes, the ADRs' designs, and the UI's design.
- **Rust is less familiar to the owner**, and it compiles more slowly than Go.
- **Two toolchains and two release pipelines** run side by side until the switch.
- **Tauri on Linux uses WebKitGTK 4.1 (GTK 3),** where today's window uses GTK 4 and WebKitGTK 6.0.

**What would make us revisit it:**

- Tauri's Linux window turns out clearly worse than today's;
- `portable-pty` or `rcgen` stops being maintained;
- the owner finds the Rust code too hard to review.
