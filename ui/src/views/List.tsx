import { useState } from "react";
import type { ProjectView } from "../api/types";
import { Icon } from "../components/Icon";
import { ProjectIcon } from "../components/ProjectIcon";
import { Thumb } from "../components/Thumb";
import { Dot } from "../components/ui";
import { hasApp, type Group, type Item } from "../lib/desk";
import { href, type Route } from "../lib/route";

const NAMES: Record<Group, string> = { look: "New since you looked", on: "Running", recent: "Lately" };
/** How many rows a group shows before it folds: a long queue is a directory. */
const SHOWN: Record<Group, number> = { look: 7, on: 7, recent: 5 };

/** The desk: what wants a look, what runs, the latest work, and the projects. */
export function List({ items, projects, route, currentId, onFind }: { items: Record<Group, Item[]>; projects: ProjectView[]; route: Route; currentId?: string; onFind: () => void }) {
  const apps = projects.filter(hasApp);
  const others = projects.filter((p) => !hasApp(p));
  const here = route.page === "project" ? route.project : null;
  const mod = navigator.platform.startsWith("Mac") ? "⌘" : "Ctrl";

  const project = (p: ProjectView) => (
    <a key={p.id} className="project-row" href={href({ page: "project", project: p.label, tab: "branches" })} aria-current={here === p.label ? "page" : undefined}>
      <ProjectIcon id={p.id} label={p.label} />
      <span className="cut" title={p.label}>
        {p.label}
      </span>
      {p.worktrees.length > 1 ? (
        <span className="faint" title={`${p.worktrees.length - 1} besides the main checkout`}>
          {p.worktrees.length - 1}
        </span>
      ) : null}
    </a>
  );

  return (
    <nav className="desk" aria-label="Branches and projects" onKeyDown={arrows}>
      <button type="button" className="find" onClick={onFind}>
        <Icon name="search" />
        Find a branch
        <kbd>{mod} K</kbd>
      </button>
      <div className="desk-scroll">
        {(["look", "on", "recent"] as const).map((g) => (
          <Section key={g} group={g} items={items[g]} currentId={currentId} />
        ))}
        {projects.length > 0 ? (
          <section>
            <h2>Projects</h2>
            {apps.map(project)}
            {others.length > 0 ? (
              <details className="more" open={others.some((p) => p.label === here) || undefined}>
                <summary>{others.length} without an app</summary>
                {others.map(project)}
              </details>
            ) : null}
          </section>
        ) : null}
      </div>
      <footer>
        <a href="#/agents" aria-current={route.page === "agents" ? "page" : undefined}>
          <Icon name="chat" /> Agents
        </a>
        <a href="#/settings" aria-current={route.page === "settings" ? "page" : undefined}>
          <Icon name="settings" /> Settings
        </a>
      </footer>
    </nav>
  );
}

function Section({ group, items, currentId }: { group: Group; items: Item[]; currentId?: string }) {
  const [all, setAll] = useState(false);
  if (items.length === 0) return null;
  const n = SHOWN[group];
  // One more row costs what "1 more" would.
  const shown = all || items.length <= n + 1 ? items : items.slice(0, n);
  return (
    <section>
      <h2>
        {NAMES[group]} {group === "look" ? <span className="tally">{items.length}</span> : null}
      </h2>
      {shown.map((i) => (
        <a key={i.id} className={`branch-row${i.w.unseen ? " new" : ""}`} href={href({ page: "branch", project: i.project.label, worktree: i.w.label })} aria-current={currentId === i.id ? "page" : undefined}>
          <Thumb project={i.project} w={i.w} />
          <span className="branch-text">
            <span className="branch-title">
              <span className="lines-2">{i.title}</span>
              {i.w.unseen ? <span className="new-dot" role="img" aria-label="new" /> : null}
            </span>
            <span className="branch-where cut">{i.where}</span>
            <span className={`branch-why ${i.tone === "bad" ? "lines-2" : "cut"}`} title={i.reason}>
              {i.tone !== "off" ? <Dot tone={i.tone} /> : null}
              {i.reason}
            </span>
          </span>
        </a>
      ))}
      {shown.length < items.length ? (
        <button type="button" className="show-more" onClick={() => setAll(true)}>
          {items.length - shown.length} more
        </button>
      ) : null}
    </section>
  );
}

/** Up and down move between the rows. */
function arrows(e: React.KeyboardEvent<HTMLElement>) {
  const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
  if (!step) return;
  const rows = [...e.currentTarget.querySelectorAll<HTMLElement>(".find, .desk-scroll a, .desk-scroll button, summary")].filter((x) => x.offsetParent !== null);
  const i = rows.indexOf(document.activeElement as HTMLElement);
  if (i < 0) return;
  e.preventDefault();
  rows[Math.min(rows.length - 1, Math.max(0, i + step))]?.focus();
}
