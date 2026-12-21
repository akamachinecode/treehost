# ADR-0033: Every worktree gets an address that always works: Portplane runs the apps and serves their addresses itself

- **Status:** Accepted. Built as a new app beside today's, in Rust with a Tauri window: see [ADR-0034](0034-new-app-rust-tauri.md).
- **Date:** 2026-12-21
- **Supersedes, once built:** the vision's principle 1 and its first non-goal; [ADR-0006](0006-adapters.md), [ADR-0007](0007-portless-state.md), [ADR-0009](0009-generated-config-location.md), [ADR-0019](0019-install-tools.md), [ADR-0022](0022-edit-dekit-config.md), [ADR-0023](0023-portless-cli.md); the sidebar of [ADR-0028](0028-information-architecture.md)
- **Amends:** [ADR-0005](0005-every-machine-is-an-agent.md), [ADR-0008](0008-local-api-security.md), [ADR-0010](0010-cross-platform-commands.md), [ADR-0020](0020-privileged-steps.md), [ADR-0021](0021-task-output.md)
- **Resolves:** P6 (agents) in [open-questions.md](../open-questions.md)
- **Keeps:** React and Vite for the UI ([ADR-0003](0003-ui-react-vite.md)), [ADR-0029](0029-visual-system.md), [ADR-0032](0032-calm-by-default.md)

![A project's worktrees, each with its address; one is open with its services and a passing test run](../images/adr-0033-worktrees.png)

## In one paragraph

Portplane stops being a window onto dekit and portless. It becomes **local previews for every worktree**. Each branch you or an agent works on has a `.localhost` address. Opening the address starts what the branch needs, in the right order, and stops it again when nobody uses it. A project says how it starts in a **recipe** that you build in the window, never in YAML, and every worktree inherits it. Tests, builds and migrations are buttons on the worktree. Agents use the same API through MCP, so they ask for an address instead of starting a second server. To make this possible, Portplane runs the processes and the proxy itself, in a small background service.

## What it has to do

The owner's verdict after daily use: *"every time I use it, it is only an interface for portless and dekit"*. A review and stress test on their Mac (2026-12-20, Portplane 0.8.0, dekit 0.10.3, portless 0.17.0, about 300 apps) shows the problem lies where the tools meet, not in the core:

| What worked | What failed |
|---|---|
| Start order kept: install, then APIs, then webs; 27 apps ready in 13.4 s | The UI polls: it is 0.6–1.2 s behind, and up to 15 s when the window is not focused |
| 136 rapid start/stop/restart actions with no drift between dekit, routes and the UI | A tab left open freezes after Portplane restarts: new port, new token |
| The local API answered 2,660 requests/s, p95 19 ms | Nothing relaunches Portplane: the LaunchAgent has no `KeepAlive` |
| Ready in 0.7 s; 90 MB and 1.5–7 % CPU at rest | dekit calls a task ready as soon as it starts: 185 of 197 worktree tasks have no ready check, and the proxy logged 1,113 `ECONNREFUSED` errors |
| | Every server inherits the environment of whoever started the runner, an agent's included |
| | Tasks of deleted worktrees stay listed; routes outlive their process; servers that agents start with `portless` directly bypass everything |
| | Commands patched with 29 `sh -c`, `!js` in most `env` blocks, `portless alias` for fixed ports, and a generator script to run by hand |
| | A task blocked by a failed dependency shows as "Off"; the API speaks in `/api/dekit/*` and `/api/portless/*` |

What the owner actually does: several projects at once, with agents in parallel worktrees (197 of their tasks belong to worktrees), reviewing what each branch built. The questions they ask are *"show me this branch"*, *"do its tests pass?"*, *"stop what I'm not using"*. They are not *"restart task `worktrees/x/web` on runner `~/Repos`"*.

Their requirements for the new concept:

- **Configuration happens in the window**: simple, visual and interactive, with no YAML.
- **It looks simple**: diagrams where they explain more than words, and calm by default ([ADR-0032](0032-calm-by-default.md)).
- **It runs the tests** and the other everyday commands of each worktree.
- **Agents are first-class users**, through an API and MCP, with the same powers as the owner.

## Criteria

| Criterion | Weight | Why |
|---|---|---|
| Fits how the owner works: worktrees, agents, review | High | The verdict above |
| The state shown is the real state, instantly | High | Polling, ready-without-checking and orphan routes are the top failures |
| Set up without files, in a few clicks | High | The owner's requirement |
| Agents can do everything a person can, safely | High | The owner's requirement; agents already start duplicate servers |
| Keeps what was learnt | Medium | The field notes, the visual system and the calm rules took a month of daily use to get right |
| Size of the work and its risk | Medium | One maintainer |

## Options

**The concept**

| | A. Keep building on dekit and portless, fix the edges | B. Own runner and proxy, same app-and-task UI | C. Worktree previews, with Portplane's own runner and proxy |
|---|---|---|---|
| Fits how the owner works | No: still tasks and runners | No | Yes |
| Real state, instantly | Partly: dekit does not say when an app is really up | Yes | Yes |
| An address that starts its app | Impossible: portless returns 404 for an app that is off | Possible, not the point | The point |
| Setup without files | Partly: dekit YAML underneath, `!js` read as unknown | Yes | Yes |
| Work | Small | Large | Large |

## Verdict

**Option C.** The language, the window and the order of the work are [ADR-0034](0034-new-app-rust-tauri.md).

### The model

```mermaid
flowchart LR
  P[Project] -- has one --> R[Recipe]
  P -- has many --> W[Worktree]
  R -- lists --> S["Steps<br/>services and once-steps"]
  R -- lists --> A["Actions<br/>test, build, e2e, migrate…"]
  W -- "× each step" --> I["Instance<br/>process · port · address"]
```

- **Project:** a git repository under one of the user's folders. Its worktrees come from `git worktree list` and a watch on the repository's `worktrees` directory. A new worktree appears on its own. A deleted one stops its instances and frees their addresses.
- **Recipe:** how the project starts, defined once per project and the same for every worktree.
  - **Steps** are either **services**, which keep running (an API, a web app, a database), or **once-steps**, which run before the rest and finish (install, codegen).
  - **Actions** run on demand: tests, build, lint, migrations, seeds, end-to-end tests.
- **Instance:** one step running in one worktree: a process group, a port Portplane picked, and an address.

**Addresses:**
- `<worktree>.<project>.localhost` for the step marked as the main address;
- `<step>.<worktree>.<project>.localhost` for the others;
- the main checkout drops `<worktree>`, so it is simply `shop.localhost`.

The scheme is the one that worked in the [field notes](../field-notes.md).

### The recipe, set in the window

![The recipe editor: the start order drawn on top, the steps, and the selected step's settings](../images/adr-0033-recipe.png)

- **The start order is a drawing, not a setting.** The top of the page draws the steps in columns by dependency, and the drawing changes as you edit.

  ```mermaid
  flowchart LR
    install["install · once"] --> api
    db --> api
    api --> web["web · main address"]
  ```

- **Each step is a short form**, with no free text where a choice will do:
  - **Folder:** picked from the repository.
  - **Command:** picked from that folder's `package.json` scripts, or *Other…* for anything else.
  - **Runs:** keeps running, or once before the rest.
  - **Ready:** when its address answers, when its port opens, when its output says something, or when it finishes.
  - **Waits for:** the other steps, as chips. A choice that would create a loop is disabled and says why.
  - **Environment:** folded, for the rare extra variable.
- **Portplane proposes the first recipe.** The setup scanner ([ADR-0014](0014-setup-scope.md)) reads workspaces, frameworks, lockfiles and Compose files, and a repository that already has a `dekit.yaml` is imported from it. Later, an app that appears in the repository is offered as "Add as a step".
- **Every change saves at once and can be undone.** Each change is recorded with who made it: the owner, or which agent. *Try on main* starts the main checkout with the recipe as it stands.
- **Where the recipe lives:** in Portplane's own data directory, keyed by the repository's git common directory, as plain JSON. It can be exported and imported. A file committed in the repository was rejected for now: branches would disagree on it, and "applies to every worktree" would stop being true.

### What Portplane does when it runs a step

| Today's patch | With this ADR |
|---|---|
| `portless <name>` wraps the command to get a port | Portplane picks a free port and passes `PORT` and `HOST=127.0.0.1`. For frameworks known to ignore `PORT` (Vite, Astro, Sanity, Remotion…), it also adds `--port` and `--host`. *Other…* commands may use `$PORT`, which Portplane expands itself, with no shell ([ADR-0010](0010-cross-platform-commands.md) stands) |
| `!js` env blocks to share cross-service URLs | Every step gets `<STEP>_URL` for the other services of its worktree, plus `NODE_EXTRA_CA_CERTS` |
| `env` that unsets agent variables, kept in step by hand | Every process starts from a clean environment: the login shell's `PATH`, without agent markers (`CLAUDECODE`, `AI_AGENT`, `CODEX_THREAD_ID`…) |
| One `install` job to stop pnpm racing itself | Install is a once-step. It runs when the lockfile changed since its last success in that worktree, and only once per worktree |
| `ready` missing on most tasks | Every service has a ready check; the default is "its address answers". Dependents wait for it |
| `portless alias` for servers with a fixed port | A service may declare its own fixed port. Portplane checks it and routes to it |
| Routes that outlive their process | Process and route have one owner. Stopping kills the whole process group and drops the route in the same step |

### What happens when you open an address

```mermaid
sequenceDiagram
  participant B as Browser
  participant X as Proxy
  participant S as Supervisor
  B->>X: GET https://fix-cart.shop.localhost
  X->>S: ensure fix-cart · web
  X-->>B: "Starting fix-cart" page with live progress
  S->>S: install (up to date) → db ready → api ready → web ready
  S-->>X: web ready on its port
  X-->>B: the page reloads into the app
```

- **A page load** (`Accept: text/html`) for an app that is off gets the starting page. It shows the steps as they become ready, then reloads into the app.
- **Other requests**, such as `fetch`, server-side calls and WebSockets, are held until the app is ready, for up to 60 s. After that they get `503` with `Retry-After`.
- **An unknown address** gets a page listing the project's addresses.
- **Idle:** a worktree whose instances had no request and no open connection for 30 minutes stops. An open tab with hot reload counts as in use. *Keep running* pins a worktree. Services nobody depends on any more, such as a database, stop with it.

### States

```mermaid
stateDiagram-v2
  [*] --> Off
  Off --> Waiting: open · start · agent · action
  Waiting --> Starting: its dependencies are ready
  Waiting --> Blocked: a dependency failed
  Starting --> Ready: ready check passes
  Starting --> Failed: exits, or no answer in 120 s
  Ready --> Failed: exits
  Ready --> Off: stop · idle 30 min · worktree deleted
  Failed --> Waiting: start again
  Blocked --> Waiting: the dependency starts again
```

The UI shows these states as they happen. The supervisor emits each change the moment it occurs, with no polling. A failed step shows the last lines of its output ([ADR-0011](0011-failures-not-logs.md)); the full output opens on demand ([ADR-0021](0021-task-output.md)), from Portplane's own buffer.

### Tests and other actions

- **Each worktree shows the project's actions as buttons:** test, e2e, build, lint, migrate, seed. The list comes from the recipe, which proposes them from `package.json` scripts.
- **An action can need services.** End-to-end tests start `web` first and get `WEB_URL`, so they run against the worktree's real address.
- **A result is pass or fail, its duration and its last lines,** kept per worktree and action. For runners that print a known summary (Vitest, Jest, Playwright, `go test`), it also shows how many tests passed and which failed.
- **One run per action and worktree at a time.** A second request, from a person or an agent, joins the run already going.

### One API, three clients

Today, Portplane sits beside two tools and reads them:

```mermaid
flowchart LR
  U1[Window] --> P1[Portplane]
  P1 -- "CLI · dekit.yaml" --> D[dekit runner]
  P1 -- "CLI · routes.json" --> PL[portless proxy]
  D --> A1[apps]
  PL -.-> A1
```

With this ADR, one service owns the apps, and everything else is a client of it:

```mermaid
flowchart LR
  W[Window and tray] --> PD
  C[portplane CLI] --> PD
  M[portplane mcp] --> PD
  PD["Portplane service<br/>recipes · supervisor · proxy · API"] --> A2[apps]
```

- **A background service owns everything:** `portplane service`, run by launchd (macOS), systemd `--user` (Linux) or a scheduled task at logon (Windows), always with restart on exit. The window and the tray become clients. Closing or crashing the window never touches an app.
- **Apps survive the service.** Each instance runs in its own process group, or Job Object on Windows, and the service records its PID, start time and port. A service that restarts adopts the instances still alive and drops the rest. This keeps what dekit gives today: Portplane dying does not take the apps with it.
- **The API is the one surface.** The window, the CLI and MCP all use it, so anything a person can do, an agent can do.
  - It serves JSON over a user-only Unix socket (a named pipe on Windows), and over `https://portplane.localhost` through the proxy.
  - The token lives in a user-only file and survives restarts, so a window or tab reconnects by itself ([ADR-0008](0008-local-api-security.md) amended).
  - Events carry what changed, not the whole state (293 KB per event today).
- **MCP** (`portplane mcp`, over stdio) exposes:

  | Tool | Does |
  |---|---|
  | `list_projects`, `list_worktrees` | What exists, with state and addresses |
  | `preview(worktree, step?)` | Returns the address, starting it and waiting for ready if needed. Calling it twice is safe |
  | `stop(worktree)` | Stops a worktree's instances |
  | `run(worktree, action)` | Runs a test, build or other action and returns its result |
  | `logs(worktree, step, since)` | Recent output |
  | `get_recipe`, `change_recipe(patch, dry_run)` | Reads or changes a recipe. A dry run returns the diff and the new start order |
  | `undo(change)` | Reverts a recipe change |

  Every write is recorded with the client that made it. The Agents page lists them, with Undo.
- **The CLI knows where it is.** `portplane open`, `portplane run test` or `portplane stop` inside a worktree's folder act on that worktree.

### The proxy

- **It answers `*.localhost` on 443** with Portplane's own local CA. The CA is trusted once through the system's password dialog ([ADR-0020](0020-privileged-steps.md), now for Portplane's own steps), and in browsers with their own store, as today's app already does.
- **It issues one certificate per host name, on demand from SNI.**
- **It forwards HTTP/1.1, HTTP/2, WebSockets and server-sent events.**
- Port 443 without root and name resolution on each OS are spikes S6 and S7 below.

### The app

The sidebar holds **Projects**, then **Agents**, then **Settings**. A project opens on its **Worktrees**, and its **Recipe** is the second tab. Settings keeps General, Folders, HTTPS, Machines and Updates. The dekit and portless pages, Addresses, Health as a page, and Setup as a timeline go away. Problems show where they happen: on the worktree, the step or the HTTPS setting.

### What happens to today's app

Today's app keeps working, and keeps getting fixes, until the new one runs the owner's projects every day. Then the new one replaces it. What carries over is knowledge, not code:
- the [field notes](../field-notes.md);
- the visual system and the calm rules;
- the designs of trust, privileged steps and remote machines over SSH ([ADR-0015](0015-remote-transport.md), [ADR-0016](0016-remote-urls.md), [ADR-0026](0026-remote-parity.md)). On a remote machine, the same service runs.

**Done means**, measured as in the review:
- the UI shows a change within 200 ms;
- no dependent starts before its dependency answers;
- a window survives a service restart without a reload;
- `kill -9` of the service leaves every app running and adopted;
- starting 27 apps is no slower than today's 13.4 s.

**Cost we accept:**

- **We own a process supervisor and a proxy:** process groups, Job Objects, terminals for the tools that need one, TLS and HTTP/2. Their bugs are ours now.
- **Portplane leaves dekit and portless.** The pitch changes from "builds on" to "replaces". A user who wants to keep those tools keeps today's release.
- **No-lock-in becomes "export the recipe as JSON".** There is no hand-editable config: the window is the editor.
- **dekit features with no place in the model go:** JavaScript config, arbitrary task graphs and its terminal attach.
- **A new app, written from scratch:** months of work before it replaces today's.

**What would make us revisit it:**

- the owner stops working in many worktrees at once;
- the proxy becomes the main source of bugs: switch to a proven proxy instead of our own;
- an upstream tool ships start on visit and exact state, so that we could build on it again.

## Spikes before the proxy

| # | Question |
|---|---|
| S6 | Port 443 without root: said to need no privilege on macOS since 10.14, to confirm; on Linux through `CAP_NET_BIND_SERVICE` on a helper, `ip_unprivileged_port_start` or socket activation; on Windows, whether anything else holds 443 |
| S7 | Name resolution of `<a>.<b>.localhost` per OS and client: browsers, `curl`, Node, Go, Rust. Which ones still need the hosts file that portless keeps in sync today |
| S8 | Adopting instances after a service crash on each OS: PID reuse, Job Objects without kill-on-close, terminals |
| S9 | Requests held during start: SSR calls between services, hot-reload sockets, and how idle detection treats them |
