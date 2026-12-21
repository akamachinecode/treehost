import { useEffect, useState } from "react";
import { useStore } from "./api/store";
import { Dot, Toasts } from "./components/ui";
import { Icon } from "./components/Icon";
import { ProjectIcon } from "./components/ProjectIcon";
import { AgentsPage } from "./views/Agents";
import { ProjectPage } from "./views/ProjectPage";
import { SettingsPage } from "./views/Settings";
import { Welcome } from "./views/Welcome";

export type Route =
  | { page: "project"; project: string; tab: "worktrees" | "recipe" }
  | { page: "agents" }
  | { page: "settings" }
  | { page: "home" };

export function parse(hash: string): Route {
  const parts = hash.replace(/^#\/?/, "").split("/").filter(Boolean).map(decodeURIComponent);
  if (parts[0] === "p" && parts[1]) return { page: "project", project: parts[1], tab: parts[2] === "recipe" ? "recipe" : "worktrees" };
  if (parts[0] === "agents") return { page: "agents" };
  if (parts[0] === "settings") return { page: "settings" };
  return { page: "home" };
}

export function href(r: Route): string {
  switch (r.page) {
    case "project":
      return `#/p/${encodeURIComponent(r.project)}${r.tab === "recipe" ? "/recipe" : ""}`;
    case "agents":
      return "#/agents";
    case "settings":
      return "#/settings";
    default:
      return "#/";
  }
}

function useRoute(): Route {
  const [route, setRoute] = useState(() => parse(location.hash));
  useEffect(() => {
    const on = () => setRoute(parse(location.hash));
    addEventListener("hashchange", on);
    return () => removeEventListener("hashchange", on);
  }, []);
  return route;
}

export function App() {
  const { snapshot, connected } = useStore();
  const route = useRoute();
  const projects = snapshot?.projects ?? [];

  // Home goes to the first project with something running, else the first.
  useEffect(() => {
    if (route.page === "home" && projects.length > 0) {
      const busy = projects.find((p) => p.worktrees.some((w) => w.summary !== "off")) ?? projects.find((p) => p.recipe.steps.length > 0) ?? projects[0];
      location.replace(href({ page: "project", project: busy.label, tab: "worktrees" }));
    }
  }, [route.page, projects]);

  if (!snapshot) {
    return (
      <div className="app">
        <aside className="sidebar" />
        <main className="main">
          <div className="page narrow">
            <p className="muted">{connected ? "Loading…" : "Connecting to Treehost’s service…"}</p>
          </div>
        </main>
      </div>
    );
  }

  const running = (id: string) => projects.find((p) => p.id === id)?.worktrees.filter((w) => w.summary === "running" || w.summary === "starting").length ?? 0;
  const failed = (id: string) => projects.find((p) => p.id === id)?.worktrees.some((w) => w.summary === "failed") ?? false;
  const current = route.page === "project" ? projects.find((p) => p.label === route.project || p.id === route.project) : undefined;
  // Repositories Treehost has no steps for (dotfiles, notes…) wait folded at the end.
  const withRecipe = projects.filter((p) => p.recipe.steps.length > 0);
  const others = projects.filter((p) => p.recipe.steps.length === 0);
  const item = (p: (typeof projects)[number]) => {
    const n = running(p.id);
    return (
      <a key={p.id} className="nav" href={href({ page: "project", project: p.label, tab: "worktrees" })} aria-current={current?.id === p.id ? "page" : undefined}>
        <ProjectIcon id={p.id} label={p.label} />
        <span className="label" title={p.label}>
          {p.label}
        </span>
        {failed(p.id) ? (
          <span className="count">
            <Dot tone="bad" label="something failed" />
          </span>
        ) : n > 0 ? (
          <span className="count">
            <Dot tone="on" /> {n}
          </span>
        ) : null}
      </a>
    );
  };

  let body;
  if (route.page === "agents") body = <AgentsPage />;
  else if (route.page === "settings") body = <SettingsPage />;
  else if (current && route.page === "project") body = <ProjectPage project={current} tab={route.tab} />;
  else body = <Welcome />;

  return (
    <div className="app">
      <nav className="sidebar" aria-label="Treehost">
        <div className="sidebar-group">Projects</div>
        {withRecipe.map(item)}
        {projects.length === 0 ? <p className="sidebar-group">None yet</p> : null}
        {others.length > 0 ? (
          <details className="sidebar-more" open={others.some((p) => p.id === current?.id)}>
            <summary className="nav">
              <span className="icon-tile">+</span>
              {others.length} more without a recipe
            </summary>
            {others.map(item)}
          </details>
        ) : null}
        <div className="sidebar-group">Agents</div>
        <a className="nav" href="#/agents" aria-current={route.page === "agents" ? "page" : undefined}>
          <span className="icon-tile">
            <Icon name="agent" size={14} />
          </span>
          Activity
        </a>
        <div className="spacer" />
        <a className="nav" href="#/settings" aria-current={route.page === "settings" ? "page" : undefined}>
          <span className="icon-tile">
            <Icon name="settings" size={14} />
          </span>
          Settings
        </a>
      </nav>
      <main className="main">
        {!connected ? (
          <div className="page" style={{ paddingBottom: 0 }}>
            <div className="banner" role="status">
              Reconnecting to Treehost’s service… Your apps keep running.
            </div>
          </div>
        ) : null}
        {body}
      </main>
      <Toasts />
    </div>
  );
}
