import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api/client";
import type { Action, Command, FolderView, ProblemView, ProjectView, Ready, Recipe, Step, StepId } from "../api/types";
import { Icon } from "../components/Icon";
import { attempt, Field, LazyInput, Menu, Segmented, toast } from "../components/ui";
import { ago } from "../lib/format";
import {
  columns,
  commandText,
  freeName,
  label,
  removeStep,
  replaceAction,
  replaceStep,
  splitArgs,
  suggestions,
  wouldCycle,
} from "../lib/recipe";

type Selection = { kind: "step" | "action"; id: StepId } | null;

/** The recipe page: how a project starts, set with clicks (ADR-0033). Every
 *  change saves at once and can be undone; the service refuses a recipe with
 *  problems and the page says why. */
export function RecipePage({ project }: { project: ProjectView }) {
  const [draft, setDraft] = useState<Recipe>(project.recipe);
  const [problems, setProblems] = useState<ProblemView[]>([]);
  const [sel, setSel] = useState<Selection>(() => (project.recipe.steps[0] ? { kind: "step", id: project.recipe.steps[0].id } : null));
  const [folders, setFolders] = useState<FolderView[]>([]);
  const [proposal, setProposal] = useState<Recipe | null>(null);
  const [dekit, setDekit] = useState<{ recipe: Recipe; file: string } | null>(null);
  const seq = useRef(0);
  const pending = useRef(false);
  const pm = project.package_manager ?? "npm";

  // Follow the saved recipe (another window, the CLI, an agent) unless a save is on its way.
  useEffect(() => {
    if (!pending.current) setDraft(project.recipe);
  }, [project.recipe]);

  useEffect(() => {
    void api.folders(project.id).then(setFolders, () => undefined);
    void api.proposal(project.id).then(setProposal, () => undefined);
    void api.dekit(project.id).then(setDekit, () => setDekit(null));
  }, [project.id]);

  const save = (next: Recipe, nextSel: Selection = sel) => {
    setDraft(next);
    setSel(nextSel);
    const n = ++seq.current;
    pending.current = true;
    void api
      .setRecipe(project.id, next)
      .then((out) => {
        if (n !== seq.current) return;
        setProblems(out.saved || out.problems.length === 0 ? [] : out.problems);
      })
      .catch((e: Error) => toast(e.message))
      .finally(() => {
        if (n === seq.current) pending.current = false;
      });
  };

  const cols = useMemo(() => columns(draft), [draft]);
  const step = sel?.kind === "step" ? draft.steps.find((s) => s.id === sel.id) : undefined;
  const action = sel?.kind === "action" ? (draft.actions ?? []).find((a) => a.id === sel.id) : undefined;
  const sugg = proposal ? suggestions(draft, proposal) : { steps: [], actions: [] };
  const worktrees = project.worktrees.length;

  const addStep = (kind: "service" | "once", base?: Step) => {
    const id = freeName(draft, base?.id ?? (kind === "service" ? "web" : "setup"));
    const install = draft.steps.find((s) => s.kind === "once");
    const s: Step = base
      ? { ...base, id, needs: (base.needs ?? []).filter((n) => draft.steps.some((x) => x.id === n)) }
      : {
          id,
          folder: ".",
          command: { type: "script", name: kind === "service" ? "dev" : "build" },
          kind,
          ready: kind === "service" ? { type: "address" } : { type: "finished" },
          needs: kind === "service" && install ? [install.id] : [],
        };
    save({ ...draft, steps: [...draft.steps, s] }, { kind: "step", id });
  };
  const addAction = (base?: Action) => {
    const id = freeName(draft, base?.id ?? "test");
    const a: Action = base ? { ...base, id, needs: (base.needs ?? []).filter((n) => draft.steps.some((x) => x.id === n)) } : { id, folder: ".", command: { type: "script", name: "test" } };
    save({ ...draft, actions: [...(draft.actions ?? []), a] }, { kind: "action", id });
  };

  return (
    <>
      <div className="recipe-bar">
        <span>
          How {project.label} starts. It applies to {worktrees === 1 ? "its worktree" : `all ${worktrees} worktrees`} and saves as you go.
        </span>
        <span className="grow" />
        <button className="btn small" disabled={project.history.length === 0} onClick={() => void attempt(() => api.undo(project.id))}>
          <Icon name="undo" size={14} /> Undo
        </button>
        <Menu label="Add" button={<Icon name="plus" />}>
          {(close) => (
            <>
              <button role="menuitem" onClick={() => (close(), addStep("service"))}>
                A service that keeps running
              </button>
              <button role="menuitem" onClick={() => (close(), addStep("once"))}>
                A step that runs first, once
              </button>
              <button role="menuitem" onClick={() => (close(), addAction())}>
                An action: tests, a build…
              </button>
            </>
          )}
        </Menu>
      </div>

      {dekit && JSON.stringify(dekit.recipe.steps) !== JSON.stringify(draft.steps) ? (
        <div className="suggest" style={{ marginTop: 0, marginBottom: 16 }}>
          <span>
            Your <span className="mono">{dekit.file}</span> runs {dekit.recipe.steps.length} task{dekit.recipe.steps.length === 1 ? "" : "s"} in this project.
          </span>
          <button className="btn small" onClick={() => save({ steps: dekit.recipe.steps, actions: draft.actions }, dekit.recipe.steps[0] ? { kind: "step", id: dekit.recipe.steps[0].id } : null)}>
            Use them as the recipe
          </button>
        </div>
      ) : null}

      {problems.length > 0 ? (
        <div className="problems" role="alert">
          {problems.map((p) => (
            <div className="banner error" key={p.code + p.message} style={{ marginBottom: 0 }}>
              Not saved: {p.message}
            </div>
          ))}
        </div>
      ) : null}

      {cols.length > 0 ? (
        <div className="order" aria-label="Start order">
          {cols.map((col, i) => (
            <Fragment key={i}>
              {i > 0 ? (
                <span className="order-arrow">
                  <Icon name="arrow" />
                </span>
              ) : null}
              <div className="order-col">
                {col.map((id) => {
                  const s = draft.steps.find((x) => x.id === id)!;
                  return (
                    <button key={id} className="pill" aria-pressed={sel?.kind === "step" && sel.id === id} onClick={() => setSel({ kind: "step", id })}>
                      <strong>{id}</strong>
                      <small>{s.kind === "once" ? "runs first" : s.main ? "main address" : "keeps running"}</small>
                    </button>
                  );
                })}
              </div>
            </Fragment>
          ))}
        </div>
      ) : (
        <div className="empty" style={{ margin: "24px 0" }}>
          <p className="muted">No steps yet. Add the services this project runs, or pick from what Portplane found below.</p>
        </div>
      )}

      <div className="recipe-grid">
        <div>
          <div className="card-list">
            {draft.steps.map((s) => (
              <button key={s.id} className="card" aria-pressed={sel?.kind === "step" && sel.id === s.id} onClick={() => setSel({ kind: "step", id: s.id })}>
                <strong>
                  {s.id}
                  {s.main ? <span className="faint"> · main address</span> : null}
                </strong>
                <span className="kind">{s.kind === "once" ? "runs first" : "service"}</span>
                <span className="mono">
                  {s.folder && s.folder !== "." ? `${s.folder} · ` : ""}
                  {commandText(s.command, pm)}
                </span>
                <span className="line">
                  {readyText(s.ready)}
                  {s.needs?.length ? ` · waits for ${s.needs.join(", ")}` : ""}
                </span>
              </button>
            ))}
          </div>
          {sugg.steps.map((s) => (
            <div className="suggest" key={`s-${s.id}-${s.folder}`}>
              <span>
                Found in the repository: <strong>{s.folder ?? "."}</strong> runs <span className="mono">{commandText(s.command, pm)}</span>
              </span>
              <button className="btn small" onClick={() => addStep(s.kind, s)}>
                Add as a step
              </button>
            </div>
          ))}

          <h2 className="section-title">
            On demand <span className="grow" />
          </h2>
          <div className="card-list">
            {(draft.actions ?? []).map((a) => (
              <button key={a.id} className="card" aria-pressed={sel?.kind === "action" && sel.id === a.id} onClick={() => setSel({ kind: "action", id: a.id })}>
                <strong>{a.id}</strong>
                <span className="kind">{a.needs?.length ? `starts ${a.needs.join(", ")} first` : "no servers needed"}</span>
                <span className="mono">
                  {a.folder && a.folder !== "." ? `${a.folder} · ` : ""}
                  {commandText(a.command, pm)}
                </span>
              </button>
            ))}
          </div>
          {sugg.actions.map((a) => (
            <div className="suggest" key={`a-${a.id}`}>
              <span>
                Found in the repository: <span className="mono">{commandText(a.command, pm)}</span>
              </span>
              <button className="btn small" onClick={() => addAction(a)}>
                Add as an action
              </button>
            </div>
          ))}
          <p className="note">Each worktree shows these as buttons. Agents run them too and get the result back.</p>

          {project.history.length > 0 ? (
            <>
              <h2 className="section-title">Changes</h2>
              <div className="history">
                {project.history.slice(0, 6).map((c) => (
                  <div key={c.id}>
                    <strong>{c.who === "you" ? "You" : c.who}</strong> {c.summary} <span className="faint">· {ago(c.at)}</span>
                  </div>
                ))}
              </div>
            </>
          ) : null}
        </div>

        {step ? (
          <StepInspector
            key={`s-${sel?.id}`}
            project={project}
            recipe={draft}
            step={step}
            folders={folders}
            pm={pm}
            onChange={(next) => save(replaceStep(draft, step.id, next), { kind: "step", id: next.id })}
            onRemove={() => save(removeStep(draft, step.id), draft.steps[0] && draft.steps[0].id !== step.id ? { kind: "step", id: draft.steps[0].id } : null)}
          />
        ) : action ? (
          <ActionInspector
            key={`a-${sel?.id}`}
            recipe={draft}
            action={action}
            folders={folders}
            pm={pm}
            onChange={(next) => save(replaceAction(draft, action.id, next), { kind: "action", id: next.id })}
            onRemove={() => save({ ...draft, actions: (draft.actions ?? []).filter((a) => a.id !== action.id) }, null)}
          />
        ) : (
          <div className="inspector">
            <p className="muted">Pick a step to change how it runs.</p>
          </div>
        )}
      </div>
    </>
  );
}

function readyText(r: Ready): string {
  switch (r.type) {
    case "address":
      return r.path ? `Ready when ${r.path} answers` : "Ready when its address answers";
    case "port":
      return "Ready when its port opens";
    case "output":
      return `Ready when its output says “${r.contains}”`;
    case "finished":
      return "Ready when it finishes";
  }
}

function CommandField({
  command,
  folder,
  folders,
  pm,
  onChange,
}: {
  command: Command;
  folder: string;
  folders: FolderView[];
  pm: string;
  onChange: (c: Command) => void;
}) {
  const scripts = folders.find((f) => f.folder === folder)?.scripts ?? {};
  const names = Object.keys(scripts);
  const [other, setOther] = useState(command.type === "exec" || (command.type === "script" && names.length > 0 && !names.includes(command.name)));
  const isScript = (n: string) => command.type === "script" && command.name === n && !other;
  return (
    <Field
      label="Command"
      help={
        other ? (
          <>
            Any program, with no shell. <span className="mono">$PORT</span> becomes the port Portplane picked.
          </>
        ) : command.type === "script" && scripts[command.name] ? (
          <span className="mono">
            {pm} run {command.name} → {scripts[command.name]}
          </span>
        ) : undefined
      }
    >
      <div className="chips">
        {names.map((n) => (
          <button key={n} type="button" className="chip" aria-pressed={isScript(n)} title={scripts[n]} onClick={() => (setOther(false), onChange({ type: "script", name: n }))}>
            {n}
          </button>
        ))}
        <button type="button" className="chip" aria-pressed={other} onClick={() => setOther(true)}>
          Other…
        </button>
      </div>
      {other ? (
        <LazyInput
          className="input mono"
          aria-label="Command"
          placeholder="php -S 127.0.0.1:$PORT"
          value={command.type === "exec" ? commandText(command) : command.type === "script" ? `${pm} run ${command.name}` : ""}
          onCommit={(v) => {
            const argv = splitArgs(v);
            const m = /^(pnpm|npm|yarn|bun) run (\S+)$/.exec(v.trim());
            onChange(m ? { type: "script", name: m[2] } : { type: "exec", argv });
          }}
        />
      ) : null}
    </Field>
  );
}

function FolderField({ value, folders, onChange }: { value: string; folders: FolderView[]; onChange: (f: string) => void }) {
  const list = folders.map((f) => f.folder);
  if (!list.includes(value)) list.push(value);
  return (
    <Field label="Folder" htmlFor="folder">
      <select id="folder" className="input" value={value} onChange={(e) => onChange(e.target.value)}>
        {list.map((f) => (
          <option key={f} value={f}>
            {f === "." ? "The repository’s root" : f}
          </option>
        ))}
      </select>
    </Field>
  );
}

function StepInspector({
  project,
  recipe,
  step,
  folders,
  pm,
  onChange,
  onRemove,
}: {
  project: ProjectView;
  recipe: Recipe;
  step: Step;
  folders: FolderView[];
  pm: string;
  onChange: (s: Step) => void;
  onRemove: () => void;
}) {
  const set = (patch: Partial<Step>) => onChange({ ...step, ...patch });
  const others = recipe.steps.filter((s) => s.id !== step.id);
  const needs = step.needs ?? [];
  const fixed = step.port && step.port !== "auto" ? step.port.fixed : null;
  const host = step.main ? `${project.label}.localhost` : `${step.id}.${project.label}.localhost`;
  const envText = Object.entries(step.env ?? {})
    .map(([k, v]) => (v === null ? k : `${k}=${v}`))
    .join("\n");

  return (
    <aside className="inspector" aria-label={`Step ${step.id}`}>
      <Field label="Name" htmlFor="step-name" help="Part of its address.">
        <LazyInput id="step-name" className="input" value={step.id} onCommit={(v) => v.trim() && set({ id: label(v) })} />
      </Field>
      <FolderField value={step.folder ?? "."} folders={folders} onChange={(folder) => set({ folder })} />
      <CommandField command={step.command} folder={step.folder ?? "."} folders={folders} pm={pm} onChange={(command) => set({ command })} />
      <Field label="Runs">
        <Segmented
          label="Runs"
          value={step.kind}
          options={[
            ["service", "Keeps running"],
            ["once", "Once, before the rest"],
          ]}
          onChange={(kind) =>
            set(kind === "once" ? { kind, ready: { type: "finished" }, main: false, port: undefined } : { kind, ready: { type: "address" }, when: undefined })
          }
        />
      </Field>
      <Field label="Ready">
        <Segmented
          label="Ready"
          value={step.ready.type}
          options={
            step.kind === "once"
              ? [
                  ["finished", "When it finishes"],
                  ["output", "Output says…"],
                ]
              : [
                  ["address", "Address answers"],
                  ["port", "Port opens"],
                  ["output", "Output says…"],
                ]
          }
          onChange={(t) => set({ ready: t === "output" ? { type: "output", contains: "ready" } : ({ type: t } as Ready) })}
        />
        {step.ready.type === "address" ? (
          <LazyInput className="input mono" aria-label="Path to ask" placeholder="/ (any answer counts)" value={step.ready.path ?? ""} onCommit={(v) => set({ ready: { type: "address", path: v.trim() || undefined } })} />
        ) : null}
        {step.ready.type === "output" ? (
          <LazyInput className="input mono" aria-label="Text to wait for" value={step.ready.contains} onCommit={(v) => set({ ready: { type: "output", contains: v } })} />
        ) : null}
      </Field>
      {step.kind === "once" ? (
        <Field label="Runs again" help={step.when?.type === "files_changed" ? "Separate files with commas." : undefined}>
          <Segmented
            label="Runs again"
            value={step.when?.type ?? "every_start"}
            options={[
              ["every_start", "Every start"],
              ["files_changed", "When files change"],
            ]}
            onChange={(t) => set({ when: t === "every_start" ? undefined : { type: "files_changed", files: [`${pm === "npm" ? "package-lock.json" : pm === "yarn" ? "yarn.lock" : pm === "bun" ? "bun.lock" : "pnpm-lock.yaml"}`] } })}
          />
          {step.when?.type === "files_changed" ? (
            <LazyInput className="input mono" aria-label="Files" value={step.when.files.join(", ")} onCommit={(v) => set({ when: { type: "files_changed", files: v.split(",").map((x) => x.trim()).filter(Boolean) } })} />
          ) : null}
        </Field>
      ) : null}
      <Field label="Waits for">
        <div className="chips">
          {others.length === 0 ? <span className="faint small">Nothing else in the recipe yet</span> : null}
          {others.map((o) => {
            const on = needs.includes(o.id);
            const loop = !on && wouldCycle(recipe, step.id, o.id);
            return (
              <button
                key={o.id}
                type="button"
                className="chip"
                aria-pressed={on}
                disabled={loop}
                title={loop ? `${o.id} already waits for ${step.id}` : undefined}
                onClick={() => set({ needs: on ? needs.filter((n) => n !== o.id) : [...needs, o.id] })}
              >
                {o.id}
              </button>
            );
          })}
        </div>
      </Field>
      {step.kind === "service" ? (
        <Field
          label="Address"
          help={
            <>
              In each worktree it gets its own, and other steps get it as <span className="mono">{step.id.toUpperCase().replace(/-/g, "_")}_URL</span> and{" "}
              <span className="mono">{step.id.toUpperCase().replace(/-/g, "_")}_PORT</span>.
            </>
          }
        >
          <span className="mono">{host}</span>
          <label className="check">
            <input type="checkbox" checked={!!step.main} onChange={(e) => set({ main: e.target.checked })} /> The worktree’s main address
          </label>
          <label className="check">
            <input type="checkbox" checked={fixed !== null} onChange={(e) => set({ port: e.target.checked ? { fixed: 5432 } : undefined })} /> Always the same port
          </label>
          {fixed !== null ? (
            <LazyInput className="input mono" aria-label="Port" inputMode="numeric" value={String(fixed)} onCommit={(v) => Number(v) > 0 && Number(v) < 65536 && set({ port: { fixed: Number(v) } })} />
          ) : null}
        </Field>
      ) : null}
      <details>
        <summary className="muted small">Environment</summary>
        <div className="field" style={{ marginTop: 8 }}>
          <textarea
            className="input mono"
            rows={4}
            aria-label="Environment variables"
            defaultValue={envText}
            placeholder={"FEATURE_FLAG=on\nNODE_OPTIONS"}
            onBlur={(e) => {
              const env: Record<string, string | null> = {};
              for (const line of e.target.value.split("\n")) {
                const t = line.trim();
                if (!t) continue;
                const i = t.indexOf("=");
                if (i === -1) env[t] = null;
                else env[t.slice(0, i).trim()] = t.slice(i + 1);
              }
              set({ env: Object.keys(env).length ? env : undefined });
            }}
          />
          <span className="help">One per line. A name alone removes that variable.</span>
        </div>
      </details>
      <button className="btn ghost small danger" style={{ justifySelf: "start" }} onClick={onRemove}>
        Remove {step.id}
      </button>
    </aside>
  );
}

function ActionInspector({
  recipe,
  action,
  folders,
  pm,
  onChange,
  onRemove,
}: {
  recipe: Recipe;
  action: Action;
  folders: FolderView[];
  pm: string;
  onChange: (a: Action) => void;
  onRemove: () => void;
}) {
  const set = (patch: Partial<Action>) => onChange({ ...action, ...patch });
  const needs = action.needs ?? [];
  const services = recipe.steps.filter((s) => s.kind === "service");
  return (
    <aside className="inspector" aria-label={`Action ${action.id}`}>
      <Field label="Name" htmlFor="action-name">
        <LazyInput id="action-name" className="input" value={action.id} onCommit={(v) => v.trim() && set({ id: label(v) })} />
      </Field>
      <FolderField value={action.folder ?? "."} folders={folders} onChange={(folder) => set({ folder })} />
      <CommandField command={action.command} folder={action.folder ?? "."} folders={folders} pm={pm} onChange={(command) => set({ command })} />
      <Field label="Starts first" help="For end-to-end tests: the services start, and the test gets their addresses.">
        <div className="chips">
          {services.length === 0 ? <span className="faint small">No services in the recipe</span> : null}
          {services.map((s) => {
            const on = needs.includes(s.id);
            return (
              <button key={s.id} type="button" className="chip" aria-pressed={on} onClick={() => set({ needs: on ? needs.filter((n) => n !== s.id) : [...needs, s.id] })}>
                {s.id}
              </button>
            );
          })}
        </div>
      </Field>
      <button className="btn ghost small danger" style={{ justifySelf: "start" }} onClick={onRemove}>
        Remove {action.id}
      </button>
    </aside>
  );
}
