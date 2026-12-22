// The API client: requests carry the token the service writes into the page,
// and say they come from "you", so the activity log can tell people from
// agents.

import type {
  Activity,
  Changes,
  FolderView,
  Info,
  Recipe,
  RecipeOutcome,
  RunRecord,
  Settings,
  Snapshot,
  StepId,
  Update,
} from "./types";

function token(): string {
  const meta = document.querySelector('meta[name="treehost-token"]');
  return meta?.getAttribute("content") ?? "";
}

export class ApiError extends Error {
  constructor(
    message: string,
    readonly status: number,
    readonly body: unknown,
  ) {
    super(message);
  }
}

async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(path, {
    method,
    headers: {
      "X-Treehost-Token": token(),
      "X-Treehost-Client": "you",
      ...(body === undefined ? {} : { "Content-Type": "application/json" }),
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  const data = text ? (JSON.parse(text) as unknown) : undefined;
  const said = (data as { message?: string } | undefined)?.message;
  // A recipe with problems comes back as 422 with the problems, not as an error.
  if (!res.ok && (res.status !== 422 || said)) {
    const message = said ?? `HTTP ${res.status}`;
    throw new ApiError(message, res.status, data);
  }
  return data as T;
}

const wt = (p: string, w: string) => `/api/projects/${encodeURIComponent(p)}/worktrees/${encodeURIComponent(w)}`;

export const api = {
  info: () => call<Info>("GET", "/api/info"),
  state: () => call<Snapshot>("GET", "/api/state"),
  activity: (limit = 100) => call<Activity[]>("GET", `/api/activity?limit=${limit}`),
  settings: (s: Settings) => call<void>("PUT", "/api/settings", s),
  rescan: () => call<void>("POST", "/api/rescan"),
  trust: () => call<{ done: string[]; problems: string[] }>("POST", "/api/proxy/trust"),
  setRecipe: (p: string, recipe: Recipe, dryRun = false) =>
    call<RecipeOutcome>("PUT", `/api/projects/${encodeURIComponent(p)}/recipe`, { recipe, dry_run: dryRun }),
  undo: (p: string, change?: number) =>
    call<void>("POST", `/api/projects/${encodeURIComponent(p)}/recipe/undo`, change === undefined ? {} : { change }),
  proposal: (p: string) => call<Recipe>("GET", `/api/projects/${encodeURIComponent(p)}/proposal`),
  dekit: (p: string) => call<{ recipe: Recipe; file: string }>("GET", `/api/projects/${encodeURIComponent(p)}/dekit`),
  folders: (p: string) => call<FolderView[]>("GET", `/api/projects/${encodeURIComponent(p)}/folders`),
  start: (p: string, w: string, steps?: StepId[], all = false) =>
    call<void>("POST", `${wt(p, w)}/start`, steps ? { steps } : { all }),
  stop: (p: string, w: string, steps?: StepId[]) => call<void>("POST", `${wt(p, w)}/stop`, steps ? { steps } : {}),
  restart: (p: string, w: string) => call<void>("POST", `${wt(p, w)}/restart`, {}),
  keep: (p: string, w: string, keep: boolean) => call<void>("PUT", `${wt(p, w)}/keep`, { keep }),
  run: (p: string, w: string, action: StepId) => call<RunRecord | undefined>("POST", `${wt(p, w)}/actions/${encodeURIComponent(action)}`, {}),
  logs: (p: string, w: string, q: { step?: string; action?: string }, lines = 400) => {
    const k = q.step ? `step=${encodeURIComponent(q.step)}` : `action=${encodeURIComponent(q.action ?? "")}`;
    return call<{ lines: string[] }>("GET", `${wt(p, w)}/logs?${k}&lines=${lines}`);
  },
  changes: (p: string, w: string) => call<Changes>("GET", `${wt(p, w)}/changes`),
  seen: (p: string, w: string) => call<void>("POST", `${wt(p, w)}/seen`),
  takePicture: (p: string, w: string) => call<void>("POST", `${wt(p, w)}/picture`, {}),
  setPages: (p: string, pages: string[]) => call<void>("PUT", `/api/projects/${encodeURIComponent(p)}/pages`, { pages }),
  remove: (p: string, w: string) => call<void>("DELETE", wt(p, w)),
  /** `v` is the picture's time, so a new one is never taken for an old one. */
  pictureUrl: (p: string, w: string, q: { page: string; v: number; size?: "phone" | "desktop"; when?: "seen" }) => {
    const s = new URLSearchParams({ page: q.page, size: q.size ?? "desktop", v: String(q.v), token: token() });
    if (q.when) s.set("when", q.when);
    return `${wt(p, w)}/picture?${s.toString()}`;
  },
  iconUrl: (p: string) => `/api/projects/${encodeURIComponent(p)}/icon?token=${encodeURIComponent(token())}`,
  logStreamUrl: (p: string, w: string, q: { step?: string; action?: string }) => {
    const k = q.step ? `step=${encodeURIComponent(q.step)}` : `action=${encodeURIComponent(q.action ?? "")}`;
    return `${wt(p, w)}/logs/stream?${k}&token=${encodeURIComponent(token())}`;
  },
};

/** Follows the event stream; reconnects by itself, and starts again from a
 *  full snapshot each time, so a window survives a service restart. */
export function follow(onUpdate: (u: Update) => void, onConnection: (up: boolean) => void): () => void {
  let es: EventSource | null = null;
  let closed = false;
  let retry: ReturnType<typeof setTimeout> | undefined;
  const open = () => {
    es = new EventSource(`/api/events?token=${encodeURIComponent(token())}`);
    for (const kind of ["snapshot", "project", "worktree", "activity"] as const) {
      es.addEventListener(kind, (e) => {
        const data = JSON.parse((e as MessageEvent).data as string) as unknown;
        if (kind === "snapshot" && !(data as { type?: string }).type) {
          onUpdate({ type: "snapshot", snapshot: data as Snapshot });
        } else {
          onUpdate(data as Update);
        }
      });
    }
    es.onopen = () => onConnection(true);
    es.onerror = () => {
      onConnection(false);
      es?.close();
      if (!closed) retry = setTimeout(open, 1000);
    };
  };
  open();
  return () => {
    closed = true;
    clearTimeout(retry);
    es?.close();
  };
}
