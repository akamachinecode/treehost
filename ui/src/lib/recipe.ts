// Recipe helpers for the editor, so the drawing follows every click at once.
// The service checks again when it saves (crates/core).

import type { Action, Command, Recipe, Step, StepId } from "../api/types";

/** The start order: columns of steps, as crates/core/src/order.rs draws it. */
export function columns(recipe: Recipe): StepId[][] {
  const ids = recipe.steps.map((s) => s.id);
  const known = new Set(ids);
  const level = new Map<StepId, number>();
  for (let pass = 0; pass <= ids.length; pass++) {
    for (const s of recipe.steps) {
      const needs = (s.needs ?? []).filter((n) => known.has(n) && n !== s.id);
      const l = needs.length ? Math.max(...needs.map((n) => (level.get(n) ?? 0) + 1)) : 0;
      level.set(s.id, Math.min(l, ids.length));
    }
  }
  const depth = ids.length ? Math.max(...ids.map((id) => level.get(id) ?? 0)) + 1 : 0;
  const cols: StepId[][] = Array.from({ length: depth }, () => []);
  for (const id of ids) cols[level.get(id) ?? 0].push(id);
  return cols.filter((c) => c.length > 0);
}

/** `targets` and everything they need. */
export function withNeeds(recipe: Recipe, targets: StepId[]): Set<StepId> {
  const seen = new Set<StepId>();
  const todo = [...targets];
  while (todo.length) {
    const id = todo.pop()!;
    if (seen.has(id)) continue;
    seen.add(id);
    const s = recipe.steps.find((x) => x.id === id);
    if (s) todo.push(...(s.needs ?? []));
  }
  return seen;
}

/** Whether making `step` wait for `need` would make a loop. */
export function wouldCycle(recipe: Recipe, step: StepId, need: StepId): boolean {
  return step === need || withNeeds(recipe, [need]).has(step);
}

/** A loop, if the recipe has one. */
export function hasLoop(recipe: Recipe): boolean {
  return recipe.steps.some((s) => (s.needs ?? []).some((n) => n !== s.id && withNeeds(recipe, [n]).has(s.id)));
}

/** The step whose address is the worktree's own. */
export function mainStep(recipe: Recipe): Step | undefined {
  return recipe.steps.find((s) => s.main) ?? recipe.steps.find((s) => s.kind === "service");
}

/** A name that can be part of an address. */
export function label(raw: string): string {
  const s = raw
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 63)
    .replace(/-+$/g, "");
  return s || "step";
}

/** A name not used yet by a step or action: `web`, `web-2`… */
export function freeName(recipe: Recipe, wanted: string): string {
  const taken = new Set([...recipe.steps.map((s) => s.id), ...(recipe.actions ?? []).map((a) => a.id)]);
  const base = label(wanted);
  if (!taken.has(base)) return base;
  for (let i = 2; ; i++) if (!taken.has(`${base}-${i}`)) return `${base}-${i}`;
}

/** Renames a step or action everywhere it is mentioned. */
export function rename(recipe: Recipe, from: StepId, to: StepId): Recipe {
  const fix = (needs?: StepId[]) => needs?.map((n) => (n === from ? to : n));
  return {
    steps: recipe.steps.map((s) => ({ ...s, id: s.id === from ? to : s.id, needs: fix(s.needs) })),
    actions: (recipe.actions ?? []).map((a) => ({ ...a, id: a.id === from ? to : a.id, needs: fix(a.needs) })),
  };
}

/** Removes a step and every mention of it. */
export function removeStep(recipe: Recipe, id: StepId): Recipe {
  const drop = (needs?: StepId[]) => needs?.filter((n) => n !== id);
  return {
    steps: recipe.steps.filter((s) => s.id !== id).map((s) => ({ ...s, needs: drop(s.needs) })),
    actions: (recipe.actions ?? []).map((a) => ({ ...a, needs: drop(a.needs) })),
  };
}

export function replaceStep(recipe: Recipe, id: StepId, next: Step): Recipe {
  const renamed = next.id !== id ? rename(recipe, id, next.id) : recipe;
  return { ...renamed, steps: renamed.steps.map((s) => (s.id === next.id ? next : s)) };
}

export function replaceAction(recipe: Recipe, id: StepId, next: Action): Recipe {
  const renamed = next.id !== id ? rename(recipe, id, next.id) : recipe;
  return { ...renamed, actions: (renamed.actions ?? []).map((a) => (a.id === next.id ? next : a)) };
}

/** How a command reads: `pnpm run dev`, or the program and its arguments. */
export function commandText(c: Command, pm = "pnpm"): string {
  if (c.type === "script") return `${pm} run ${c.name}`;
  return c.argv.map((a) => (/[\s"']/.test(a) ? JSON.stringify(a) : a)).join(" ");
}

/** Splits a typed command into arguments, with quotes, without a shell. */
export function splitArgs(text: string): string[] {
  const out: string[] = [];
  let cur = "";
  let quote: string | null = null;
  let has = false;
  for (const ch of text) {
    if (quote) {
      if (ch === quote) quote = null;
      else cur += ch;
    } else if (ch === '"' || ch === "'") {
      quote = ch;
      has = true;
    } else if (/\s/.test(ch)) {
      if (cur || has) out.push(cur);
      cur = "";
      has = false;
    } else {
      cur += ch;
    }
  }
  if (cur || has) out.push(cur);
  return out;
}

/** Steps and actions the repository suggests that the recipe does not have yet. */
/** The scripts worth offering first, and the one in use. */
export function shortlist(names: string[], current: string | undefined, does: "service" | "once" | "action"): string[] {
  const LIKELY = { service: /^(dev|start|serve|develop|watch|preview)/, once: /^(build|setup|prepare|generate|codegen|db|migrate|bootstrap)/, action: /^(test|e2e|lint|check|typecheck|type-check|build|format)/ };
  if (names.length <= 8) return names;
  const likely = names.filter((n) => LIKELY[does].test(n)).sort((a, b) => a.length - b.length);
  const out = [...new Set([...(current && names.includes(current) ? [current] : []), ...likely])].slice(0, 6);
  return names.filter((n) => out.includes(n));
}

export function suggestions(recipe: Recipe, proposal: Recipe): { steps: Step[]; actions: Action[] } {
  const sameStep = (a: Step, b: Step) =>
    (a.folder ?? ".") === (b.folder ?? ".") && JSON.stringify(a.command) === JSON.stringify(b.command);
  // "api" started from the root is the app in apps/api: not another one.
  const named = (p: Step) => {
    const name = (p.folder ?? ".").split("/").pop();
    return recipe.steps.some((s) => s.id === name);
  };
  const steps = proposal.steps.filter((p) => !named(p) && !recipe.steps.some((s) => sameStep(s, p)));
  const actions = (proposal.actions ?? []).filter(
    (p) => !(recipe.actions ?? []).some((a) => JSON.stringify(a.command) === JSON.stringify(p.command) && (a.folder ?? ".") === (p.folder ?? ".")),
  );
  return { steps, actions };
}
