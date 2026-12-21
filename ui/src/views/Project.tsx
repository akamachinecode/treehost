import { useState } from "react";
import type { ProjectView, WorktreeView } from "../api/types";
import { Icon } from "../components/Icon";
import { ProjectIcon } from "../components/ProjectIcon";
import { Thumb } from "../components/Thumb";
import { Dot } from "../components/ui";
import { count, facts, hasApp, reason, RECENT, title } from "../lib/desk";
import { openApp } from "../lib/open";
import { href } from "../lib/route";
import { RemoveBranches } from "./Branch";
import { RecipePage } from "./Recipe";

export function ProjectPage({ project, tab, now, proxied }: { project: ProjectView; tab: "branches" | "recipe"; now: number; proxied: boolean }) {
  return (
    <article className="page" aria-label={project.label}>
      <header className="page-head">
        <ProjectIcon id={project.id} label={project.label} size="big" />
        <h1>{project.label}</h1>
        <nav className="tabs" aria-label={project.label}>
          <a href={href({ page: "project", project: project.label, tab: "branches" })} aria-current={tab === "branches" ? "page" : undefined}>
            Branches
          </a>
          <a href={href({ page: "project", project: project.label, tab: "recipe" })} aria-current={tab === "recipe" ? "page" : undefined}>
            How it starts
          </a>
        </nav>
      </header>
      {tab === "recipe" ? <RecipePage key={project.id} project={project} /> : <Tree project={project} now={now} proxied={proxied} />}
    </article>
  );
}

/** The project as a tree: the main checkout is the trunk, each worktree a limb
 *  with its commits on it, and at its end, what it looks like. */
function Tree({ project, now, proxied }: { project: ProjectView; now: number; proxied: boolean }) {
  const [asking, setAsking] = useState<WorktreeView[] | null>(null);
  const main = project.worktrees.find((w) => w.main);
  const at = (w: WorktreeView) => w.work?.changed_at ?? 0;
  const rest = project.worktrees.filter((w) => !w.main).sort((a, b) => at(b) - at(a));
  const awake = (w: WorktreeView) => w.summary !== "off" || w.unseen;
  const finished = rest.filter((w) => w.work?.merged && !awake(w));
  const old = rest.filter((w) => !finished.includes(w) && !awake(w) && now - at(w) > RECENT);
  const alive = rest.filter((w) => !finished.includes(w) && !old.includes(w));
  const row = (w: WorktreeView) => <Limb key={w.key} project={project} w={w} now={now} proxied={proxied} />;

  return (
    <>
      {project.problems.length > 0 ? (
        <p className="banner bad" role="alert">
          <Icon name="warn" /> {project.problems[0].message}. <a href={href({ page: "project", project: project.label, tab: "recipe" })}>Fix how it starts</a>
        </p>
      ) : null}
      {!hasApp(project) ? (
        <p className="banner calm">
          Treehost found no app to run in this repository. <a href={href({ page: "project", project: project.label, tab: "recipe" })}>Say how it starts</a> and every branch gets an address.
        </p>
      ) : null}
      <div className="tree">
        {main ? row(main) : null}
        {alive.map(row)}
        {old.length > 0 ? (
          <details className="limbs" open={alive.length === 0 || undefined}>
            <summary>
              <span className="limb-line" aria-hidden="true" />
              {count(old.length, "older branch", "older branches")}, unchanged for two weeks or more
            </summary>
            {old.map(row)}
          </details>
        ) : null}
        {finished.length > 0 ? (
          <details className="limbs">
            <summary>
              <span className="limb-line" aria-hidden="true" />
              {finished.length === 1 ? "1 finished branch: its work is in main" : `${finished.length} finished branches: their work is in main`}
            </summary>
            <div className="limbs-do">
              <button className="btn small" onClick={() => setAsking(finished)}>
                <Icon name="trash" size={14} /> Remove {finished.length === 1 ? "its worktree" : `their ${finished.length} worktrees`}…
              </button>
            </div>
            {finished.map(row)}
          </details>
        ) : null}
      </div>
      {rest.length === 0 ? <p className="note">A new worktree of this repository shows up here on its own, wherever its folder is.</p> : null}
      {asking ? <RemoveBranches project={project} list={asking} onClose={() => setAsking(null)} /> : null}
    </>
  );
}

function Limb({ project, w, now, proxied }: { project: ProjectView; w: WorktreeView; now: number; proxied: boolean }) {
  const r = reason(w, now);
  const own = Math.min(3, w.work?.ahead ?? 0);
  const on = w.summary === "running" || w.summary === "starting";
  return (
    <div className={`limb-row${w.main ? " main" : ""}${on ? " on" : ""}${w.unseen ? " new" : ""}`}>
      <span className="limb-line" aria-hidden="true">
        {w.main ? <i className="root" /> : null}
        <span className="buds">
          {Array.from({ length: own }, (_, i) => (
            <i key={i} />
          ))}
          {w.work?.uncommitted ? <i className="open" /> : null}
        </span>
      </span>
      <a className="limb-body" href={href({ page: "branch", project: project.label, worktree: w.label })}>
        <Thumb project={project} w={w} size="medium" />
        <span className="limb-text">
          <span className="limb-title">
            {title(w)}
            {w.unseen ? <span className="new-dot" role="img" aria-label="new" /> : null}
          </span>
          <span className={`state ${r.tone}`}>
            {r.tone !== "off" ? <Dot tone={r.tone} /> : null}
            {r.text}
          </span>
          <span className="faint">{facts(w)}</span>
        </span>
      </a>
      {hasApp(project) ? (
        <button className="btn small" aria-label={`Open ${title(w)}`} onClick={() => openApp(project, w, proxied)}>
          Open <Icon name="external" size={13} />
        </button>
      ) : null}
    </div>
  );
}
