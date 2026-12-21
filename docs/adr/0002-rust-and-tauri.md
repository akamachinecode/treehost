# ADR-0002: Rust for the service and the CLI, Tauri for the desktop app, React for the UI

- **Status:** Accepted
- **Date:** 2026-12-21
- **Builds on:** [ADR-0001](0001-worktree-previews.md)

## What it has to do

ADR-0001 asks for three things:

- **A service that is always on and has no window.** It supervises processes on macOS, Linux and Windows, runs a TLS proxy with its own certificate authority and a certificate per host, and serves an API.
- **A desktop app that is a client of that service**: a window, a tray or menu-bar icon, start at login, on the three systems.
- **A CLI**, run in a terminal or by an agent.

[Portplane](https://github.com/akamachinecode/portplane), the app before this one, is written in Go. Its 48,000 lines were the main reason to stay in Go, but they adapt other tools, which Treehost does not use, so nothing would be reused by line. What carries over is what it taught: the [field notes](../field-notes.md) and the design of the interface ([ADR-0003](0003-calm-interface.md)).

## Criteria

| Criterion | Weight | Why |
|---|---|---|
| A native-feeling app on three systems, without platform code of our own | High | Portplane needed GTK through a foreign function interface, a second binary and WebView2 scripts |
| Process trees and TLS done well on three systems | High | The core of ADR-0001 |
| One binary for the service and the CLI, with nothing else to install | High | A background tool must be easy to install and to copy |
| Light enough to stay on all day | Medium | A background tool |
| One language for the service and the shell | Medium | Model types shared, one toolchain |
| Familiarity | Medium | The maintainer reads and reviews the code |

## Options

| | Rust + Tauri 2 | Go + Wails 3 | TypeScript + Electron, with a Node service |
|---|---|---|---|
| Window, tray, start at login, single instance | Tauri 2 and its official plugins | First stable release in November 2026, fewer ready-made pieces | Mature |
| Web view | The system's: WKWebView, WebKitGTK, WebView2 | The system's | A bundled Chromium |
| Package and memory | A few MB plus the system web view | Small | About 100 MB per package |
| TLS and a local authority | `rustls`, `rcgen` | Standard library | Node `tls`; the authority through a library |
| Service without a runtime | Yes | Yes | A bundled Node, 40–90 MB |
| Familiarity | Low | High | High: the UI is TypeScript already |

## Verdict

**Rust for the service and the CLI, Tauri 2 for the desktop app, React with Vite and TypeScript for the UI.** Electron is ruled out for an always-on background tool: it ships a browser to show one window, and the service would still be a second runtime. Go with Wails 3 is the close second. Rust wins because of the more mature app framework, and because the model, the service and the shell share one language with strict types for the states of ADR-0001.

### Layout

```mermaid
flowchart LR
  core["crates/core<br/>model, no I/O"] --> service["crates/service<br/>supervisor · proxy · API"]
  core --> cli["crates/cli<br/>treehost"]
  service --> cli
  ui["ui/<br/>React"] -- embedded --> service
  app["app/<br/>Tauri shell"] -. "API" .-> cli
```

- **`crates/core`** is the model of ADR-0001: recipes, checks, start order, addresses, states. No input or output, and it depends on nothing but `serde`.
- **`crates/service`** is the service as a library. The supervisor is one task that owns all state; everything else sends it messages, so there are no locks to order.
- **`crates/cli`** is the `treehost` binary: the CLI, `treehost service` and `treehost mcp`. MCP needs four methods, so it is a small hand-written loop and not an SDK.
- **`app/`** shows the service's own page in a window. It is left out of the default workspace members, because it needs the system web view's development files on Linux.
- **`ui/`** is embedded in the binary and also works in any browser tab.

**Checks:** `cargo test`, `cargo clippy -- -D warnings` and `cargo fmt --check` for Rust; type check, unit tests and Playwright for the UI. The end-to-end tests drive the real binary with real processes. A dependency is added when it is needed, and pinned in `Cargo.lock` and `pnpm-lock.yaml`.

**Cost we accept:**

- **Rust is less familiar to the maintainer**, and it compiles more slowly than Go.
- **Tauri on Linux uses WebKitGTK 4.1 (GTK 3),** which looks less native on a GTK 4 desktop.

**What would make us revisit it:**

- Tauri's Linux window turns out clearly worse than a native one;
- `rcgen` or `rustls` stops being maintained;
- the Rust code proves too hard to review.
