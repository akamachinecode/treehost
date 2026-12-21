import { useEffect, useRef, useState } from "react";
import { api } from "../api/client";
import type { Action, Command, FolderView, ProblemView, ProjectView, Ready, Recipe, Step, StepId } from "../api/types";
import { Icon } from "../components/Icon";
import { Flow } from "../components/Flow";
import { attempt, Field, LazyInput, Segmented, toast } from "../components/ui";
import { count } from "../lib/desk";
import { ago } from "../lib/format";
import { commandText, freeName, label, removeStep, replaceAction, replaceStep, shortlist, splitArgs, suggestions, wouldCycle } from "../lib/recipe";

type Selection = { kind: "step" | "action"; id: StepId } | null;

/** How a project starts, set with clicks on its drawing (ADR-0001, ADR-0004).
 *  Every change saves at once and can be undone; the service refuses a recipe
 *  with problems and the page says why. Trying it lights the same drawing. */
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

  const step = sel?.kind === "step" ? draft.steps.find((s) => s.id === sel.id) : undefined;
  const action = sel?.kind === "action" ? (draft.actions ?? []).find((a) => a.id === sel.id) : undefined;
  const sugg = proposal ? suggestions(draft, proposal) : { steps: [], actions: [] };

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

  const main = project.worktrees.find((w) => w.main);
  const running = main !== undefined && main.summary !== "off";

  return (
    <div className="recipe">
      <div className="recipe-bar">
        <p>
          Every branch of {project.label} starts like this. Changes save as you make them.
        </p>
        <span className="grow" />
        <button className="btn" disabled={project.history.length === 0} onClick={() => void attempt(() => api.undo(project.id))}>
          <Icon name="undo" size={14} /> Undo
        </button>
        {main && draft.steps.length > 0 ? (
          running ? (
            <button className="btn" onClick={() => void attempt(() => api.stop(project.id, main.key))}>
              Stop
            </button>
          ) : (
            <button className="btn primary" title="Starts the main checkout, here on the drawing" onClick={() => void attempt(() => api.start(project.id, main.key, undefined, true))}>
              Try it
            </button>
          )
        ) : null}
      </div>

      {dekit && JSON.stringify(dekit.recipe.steps) !== JSON.stringify(draft.steps) ? (
        <div className="found">
          <span>
            Your <code>{dekit.file}</code> already runs {count(dekit.recipe.steps.length, "task")} of this project.
          </span>
          <button className="btn small" onClick={() => save({ steps: dekit.recipe.steps, actions: draft.actions }, dekit.recipe.steps[0] ? { kind: "step", id: dekit.recipe.steps[0].id } : null)}>
            Use them here
          </button>
        </div>
      ) : null}

      {problems.map((p) => (
        <p className="banner bad" role="alert" key={p.code + p.message}>
          <Icon name="warn" /> Not saved: {p.message}
        </p>
      ))}

      <div className="recipe-grid">
        <div>
          {draft.steps.length > 0 ? (
            <Flow recipe={draft} size="big" pm={pm} label="Start order" instances={running ? main?.instances : undefined} selected={sel?.kind === "step" ? sel.id : undefined} onSelect={(id) => setSel({ kind: "step", id })} onAdd={() => addStep("service")} />
          ) : (
            <div className="recipe-empty">
              <h2>What should start?</h2>
              <p className="muted">Add the app this project runs. If it needs others, such as an API or a database, add them too and say what waits for what.</p>
              <button className="btn primary" onClick={() => addStep("service")}>
                Add a step
              </button>
            </div>
          )}

          {sugg.steps.map((s) => (
            <div className="found" key={`s-${s.id}-${s.folder}`}>
              <span>
                {s.folder && s.folder !== "." ? <code>{s.folder}</code> : "This repository"} also has <code>{commandText(s.command, pm)}</code>
              </span>
              <button className="btn small" onClick={() => addStep(s.kind, s)}>
                Add it
              </button>
            </div>
          ))}

          <h2>Checks</h2>
          <p className="muted">Tests, builds and other commands to run on a branch, by you or by an agent.</p>
          <div className="chips">
            {(draft.actions ?? []).map((a) => (
              <button key={a.id} type="button" className="chip" aria-pressed={sel?.kind === "action" && sel.id === a.id} title={commandText(a.command, pm)} onClick={() => setSel({ kind: "action", id: a.id })}>
                {a.id}
              </button>
            ))}
            {sugg.actions.map((a) => (
              <button key={`a-${a.id}`} type="button" className="chip add" title={`Found in the repository: ${commandText(a.command, pm)}`} onClick={() => addAction(a)}>
                <Icon name="plus" size={13} /> {a.id}
              </button>
            ))}
            <button type="button" className="chip add" onClick={() => addAction()}>
              <Icon name="plus" size={13} /> Another
            </button>
          </div>

          <Pages project={project} />

          {project.history.length > 0 ? (
            <details className="history">
              <summary>
                Last change {ago(project.history[0].at)}, by {project.history[0].who === "you" ? "you" : project.history[0].who}
              </summary>
              <ul>
                {project.history.slice(0, 10).map((c) => (
                  <li key={c.id}>
                    {c.who === "you" ? "You" : c.who}: {c.summary}, {ago(c.at)}
                  </li>
                ))}
              </ul>
            </details>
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
            onRemove={() => {
              const rest = draft.steps.filter((s) => s.id !== step.id);
              save(removeStep(draft, step.id), rest[0] ? { kind: "step", id: rest[0].id } : null);
            }}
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
        ) : null}
      </div>
    </div>
  );
}

/** The pages Treehost takes pictures of, to see and compare more than the first. */
function Pages({ project }: { project: ProjectView }) {
  const [text, setText] = useState("");
  const save = (pages: string[]) => attempt(() => api.setPages(project.id, pages));
  return (
    <>
      <h2>Pictures</h2>
      <p className="muted">Each branch shows how these pages look, on a desktop and on a phone, and where they differ from main.</p>
      <form
        className="chips"
        onSubmit={(e) => {
          e.preventDefault();
          if (!text.trim()) return;
          void save([...project.pages, text]).then(() => setText(""));
        }}
      >
        {project.pages.map((p) => (
          <span key={p} className="chip fixed">
            {p === "/" ? "First page" : <code>{p}</code>}
            {project.pages.length > 1 ? (
              <button type="button" aria-label={`Stop taking pictures of ${p}`} onClick={() => void save(project.pages.filter((x) => x !== p))}>
                <Icon name="close" size={12} />
              </button>
            ) : null}
          </span>
        ))}
        <input className="input mono" aria-label="Add a page" placeholder="/pricing" value={text} onChange={(e) => setText(e.target.value)} />
        <button className="btn" type="submit" disabled={!text.trim()}>
          Add page
        </button>
      </form>
    </>
  );
}

function readyText(r: Ready): string {
  switch (r.type) {
    case "address":
      return r.path ? `Ready when ${r.path} answers` : "Ready when it answers";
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
  does,
  onChange,
}: {
  command: Command;
  folder: string;
  folders: FolderView[];
  pm: string;
  does: "service" | "once" | "action";
  onChange: (c: Command) => void;
}) {
  const scripts = folders.find((f) => f.folder === folder)?.scripts ?? {};
  const names = Object.keys(scripts);
  const [other, setOther] = useState(command.type === "exec" || (command.type === "script" && names.length > 0 && !names.includes(command.name)));
  const [all, setAll] = useState(false);
  const shown = all ? names : shortlist(names, command.type === "script" ? command.name : undefined, does);
  const isScript = (n: string) => command.type === "script" && command.name === n && !other;
  return (
    <Field
      label="Command"
      help={
        other ? (
          <>
            Any program, without a shell. <code>$PORT</code> becomes the port Treehost picked.
          </>
        ) : command.type === "script" && scripts[command.name] ? (
          <code>{scripts[command.name]}</code>
        ) : undefined
      }
    >
      <div className="chips">
        {shown.map((n) => (
          <button key={n} type="button" className="chip" aria-pressed={isScript(n)} title={scripts[n]} onClick={() => (setOther(false), onChange({ type: "script", name: n }))}>
            {n}
          </button>
        ))}
        {shown.length < names.length ? (
          <button type="button" className="chip add" onClick={() => setAll(true)}>
            All {names.length} scripts
          </button>
        ) : null}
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
  const envName = step.id.toUpperCase().replace(/-/g, "_");
  const variables = Object.keys(step.env ?? {}).length;
  const envText = Object.entries(step.env ?? {})
    .map(([k, v]) => (v === null ? k : `${k}=${v}`))
    .join("\n");

  return (
    <aside className="panel" aria-label={`Step ${step.id}`}>
      <Field label="Name" htmlFor="step-name">
        <LazyInput id="step-name" className="input" value={step.id} onCommit={(v) => v.trim() && set({ id: label(v) })} />
      </Field>
      <CommandField does={step.kind} command={step.command} folder={step.folder ?? "."} folders={folders} pm={pm} onChange={(command) => set({ command })} />
      <FolderField value={step.folder ?? "."} folders={folders} onChange={(folder) => set({ folder })} />
      {others.length > 0 ? (
        <Field label="Waits for">
          <div className="chips">
            {others.map((o) => {
              const on = needs.includes(o.id);
              const loop = !on && wouldCycle(recipe, step.id, o.id);
              return (
                <button key={o.id} type="button" className="chip" aria-pressed={on} disabled={loop} title={loop ? `${o.id} already waits for ${step.id}` : undefined} onClick={() => set({ needs: on ? needs.filter((n) => n !== o.id) : [...needs, o.id] })}>
                  {o.id}
                </button>
              );
            })}
          </div>
        </Field>
      ) : null}
      <Field label="Runs">
        <Segmented
          label="Runs"
          value={step.kind}
          options={[
            ["service", "All the time"],
            ["once", "Once, first"],
          ]}
          onChange={(kind) => set(kind === "once" ? { kind, ready: { type: "finished" }, main: false, port: undefined } : { kind, ready: { type: "address" }, when: undefined })}
        />
      </Field>

      <details>
        <summary>{readyText(step.ready)}</summary>
        <Segmented
          label="Ready"
          value={step.ready.type}
          options={
            step.kind === "once"
              ? [
                  ["finished", "Finishes"],
                  ["output", "Says…"],
                ]
              : [
                  ["address", "Answers"],
                  ["port", "Opens its port"],
                  ["output", "Says…"],
                ]
          }
          onChange={(t) => set({ ready: t === "output" ? { type: "output", contains: "ready" } : ({ type: t } as Ready) })}
        />
        {step.ready.type === "address" ? <LazyInput className="input mono" aria-label="Path to ask" placeholder="/ (any answer counts)" value={step.ready.path ?? ""} onCommit={(v) => set({ ready: { type: "address", path: v.trim() || undefined } })} /> : null}
        {step.ready.type === "output" ? <LazyInput className="input mono" aria-label="Text to wait for" value={step.ready.contains} onCommit={(v) => set({ ready: { type: "output", contains: v } })} /> : null}
      </details>

      {step.kind === "once" ? (
        <details>
          <summary>{step.when?.type === "files_changed" ? `Runs again when ${step.when.files.join(", ")} changes` : "Runs again on every start"}</summary>
          <Segmented
            label="Runs again"
            value={step.when?.type ?? "every_start"}
            options={[
              ["every_start", "Every start"],
              ["files_changed", "When files change"],
            ]}
            onChange={(t) => set({ when: t === "every_start" ? undefined : { type: "files_changed", files: [pm === "npm" ? "package-lock.json" : pm === "yarn" ? "yarn.lock" : pm === "bun" ? "bun.lock" : "pnpm-lock.yaml"] } })}
          />
          {step.when?.type === "files_changed" ? (
            <LazyInput className="input mono" aria-label="Files, separated by commas" value={step.when.files.join(", ")} onCommit={(v) => set({ when: { type: "files_changed", files: v.split(",").map((x) => x.trim()).filter(Boolean) } })} />
          ) : null}
        </details>
      ) : (
        <details>
          <summary>
            Its address is <code>{host}</code>
          </summary>
          <label className="check">
            <input type="checkbox" checked={!!step.main} onChange={(e) => set({ main: e.target.checked })} /> A branch’s address opens this step
          </label>
          <label className="check">
            <input type="checkbox" checked={fixed !== null} onChange={(e) => set({ port: e.target.checked ? { fixed: 5432 } : undefined })} /> Always the same port
          </label>
          {fixed !== null ? <LazyInput className="input mono" aria-label="Port" inputMode="numeric" value={String(fixed)} onCommit={(v) => Number(v) > 0 && Number(v) < 65536 && set({ port: { fixed: Number(v) } })} /> : null}
          <p className="muted">
            The other steps get it as <code>{envName}_URL</code> and <code>{envName}_PORT</code>.
          </p>
        </details>
      )}

      <details>
        <summary>{variables === 0 ? "No variables of its own" : count(variables, "variable")}</summary>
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
        <p className="muted">One per line. A name alone removes that variable.</p>
      </details>
      <button className="btn quiet danger" onClick={onRemove}>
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
    <aside className="panel" aria-label={`Check ${action.id}`}>
      <Field label="Name" htmlFor="action-name">
        <LazyInput id="action-name" className="input" value={action.id} onCommit={(v) => v.trim() && set({ id: label(v) })} />
      </Field>
      <CommandField does="action" command={action.command} folder={action.folder ?? "."} folders={folders} pm={pm} onChange={(command) => set({ command })} />
      <FolderField value={action.folder ?? "."} folders={folders} onChange={(folder) => set({ folder })} />
      <Field label="Starts first" help="For end-to-end tests: these start, and the test gets their addresses.">
        <div className="chips">
          {services.length === 0 ? <span className="faint">No services in the recipe</span> : null}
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
      <button className="btn quiet danger" onClick={onRemove}>
        Remove {action.id}
      </button>
    </aside>
  );
}
