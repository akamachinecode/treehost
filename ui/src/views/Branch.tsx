import { useEffect, useState } from "react";
import { api } from "../api/client";
import type { Changes, ProjectView, RunRecord, WorktreeView } from "../api/types";
import { Flow } from "../components/Flow";
import { Icon } from "../components/Icon";
import { ProjectIcon } from "../components/ProjectIcon";
import { Ask, attempt, copy, Dot, Menu, toast } from "../components/ui";
import { changedBy, count, failedStep, hasApp, pageProblem, runningText, title } from "../lib/desk";
import { ago, runWord } from "../lib/format";
import { openApp, shortUrl } from "../lib/open";
import { go, href } from "../lib/route";
import { OutputDrawer, type OutputTarget } from "./OutputDrawer";
import { Stage } from "./Stage";

/** One branch: what it looks like, whether that differs from the main branch,
 *  what it changes, and its tests. `chosen` is false when Treehost picked it to
 *  have something to show, which does not count as looking at it. */
export function BranchPage({ project, w, now, proxied, chosen }: { project: ProjectView; w: WorktreeView; now: number; proxied: boolean; chosen: boolean }) {
  const [output, setOutput] = useState<OutputTarget | null>(null);
  const [asking, setAsking] = useState(false);
  const app = hasApp(project);
  const name = title(w);
  const on = w.summary === "running" || w.summary === "starting";

  // Looked at, once it has been on screen for a moment.
  useEffect(() => {
    if (!chosen || !w.unseen) return;
    const t = setTimeout(() => {
      if (document.visibilityState === "visible") void api.seen(project.id, w.key).catch(() => undefined);
    }, 1500);
    return () => clearTimeout(t);
  }, [chosen, w.unseen, project.id, w.key]);

  const step = failedStep(w);
  const state = step
    ? { tone: "bad" as const, text: `${step} didn’t start` }
    : w.summary === "starting"
      ? { tone: "busy" as const, text: "Starting" }
      : on
        ? { tone: pageProblem(w) ? ("bad" as const) : ("on" as const), text: runningText(w, now) }
        : { tone: "off" as const, text: app ? "Off" : "" };

  return (
    <article className="branch" aria-label={name}>
      <header className="branch-head">
        <div className="branch-name">
          <a className="crumb" href={href({ page: "project", project: project.label, tab: "branches" })}>
            <ProjectIcon id={project.id} label={project.label} size="small" />
            {project.label}
          </a>
          <h1>{name}</h1>
          {w.url ? (
            <button type="button" className="plain address" title="Copy the address" onClick={() => copy(w.url!, "Address copied")}>
              <code>{shortUrl(w.url)}</code> <Icon name="copy" size={14} />
            </button>
          ) : null}
          <p className="branch-line">
            {state.text ? (
              <span className={`state ${state.tone}`}>
                <Dot tone={state.tone} /> {state.text}
              </span>
            ) : null}
            {w.work ? <span>{changedBy(w, now)}</span> : null}
          </p>
        </div>
        <div className="branch-do">
          <Menu label={`More for ${name}`} button={<Icon name="more" />}>
            {(close) => (
              <>
                {app ? (
                  <>
                    <button role="menuitem" disabled={w.summary === "off"} onClick={() => (close(), void attempt(() => api.restart(project.id, w.key)))}>
                      Restart
                    </button>
                    <button role="menuitem" onClick={() => (close(), void attempt(() => api.start(project.id, w.key, undefined, true)))}>
                      Start every service
                    </button>
                    <button role="menuitemcheckbox" aria-checked={w.keep_running} onClick={() => (close(), void attempt(() => api.keep(project.id, w.key, !w.keep_running)))}>
                      {w.keep_running ? "Stop it when nobody uses it" : "Keep it running"}
                    </button>
                    <button role="menuitem" disabled={w.summary !== "running"} onClick={() => (close(), void attempt(() => api.takePicture(project.id, w.key)))}>
                      Take a new picture
                    </button>
                    <hr />
                  </>
                ) : null}
                <button role="menuitem" onClick={() => (close(), copy(w.path, "Folder copied"))}>
                  Copy its folder
                </button>
                {!w.main ? (
                  <button role="menuitem" className="danger" onClick={() => (close(), setAsking(true))}>
                    Remove this worktree…
                  </button>
                ) : null}
              </>
            )}
          </Menu>
          {app && on ? (
            <button className="btn" onClick={() => void attempt(() => api.stop(project.id, w.key))}>
              Stop
            </button>
          ) : null}
          {app && !step && (on || w.pictures.length > 0) ? (
            <button className={`btn${on ? " primary" : ""}`} onClick={() => openApp(project, w, proxied)}>
              Open <Icon name="external" size={14} />
            </button>
          ) : null}
        </div>
      </header>

      {app ? (
        <Stage key={w.key} project={project} w={w} now={now} proxied={proxied} onOutput={(s) => setOutput({ project: project.id, worktree: w.key, title: `${s} in ${name}`, step: s })} />
      ) : (
        <div className="no-app">
          <p>Treehost found no app to run in {project.label}, so this branch has no address and no picture.</p>
          <a className="btn" href={href({ page: "project", project: project.label, tab: "recipe" })}>
            Say how it starts
          </a>
        </div>
      )}

      <div className={`branch-grid${w.main ? " one" : ""}`}>
        {!w.main ? <WhatChanged project={project} w={w} now={now} /> : null}
        <div className="side">
          <Checks project={project} w={w} onOutput={(a) => setOutput({ project: project.id, worktree: w.key, title: `${a} in ${name}`, action: a })} />
          {app ? (
            <section>
              <h2>
                How it runs
                <a href={href({ page: "project", project: project.label, tab: "recipe" })}>Change</a>
              </h2>
              <Flow recipe={project.recipe} size="small" instances={w.instances} label="Steps and their output" onSelect={(s) => setOutput({ project: project.id, worktree: w.key, title: `${s} in ${name}`, step: s })} />
            </section>
          ) : null}
        </div>
      </div>
      {output ? <OutputDrawer target={output} onClose={() => setOutput(null)} /> : null}
      {asking ? <RemoveBranches project={project} list={[w]} onClose={() => setAsking(false)} onDone={() => go({ page: "project", project: project.label, tab: "branches" })} /> : null}
    </article>
  );
}

/** Its commits, hanging from the main branch as on the tree, and its files. */
function WhatChanged({ project, w, now }: { project: ProjectView; w: WorktreeView; now: number }) {
  const [c, setC] = useState<Changes | null>(null);
  const [all, setAll] = useState(false);
  const k = w.work;
  useEffect(() => {
    let gone = false;
    void api.changes(project.id, w.key).then(
      (x) => !gone && setC(x),
      () => undefined,
    );
    return () => {
      gone = true;
    };
    // Git's facts change when its work does.
  }, [project.id, w.key, k?.commit, k?.changed_at, k?.uncommitted]);

  if (!c) return <section className="changes" aria-busy="true" />;
  const dirty = c.files.filter((f) => f.uncommitted).length;
  const added = c.files.reduce((n, f) => n + (f.added ?? 0), 0);
  const removed = c.files.reduce((n, f) => n + (f.removed ?? 0), 0);
  const files = all ? c.files : c.files.slice(0, 8);
  if (c.files.length === 0 && c.commits.length === 0) {
    return (
      <section className="changes">
        <h2>What it changes</h2>
        <p className="muted">{k?.merged ? `Nothing any more: its work is in ${c.base}.` : `Nothing yet: it is the same as ${c.base}.`}</p>
      </section>
    );
  }
  return (
    <section className="changes">
      <h2>
        What it changes
        {w.branch ? (
          <button type="button" className="plain" title="Copy the branch’s name" onClick={() => copy(w.branch!, "Branch name copied")}>
            <code>{w.branch}</code>
          </button>
        ) : null}
      </h2>
      <ol className="limb">
        {dirty > 0 ? (
          <li className="open">
            <span>{count(dirty, "file")} not committed yet</span>
          </li>
        ) : null}
        {c.commits.slice(0, all ? undefined : 6).map((x) => (
          <li key={x.id} title={`${x.id}${x.agent ? `, by ${x.agent}` : ""}`}>
            <span>{x.subject}</span>
            <time>{ago(x.at, now)}</time>
          </li>
        ))}
        <li className="trunk">
          <span>
            {c.base}
            {k && k.behind > 0 ? `, which has moved on by ${count(k.behind, "commit")}` : ""}
          </span>
        </li>
      </ol>
      <p className="files-sum">
        {c.more ? "More than " : ""}
        {count(c.files.length, "file")}, {count(added, "line")} added{removed > 0 ? `, ${removed} removed` : ""}
      </p>
      <ul className="files">
        {files.map((f) => {
          const cut = f.path.lastIndexOf("/") + 1;
          return (
            <li key={f.path} title={f.path}>
              <span className="path">
                <span className="cut">{f.path.slice(0, cut)}</span>
                <b>{f.path.slice(cut)}</b>
              </span>
              <span className="lines">{f.added === undefined ? (f.uncommitted ? "new" : "") : [f.added ? `+${f.added}` : "", f.removed ? `−${f.removed}` : ""].filter(Boolean).join(" ")}</span>
            </li>
          );
        })}
      </ul>
      {!all && (c.files.length > 8 || c.commits.length > 6) ? (
        <button type="button" className="show-more" onClick={() => setAll(true)}>
          Show everything
        </button>
      ) : null}
    </section>
  );
}

/** Tests and other actions: the verdict first, then the way to see why. */
function Checks({ project, w, onOutput }: { project: ProjectView; w: WorktreeView; onOutput: (action: string) => void }) {
  const actions = project.recipe.actions ?? [];
  if (actions.length === 0) return null;
  return (
    <section>
      <h2>Checks</h2>
      <ul className="checks">
        {actions.map((a) => {
          const r: RunRecord | undefined = w.runs[a.id];
          const busy = r?.status === "running" || r?.status === "waiting";
          const tone = !r || r.status === "cancelled" ? "off" : r.status === "passed" ? "on" : r.status === "failed" ? "bad" : "busy";
          // Older than the code it tested: say so instead of a green light.
          const old = r?.status === "passed" && w.work !== undefined && w.work.changed_at > r.started_at;
          return (
            <li key={a.id}>
              <Dot tone={old ? "off" : tone} />
              <span className="check-text">
                <strong>{a.id}</strong>
                {r ? (
                  <button type="button" className="plain" title="See its output" onClick={() => onOutput(a.id)}>
                    {runWord(r)}
                    {old ? ", before the last change" : ""}
                    {r.who !== "you" && !old ? `, run by ${r.who}` : ""}
                  </button>
                ) : (
                  <span className="faint">not run yet</span>
                )}
              </span>
              <button className="btn small" disabled={busy} aria-label={`Run ${a.id}`} onClick={() => void attempt(() => api.run(project.id, w.key, a.id))}>
                {busy ? "Running" : r ? "Run again" : "Run"}
              </button>
              {r?.status === "failed" && r.last_lines?.length ? <pre className="excerpt">{r.last_lines.slice(-8).join("\n")}</pre> : null}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/** Asks before removing worktrees, then says what git refused. */
export function RemoveBranches({ project, list, onClose, onDone }: { project: ProjectView; list: WorktreeView[]; onClose: () => void; onDone?: () => void }) {
  const run = async () => {
    let removed = 0;
    for (const w of list) {
      try {
        await api.remove(project.id, w.key);
        removed++;
      } catch (e) {
        toast(`${title(w)} stays: ${e instanceof Error ? e.message : String(e)}`);
        return;
      }
    }
    toast(removed === 1 ? `Removed ${title(list[0])}` : `Removed ${removed} worktrees`);
    onDone?.();
  };
  const one = list.length === 1;
  return (
    <Ask title={one ? `Remove ${title(list[0])}?` : `Remove ${list.length} worktrees?`} action={one ? "Remove worktree" : `Remove ${list.length} worktrees`} onYes={() => void run()} onClose={onClose}>
      <p>{one ? "Its folder is deleted and its apps stop. The branch and its commits stay in the repository." : "Their folders are deleted and their apps stop. The branches and their commits stay in the repository."}</p>
      <ul>
        {list.map((w) => (
          <li key={w.key}>
            <code>{w.path}</code>
          </li>
        ))}
      </ul>
      <p className="muted">Git refuses when a worktree has changes that are not committed.</p>
    </Ask>
  );
}
