import { useLayoutEffect, useRef, useState } from "react";
import type { InstanceView, Recipe, StepId } from "../api/types";
import { stateWord, tone } from "../lib/format";
import { columns, commandText, mainStep } from "../lib/recipe";
import { Dot } from "./ui";

const SIZES = {
  big: { w: 232, h: 96, gx: 60, gy: 16, least: 164 },
  small: { w: 158, h: 48, gx: 34, gy: 10, least: 118 },
};

/** How a project starts, drawn once: steps in columns, joined to what they
 *  wait for. The recipe page edits this drawing; a branch's page shows the
 *  same one with what each step is doing. */
export function Flow({
  recipe,
  size,
  instances,
  selected,
  onSelect,
  onAdd,
  pm = "npm",
  label,
}: {
  recipe: Recipe;
  size: "big" | "small";
  instances?: Record<StepId, InstanceView>;
  selected?: StepId;
  onSelect?: (id: StepId) => void;
  onAdd?: () => void;
  pm?: string;
  label: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [room, setRoom] = useState(Infinity);
  useLayoutEffect(() => {
    const el = ref.current!;
    const see = () => setRoom(el.clientWidth - 6);
    see();
    const o = new ResizeObserver(see);
    o.observe(el);
    return () => o.disconnect();
  }, []);

  const cols = columns(recipe);
  const gaps = Math.max(0, cols.length - 1) + (onAdd ? 0.5 : 0);
  const add = onAdd ? 108 : 0;
  const s = { ...SIZES[size] };
  const wide = (gx: number) => cols.length * s.w + gaps * gx + add;
  // Wider steps for long names, as far as there is room.
  const longest = Math.max(0, ...recipe.steps.map((x) => x.id.length)) * 8.4 + 46;
  const spare = Number.isFinite(room) ? (room - wide(s.gx)) / Math.max(1, cols.length) : 0;
  s.w += Math.floor(Math.max(0, Math.min(longest - s.w, spare)));
  // Short of room: closer steps, then narrower ones, then it scrolls.
  if (wide(s.gx) > room) s.gx = 32;
  if (wide(s.gx) > room) s.w = Math.max(s.least, Math.floor((room - gaps * s.gx - add) / Math.max(1, cols.length)));
  const rows = Math.max(1, ...cols.map((c) => c.length));
  const height = rows * s.h + (rows - 1) * s.gy;
  const at = new Map<StepId, { x: number; y: number }>();
  cols.forEach((col, i) => {
    const top = (height - (col.length * s.h + (col.length - 1) * s.gy)) / 2;
    col.forEach((id, j) => at.set(id, { x: i * (s.w + s.gx), y: top + j * (s.h + s.gy) }));
  });
  const width = wide(s.gx);
  const main = mainStep(recipe)?.id;

  return (
    <div ref={ref} className={`flow ${size}`} role="group" aria-label={label}>
      <div className="flow-canvas" style={{ width, height }}>
        <svg width={width} height={height} aria-hidden="true">
          {recipe.steps.flatMap((step) =>
            (step.needs ?? []).map((need) => {
              const a = at.get(need);
              const b = at.get(step.id);
              if (!a || !b) return null;
              const [x1, y1, x2, y2] = [a.x + s.w, a.y + s.h / 2, b.x, b.y + s.h / 2];
              const c = Math.max(16, (x2 - x1) / 2);
              const lit = instances ? ["ready", "done"].includes(instances[need]?.state ?? "off") : false;
              return <path key={`${need}-${step.id}`} className={lit ? "lit" : undefined} d={`M${x1} ${y1}C${x1 + c} ${y1} ${x2 - c} ${y2} ${x2} ${y2}`} />;
            }),
          )}
        </svg>
        {recipe.steps.map((step) => {
          const p = at.get(step.id);
          if (!p) return null;
          const i = instances?.[step.id];
          const on = i && i.state !== "off";
          const does = step.kind === "once" ? "Runs first" : step.id === main ? "The address opens it" : "Keeps running";
          const says = i ? stateWord(i) || (i.state === "ready" ? (i.port ? `port ${i.port}` : "ready") : i.state === "done" ? "done" : "off") : does;
          return (
            <button key={step.id} type="button" className={`node${on ? ` ${tone(i)}` : ""}`} style={{ left: p.x, top: p.y, width: s.w, height: s.h }} aria-pressed={onSelect ? selected === step.id : undefined} onClick={() => onSelect?.(step.id)}>
              <span className="node-name">
                {i ? <Dot tone={tone(i)} /> : null}
                <span className="cut" title={step.id}>
                  {step.id}
                </span>
              </span>
              {size === "big" ? (
                <>
                  <code title={commandText(step.command, pm)}>{commandText(step.command, pm)}</code>
                  <span className="node-says">{on ? says : does}</span>
                </>
              ) : (
                <span className="node-says" title={says}>
                  {says}
                </span>
              )}
            </button>
          );
        })}
        {onAdd ? (
          <button type="button" className="node add" style={{ left: width - 108, top: (height - 44) / 2, width: 108, height: 44 }} onClick={onAdd}>
            Add a step
          </button>
        ) : null}
      </div>
    </div>
  );
}
