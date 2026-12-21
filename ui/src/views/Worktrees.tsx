import { useState } from "react";
import { api } from "../api/client";
import { useStore } from "../api/store";
import type { InstanceView, ProjectView, RunRecord, WorktreeView } from "../api/types";
import { href } from "../App";
import { Icon } from "../components/Icon";
import { attempt, Dot, Menu } from "../components/ui";
import { duration, runWord, stateWord, summaryTone, tone } from "../lib/format";
import { mainStep } from "../lib/recipe";
import { OutputDrawer, type OutputTarget } from "./OutputDrawer";

export function Worktrees({ project }: { project: ProjectView }) {
  const [open, setOpen] = useState<string | null>(() => project.worktrees.find((w) => w.summary === "failed")?.key ?? null);
  const [output, setOutput] = useState<OutputTarget | null>(null);
  const main = mainStep(project.recipe);
  const proxied = useStore().snapshot?.proxy.running ?? false;

  if (!main) {
    return (
      <div className="empty" style={{ marginTop: 32 }}>
        <h1>How does {project.label} start?</h1>
        <p className="muted">Portplane didn’t find an app to run in this repository. Add its steps in the recipe, once, and every worktree gets an address.</p>
        <a className="btn primary" href={href({ page: "project", project: project.label, tab: "recipe" })}>
          Set up the recipe
        </a>
      </div>
    );
  }

  return (
    <>
      {project.problems.length > 0 ? (
        <div className="banner error" role="alert">
          The recipe has a problem: {project.problems[0].message}.{" "}
          <a href={href({ page: "project", project: project.label, tab: "recipe" })}>Fix it</a>
        </div>
      ) : null}
      <div className="rows">
        {project.worktrees.map((w) => (
          <WorktreeRow
            key={w.key}
            project={project}
            w={w}
            open={open === w.key}
            onToggle={() => setOpen(open === w.key ? null : w.key)}
            onOutput={setOutput}
            proxied={proxied}
          />
        ))}
      </div>
      <p className="note">New worktrees appear here on their own. Removing one stops its apps and frees its addresses.</p>
      {output ? <OutputDrawer target={output} onClose={() => setOutput(null)} /> : null}
    </>
  );
}

function WorktreeRow({
  project,
  w,
  open,
  onToggle,
  onOutput,
  proxied,
}: {
  proxied: boolean;
  project: ProjectView;
  w: WorktreeView;
  open: boolean;
  onToggle: () => void;
  onOutput: (t: OutputTarget) => void;
}) {
  const now = Date.now() / 1000;
  const active = w.summary !== "off";
  const sub = [
    w.main ? "main checkout" : w.branch && w.branch !== w.label ? w.branch : null,
    w.summary === "running" && w.since ? `running for ${duration(now - w.since)}` : null,
    w.summary === "failed" ? failure(w) : null,
    w.keep_running ? "kept running" : null,
  ]
    .filter(Boolean)
    .join(" · ");
  const pm = project.package_manager ?? "npm";
  const openAddress = (e: React.MouseEvent) => {
    e.stopPropagation();
    // Running, or behind the proxy (which starts it and shows its progress): the link opens it.
    if (w.summary === "running" || proxied) return;
    e.preventDefault();
    const tab = window.open("about:blank", "_blank");
    void attempt(async () => {
      await api.start(project.id, w.key);
      // Opened once ready: the proxy shows a starting page when it runs; without it, wait here.
      const url = await waitForUrl(project.id, w.key);
      if (url) {
        // In the desktop app there is no blank tab to fill: open the address itself.
        if (tab) tab.location.href = url;
        else window.open(url, "_blank");
      }
    });
  };

  return (
    <div className={`row${open ? " open" : ""}${w.summary === "failed" ? " failed" : ""}`}>
      <div
        className="row-head"
        role="button"
        tabIndex={0}
        aria-expanded={open}
        onClick={onToggle}
        onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && e.target === e.currentTarget && (e.preventDefault(), onToggle())}
      >
        <Dot tone={summaryTone(w.summary)} label={w.summary} />
        <div>
          <div className="row-title">{w.main ? "main" : w.label}</div>
          {sub ? <div className="row-sub">{sub}</div> : null}
        </div>
        <div className="row-end">
          {w.url ? (
            <a className={`address${active ? "" : " off"}`} href={w.url} target="_blank" rel="noreferrer" onClick={openAddress} title={active ? "Open" : "Start and open"}>
              {w.url.replace(/^https?:\/\//, "")}
            </a>
          ) : null}
          {active ? (
            <button className="btn small hover-only" onClick={(e) => (e.stopPropagation(), void attempt(() => api.stop(project.id, w.key)))}>
              <Icon name="stop" size={12} /> Stop
            </button>
          ) : (
            <button className="btn small hover-only" onClick={(e) => (e.stopPropagation(), void attempt(() => api.start(project.id, w.key)))}>
              <Icon name="play" size={12} /> Start
            </button>
          )}
          <Menu label={`More for ${w.label}`} button={<Icon name="more" />}>
            {(close) => (
              <>
                <button role="menuitem" onClick={() => (close(), void attempt(() => api.start(project.id, w.key, undefined, true)))}>
                  Start every service
                </button>
                <button role="menuitem" disabled={!active} onClick={() => (close(), void attempt(() => api.restart(project.id, w.key)))}>
                  Restart
                </button>
                <button role="menuitem" onClick={() => (close(), void attempt(() => api.keep(project.id, w.key, !w.keep_running)))}>
                  {w.keep_running ? "Stop it when idle" : "Keep it running"}
                </button>
                <button role="menuitem" onClick={() => (close(), void navigator.clipboard.writeText(w.path))}>
                  Copy its folder
                </button>
              </>
            )}
          </Menu>
        </div>
      </div>
      {open ? (
        <div className="row-body">
          <div className="steps-table">
            {project.recipe.steps.map((s) => {
              const i: InstanceView = w.instances[s.id] ?? { state: "off", since: 0 };
              const word = stateWord(i);
              const t = tone(i);
              return (
                <div key={s.id}>
                  <div className="step-line">
                    <Dot tone={t} />
                    <span>{s.id}</span>
                    <span className={`mono${word && t === "bad" ? " state-word bad" : ""}`}>
                      {word || (s.kind === "once" ? (i.state === "done" ? "up to date" : "runs first") : i.url && i.state === "ready" ? i.url.replace(/^https?:\/\//, "") : i.port ? `port ${i.port}` : "")}
                    </span>
                    <button className="btn ghost small" onClick={() => onOutput({ project: project.id, worktree: w.key, title: `${s.id} · ${w.label}`, step: s.id })}>
                      Output
                    </button>
                  </div>
                  {i.state === "failed" && i.excerpt?.length ? <pre className="excerpt">{i.excerpt.join("\n")}</pre> : null}
                </div>
              );
            })}
          </div>
          {(project.recipe.actions ?? []).length > 0 ? (
            <div>
              <div className="sub-head">Run in this worktree</div>
              <div className="chips">
                {(project.recipe.actions ?? []).map((a) => {
                  const r = w.runs[a.id];
                  const busy = r?.status === "running" || r?.status === "waiting";
                  return (
                    <button key={a.id} className="chip" disabled={busy} onClick={() => void attempt(() => api.run(project.id, w.key, a.id))} title={a.command.type === "script" ? `${pm} run ${a.command.name}` : a.command.argv.join(" ")}>
                      {a.id}
                    </button>
                  );
                })}
              </div>
              {(project.recipe.actions ?? []).map((a) => {
                const r = w.runs[a.id];
                return r ? <RunLine key={a.id} name={a.id} r={r} onOutput={() => onOutput({ project: project.id, worktree: w.key, title: `${a.id} · ${w.label}`, action: a.id })} /> : null;
              })}
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

function RunLine({ name, r, onOutput }: { name: string; r: RunRecord; onOutput: () => void }) {
  const t = r.status === "passed" ? "on" : r.status === "failed" ? "bad" : r.status === "cancelled" ? "off" : "busy";
  return (
    <>
      <div className="run-line">
        <Dot tone={t} />
        <strong>{name}</strong>
        <span className={t === "bad" ? "state-word bad" : "muted"}>{runWord(r)}</span>
        {r.who !== "you" ? <span className="faint">· by {r.who}</span> : null}
        <button className="btn ghost small" onClick={onOutput}>
          Output
        </button>
      </div>
      {r.status === "failed" && r.last_lines?.length ? <pre className="excerpt">{r.last_lines.slice(-12).join("\n")}</pre> : null}
    </>
  );
}

function failure(w: WorktreeView): string {
  for (const [id, i] of Object.entries(w.instances)) {
    if (i.state === "failed") return `${id} ${stateWord(i)}`;
  }
  return "something failed";
}

async function waitForUrl(project: string, worktree: string): Promise<string | undefined> {
  const deadline = Date.now() + 180_000;
  while (Date.now() < deadline) {
    const s = await api.state();
    const w = s.projects.find((p) => p.id === project)?.worktrees.find((x) => x.key === worktree);
    if (!w) return undefined;
    if (w.summary === "running") return w.url;
    if (w.summary === "failed" || (s.proxy.running && w.url)) return w.url;
    await new Promise((r) => setTimeout(r, 300));
  }
  return undefined;
}
