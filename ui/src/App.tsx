import { useEffect, useMemo, useRef, useState } from "react";
import { useStore } from "./api/store";
import { Palette } from "./components/Palette";
import { Icon } from "./components/Icon";
import { Toasts } from "./components/ui";
import { desk, first, itemId, type Group } from "./lib/desk";
import { useNow } from "./lib/now";
import { openApp } from "./lib/open";
import { go, useRoute } from "./lib/route";
import { AgentsPage } from "./views/Agents";
import { BranchPage } from "./views/Branch";
import { List } from "./views/List";
import { ProjectPage } from "./views/Project";
import { SettingsPage } from "./views/Settings";
import { Quiet, Welcome } from "./views/Welcome";

/** The desk on the left, what it opens on the right (ADR-0004). */
export function App() {
  const { snapshot, connected } = useStore();
  const route = useRoute();
  const now = useNow();
  const [finding, setFinding] = useState(false);
  const held = useRef<{ id: string; group: Group } | null>(null);
  const picked = useRef<string | null>(null);
  const projects = snapshot?.projects ?? [];

  const project = route.page === "branch" || route.page === "project" ? projects.find((p) => p.label === route.project || p.id === route.project) : undefined;
  const asked = route.page === "branch" ? project?.worktrees.find((w) => w.label === route.worktree || w.key === route.worktree) : undefined;
  const askedId = project && asked ? itemId(project, asked) : null;
  if (held.current && held.current.id !== askedId) held.current = null;

  const items = useMemo(() => desk(projects, now, held.current), [projects, now, askedId]);
  const all = [...items.look, ...items.on, ...items.recent];
  if (askedId && !held.current) {
    const i = all.find((x) => x.id === askedId);
    if (i) held.current = { id: askedId, group: i.group };
  }

  // Nothing chosen: Treehost picks what matters most, and stays with it.
  let auto = route.page === "home" ? all.find((i) => i.id === picked.current) : undefined;
  if (route.page === "home" && !auto) auto = first(items);
  picked.current = auto?.id ?? null;

  const current = asked && project ? { project, w: asked } : auto ? { project: auto.project, w: auto.w } : undefined;
  const currentId = askedId ?? auto?.id;
  const proxied = snapshot?.proxy.running ?? false;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setFinding((f) => !f);
        return;
      }
      const typing = (e.target as HTMLElement).closest?.("input, textarea, select, dialog, [role=dialog]");
      if (typing || e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === "/") {
        e.preventDefault();
        setFinding(true);
      }
      if (e.key === "j" || e.key === "k") {
        const i = all.findIndex((x) => x.id === currentId);
        const next = all[i < 0 ? 0 : Math.min(all.length - 1, Math.max(0, i + (e.key === "j" ? 1 : -1)))];
        if (next) go({ page: "branch", project: next.project.label, worktree: next.w.label });
      }
      if (e.key === "o" && current) openApp(current.project, current.w, proxied);
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  });

  // A new page starts at its top.
  const sheet = useRef<HTMLElement>(null);
  useEffect(() => {
    sheet.current?.scrollTo(0, 0);
  }, [route]);

  if (!snapshot) {
    return (
      <div className="app">
        <nav className="desk" />
        <main className="sheet">
          <p className="page muted">{connected ? "Loading" : "Connecting to Treehost’s service"}</p>
        </main>
      </div>
    );
  }

  let body;
  if (route.page === "agents") body = <AgentsPage />;
  else if (route.page === "settings") body = <SettingsPage />;
  else if (projects.length === 0) body = <Welcome settings={snapshot.settings} />;
  else if (route.page === "project" && project) body = <ProjectPage project={project} tab={route.tab} now={now} proxied={proxied} />;
  else if (current) body = <BranchPage key={currentId} project={current.project} w={current.w} now={now} proxied={proxied} chosen={askedId !== null} />;
  else if (route.page === "branch" || route.page === "project")
    body = (
      <div className="hello">
        <h1>It is not here any more</h1>
        <p>{project ? `${project.label} has no worktree ${route.page === "branch" ? route.worktree : ""} now. It may have been removed.` : "This project is not in the folders Treehost looks at."}</p>
        <a className="btn" href={project ? `#/p/${encodeURIComponent(project.label)}` : "#/"}>
          {project ? `Go to ${project.label}` : "Go to the first screen"}
        </a>
      </div>
    );
  else body = <Quiet projects={projects} />;

  return (
    <div className={`app${route.page === "home" ? " at-home" : ""}`}>
      <List items={items} projects={projects} route={route} currentId={currentId} onFind={() => setFinding(true)} />
      <main className="sheet" ref={sheet}>
        <a className="back" href="#/">
          <Icon name="back" /> All branches
        </a>
        {!connected ? (
          <p className="banner" role="status">
            Reconnecting to Treehost’s service. Your apps keep running.
          </p>
        ) : null}
        {body}
      </main>
      {finding ? <Palette projects={projects} current={current} proxied={proxied} onClose={() => setFinding(false)} /> : null}
      <Toasts />
    </div>
  );
}
