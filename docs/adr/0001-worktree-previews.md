# ADR-0001: Every worktree gets an address that always works

- **Status:** Accepted
- **Date:** 2026-12-21

![A project's worktrees, each with its address; one is open with its steps and a passing test run](../images/worktrees-light.png)

## In one paragraph

Treehost gives **local previews to every worktree**. Each branch you or an agent works on has a `.localhost` address. Opening the address starts what the branch needs, in the right order, and stops it again when nobody uses it. A project says how it starts in a **recipe** that you build in the window, never in YAML, and every worktree uses it. Tests, builds and migrations are buttons on the worktree. Agents use the same API through MCP, so they ask for an address instead of starting a second server. To make this possible, Treehost runs the processes and the proxy itself, in a small background service.

## What it has to do

The app before this one, [Portplane](https://github.com/akamachinecode/portplane), was a window onto two tools: dekit runs the processes, portless gives them addresses. After daily use its owner's verdict was that it was "only an interface" for them. A stress test with about 300 dev servers showed that the problems were where the tools meet:

- **The state shown was not the real state.** The runner called a task ready as soon as it started; the window polled; routes outlived their process.
- **The unit was wrong.** Two thirds of the tasks belonged to worktrees. The questions people ask are *"show me this branch"*, *"do its tests pass?"* and *"stop what I'm not using"*, not *"restart task `worktrees/x/web`"*.
- **Every project needed patches by hand:** shells around commands to pass a port, scripts to share addresses between services, lists of variables to unset.
- **Agents started duplicate servers,** and every server inherited the environment of whoever started the runner.

The requirements for the new concept:

- **Configuration happens in the window**: simple, visual and interactive.
- **It looks simple**: diagrams where they explain more than words, and calm by default ([ADR-0003](0003-calm-interface.md)).
- **It runs the tests** and the other everyday commands of each worktree.
- **Agents are first-class users**, with the same powers as a person.

## Criteria

| Criterion | Weight | Why |
|---|---|---|
| Fits how people work now: worktrees, agents, review | High | The verdict above |
| The state shown is the real state, instantly | High | The top failures of the app before |
| Set up without files, in a few clicks | High | A requirement |
| Agents can do everything a person can, safely | High | A requirement; they already start duplicate servers |
| Size of the work and its risk | Medium | One maintainer |

## Options

| | A. A better window onto a runner and a proxy | B. Own runner and proxy, a list of tasks | C. Worktree previews, with our own runner and proxy |
|---|---|---|---|
| Fits how people work now | No: still tasks and runners | No | Yes |
| Real state, instantly | Partly: the runner does not say when an app is really up | Yes | Yes |
| An address that starts its app | Impossible: an app that is off has no route | Possible, not the point | The point |
| Setup without files | Partly: the runner's YAML underneath | Yes | Yes |
| Work | Small | Large | Large |

## Verdict

**Option C.**

### The model

```mermaid
flowchart LR
  P[Project] -- has one --> R[Recipe]
  P -- has many --> W[Worktree]
  R -- lists --> S["Steps<br/>services and once-steps"]
  R -- lists --> A["Actions<br/>test, build, e2e, migrate…"]
  W -- "× each step" --> I["Instance<br/>process · port · address"]
```

- **Project:** a git repository under one of the user's folders. A new worktree appears on its own. A deleted one stops its instances and frees their addresses.
- **Recipe:** how the project starts, defined once per project and the same for every worktree.
  - **Steps** are either **services**, which keep running (an API, a web app, a database), or **once-steps**, which run before the rest and finish (install, codegen).
  - **Actions** run on demand: tests, builds, migrations, end-to-end tests.
- **Instance:** one step running in one worktree: a process group, a port Treehost picked, and an address.

**Addresses:**

- `<worktree>.<project>.localhost` for the step marked as the main address;
- `<step>.<worktree>.<project>.localhost` for the others;
- the main checkout drops `<worktree>`, so it is simply `shop.localhost`.

### The recipe, set in the window

![The recipe editor: the start order drawn on top, the steps, and the selected step's settings](../images/recipe-light.png)

- **The start order is a drawing, not a setting.** The top of the page draws the steps in columns by dependency, and the drawing changes as you edit.
- **Each step is a short form**, with no free text where a choice will do: its folder, its command (picked from that folder's scripts, or *Other…*), whether it keeps running or runs first, when it counts as ready, and what it waits for. A choice that would create a loop is refused.
- **Treehost proposes the first recipe** from workspaces, frameworks, lockfiles and Compose files, or imports the tasks of an existing `dekit.yaml`.
- **Every change saves at once and can be undone.** Each change is recorded with who made it: a person, or which agent.
- **Where the recipe lives:** in Treehost's own data folder, as plain JSON, keyed by the repository. It can be exported and applied. A file committed in the repository was rejected for now: branches would disagree on it, and "applies to every worktree" would stop being true.

### What Treehost does when it runs a step

- **A port.** It picks a free one and passes `PORT` and `HOST=127.0.0.1`. For frameworks known to ignore `PORT` (Vite, Astro, Sanity, Remotion…), it adds the flags too. *Other…* commands may use `$PORT`, which Treehost expands itself, with no shell, so recipes work the same on every system. A service with a port written into it keeps that port.
- **A clean environment.** The login shell's, without the markers of coding agents, never the environment of whoever started the service.
- **Its siblings' addresses.** Every step gets `<STEP>_URL` for the other services of its worktree, `TREEHOST_URL` with its own, and `NODE_EXTRA_CA_CERTS`.
- **Install once.** Install is a once-step: it runs again when the lockfile changed since its last success in that worktree.
- **A ready check, always.** The default is "its address answers". What depends on a step waits for it.
- **One owner.** Stopping ends the whole process group and drops the route in the same step.

### What happens when you open an address

```mermaid
sequenceDiagram
  participant B as Browser
  participant X as Proxy
  participant S as Supervisor
  B->>X: GET https://fix-cart.shop.localhost
  X->>S: start fix-cart · web
  X-->>B: "Starting fix-cart" page with live progress
  S->>S: install (up to date) → api ready → web ready
  B->>X: the page reloads
  X-->>B: the app
```

- **A page load** for an app that is off gets the starting page, which shows the steps as they become ready, then reloads into the app. A failure shows its last lines and a way to try again.
- **Other requests**, such as `fetch`, calls between services and WebSockets, are held until the app is ready, for up to 60 s.
- **An unknown address** gets a page listing the addresses that exist.
- **Idle:** a worktree with no request and no open connection for 30 minutes stops. An open tab with hot reload counts as in use. *Keep running* pins a worktree.

### States

```mermaid
stateDiagram-v2
  [*] --> Off
  Off --> Waiting: open · start · agent · action
  Waiting --> Starting: its dependencies are ready
  Waiting --> Blocked: a dependency failed
  Starting --> Ready: ready check passes
  Starting --> Failed: exits, or no answer in time
  Ready --> Failed: exits
  Ready --> Stopping: stop · idle · worktree deleted
  Stopping --> Off
  Failed --> Waiting: start again
  Blocked --> Waiting: the dependency starts again
```

The supervisor sends each change to the window the moment it happens. A failed step shows the last lines of its output; the full output opens on demand, one step at a time.

### Tests and other actions

- **Each worktree shows the project's actions as buttons.** The recipe proposes them from `package.json` scripts.
- **An action can need services.** End-to-end tests start `web` first and get `WEB_URL`, so they run against the worktree's real address.
- **A result is pass or fail, its duration and its last lines.** For runners that print a known summary (Vitest, Jest, Playwright, `cargo test`, `go test`), it also shows how many tests passed.
- **One run per action and worktree at a time.** A second request, from a person or an agent, joins the run already going.

### One service, three clients

```mermaid
flowchart LR
  W[Window and tray] --> S
  C[treehost CLI] --> S
  M[treehost mcp] --> S
  S["Treehost service<br/>recipes · supervisor · proxy · API"] --> A[apps]
```

- **A background service owns everything:** `treehost service`, started at login by launchd (macOS), systemd `--user` (Linux) or a logon task (Windows). Closing or crashing the window never touches an app.
- **Apps survive the service.** Each instance runs in its own process group with its output going to a file, and the service records its process id and start time. A service that restarts adopts the instances still alive and drops the rest.
- **The API is the one surface.** JSON and server-sent events on 127.0.0.1, and on `https://treehost.localhost` through the proxy, with a token in a file only the user can read. The token survives restarts, so a window or a tab reconnects by itself.
- **MCP** (`treehost mcp`, over stdio) has eight tools:

  | Tool | Does |
  |---|---|
  | `list_projects` | What exists, with state and addresses |
  | `preview` | Returns a worktree's address, starting it and waiting until it is ready if needed. Calling it twice is safe |
  | `stop` | Stops a worktree's instances |
  | `run` | Runs a test, a build or another action and returns its result |
  | `logs` | Recent output of a step or an action |
  | `get_recipe`, `change_recipe` | Reads or changes a recipe. A dry run returns what would change |
  | `undo` | Reverts the last recipe change |

  Every write is recorded with the client that made it, and the Activity page lists them.
- **The CLI knows where it is.** `treehost open`, `treehost run test` or `treehost stop` inside a worktree's folder act on that worktree. So do an agent's calls.

### The proxy

- **It answers `*.localhost` on port 443** with Treehost's own certificate authority, made on this computer and constrained to `localhost`. `treehost trust` adds it to the system's store and the browsers' stores, once.
- **It issues one certificate per host name,** the first time a browser asks for it.
- **It forwards HTTP/1.1, HTTP/2, WebSockets and server-sent events.**
- **Without permission for port 443** (Linux, before `treehost trust`), it uses the first free port of a short list and says so in Settings.

**Cost we accept:**

- **We own a process supervisor and a proxy:** process groups, adoption, TLS and HTTP/2. Their bugs are ours.
- **There is no hand-editable config.** The window is the editor; no lock-in means "export the recipe as JSON".
- **Steps have no terminal.** Output goes to files, so tools that need an interactive terminal do not get one.

**What would make us revisit it:**

- people stop working in many worktrees at once;
- the proxy becomes the main source of bugs: switch to a proven proxy instead of our own;
- an upstream tool ships start on visit and exact state, so that we could build on it.
