import { api } from "../api/client";
import type { ProjectView, WorktreeView } from "../api/types";
import { attempt } from "../components/ui";

/** Opens a branch's app in the browser, starting it first when it is off. */
export function openApp(project: ProjectView, w: WorktreeView, proxied: boolean, page = "/") {
  const at = (url: string) => (page === "/" ? url : url.replace(/\/$/, "") + page);
  if (w.unseen) void api.seen(project.id, w.key).catch(() => undefined);
  // Running, or behind the proxy (which starts it and shows its progress).
  if (w.url && (w.summary === "running" || proxied)) {
    window.open(at(w.url), "_blank", "noreferrer");
    return;
  }
  const tab = window.open("about:blank", "_blank");
  void attempt(async () => {
    await api.start(project.id, w.key);
    const url = await ready(project.id, w.key);
    if (!url) {
      tab?.close();
      return;
    }
    // In the desktop app there is no blank tab to fill: open the address itself.
    if (tab) tab.location.href = at(url);
    else window.open(at(url), "_blank");
  });
}

async function ready(project: string, worktree: string): Promise<string | undefined> {
  const deadline = Date.now() + 180_000;
  while (Date.now() < deadline) {
    const s = await api.state();
    const w = s.projects.find((p) => p.id === project)?.worktrees.find((x) => x.key === worktree);
    if (!w || w.summary === "failed") return undefined;
    if (w.summary === "running") return w.url;
    await new Promise((r) => setTimeout(r, 300));
  }
  return undefined;
}

/** An address without what every address has in common. */
export function shortUrl(url: string): string {
  return url.replace(/^https?:\/\//, "").replace(/\/$/, "");
}
