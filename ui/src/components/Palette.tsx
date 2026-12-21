import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api/client";
import type { ProjectView, WorktreeView } from "../api/types";
import { desk, facts, hasApp, search, title, type Item } from "../lib/desk";
import { useNow } from "../lib/now";
import { openApp, shortUrl } from "../lib/open";
import { go } from "../lib/route";
import { Icon } from "./Icon";
import { cover, Thumb } from "./Thumb";
import { attempt, copy, Dot } from "./ui";

interface Verb {
  id: string;
  icon: string;
  text: string;
  run: () => void;
}

type Entry = { kind: "branch"; item: Item } | { kind: "verb"; verb: Verb };

/** Finds any branch by its words and shows its picture before opening it; also
 *  does what the open branch can do. */
export function Palette({ projects, current, proxied, onClose }: { projects: ProjectView[]; current?: { project: ProjectView; w: WorktreeView }; proxied: boolean; onClose: () => void }) {
  const [text, setText] = useState("");
  const [at, setAt] = useState(0);
  const now = useNow();
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    ref.current?.showModal();
  }, []);

  const verbs = useMemo<Verb[]>(() => {
    const out: Verb[] = [];
    if (current) {
      const { project, w } = current;
      const name = title(w);
      const on = w.summary !== "off";
      if (hasApp(project)) {
        out.push({ id: "open", icon: "external", text: `Open ${name}`, run: () => openApp(project, w, proxied) });
        if (on) out.push({ id: "stop", icon: "stop", text: `Stop ${name}`, run: () => void attempt(() => api.stop(project.id, w.key)) });
        else out.push({ id: "start", icon: "play", text: `Start ${name}`, run: () => void attempt(() => api.start(project.id, w.key)) });
      }
      for (const a of project.recipe.actions ?? []) out.push({ id: `run-${a.id}`, icon: "check", text: `Run ${a.id} in ${name}`, run: () => void attempt(() => api.run(project.id, w.key, a.id)) });
      if (w.url) out.push({ id: "copy", icon: "copy", text: `Copy the address of ${name}`, run: () => copy(w.url!, "Address copied") });
    }
    for (const p of projects) {
      out.push({ id: `p-${p.id}`, icon: "folder", text: `Go to ${p.label}`, run: () => go({ page: "project", project: p.label, tab: "branches" }) });
      out.push({ id: `r-${p.id}`, icon: "settings", text: `Change how ${p.label} starts`, run: () => go({ page: "project", project: p.label, tab: "recipe" }) });
    }
    out.push({ id: "agents", icon: "chat", text: "Go to Agents", run: () => go({ page: "agents" }) });
    out.push({ id: "settings", icon: "settings", text: "Go to Settings", run: () => go({ page: "settings" }) });
    return out;
  }, [current, projects, proxied]);

  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  const entries = useMemo<Entry[]>(() => {
    const d = desk(projects, now);
    const branches = words.length ? search(projects, text, now).slice(0, 7) : [...d.look, ...d.on, ...d.recent].slice(0, 7);
    const found = words.length ? verbs.filter((v) => words.every((x) => v.text.toLowerCase().includes(x))).slice(0, 5) : verbs.slice(0, current ? 4 : 0);
    return [...branches.map((item): Entry => ({ kind: "branch", item })), ...found.map((verb): Entry => ({ kind: "verb", verb }))];
  }, [projects, text, verbs, current, Math.floor(now / 60)]);

  const chosen = entries[Math.min(at, entries.length - 1)];
  const run = (e: Entry | undefined, open: boolean) => {
    if (!e) return;
    onClose();
    if (e.kind === "verb") return e.verb.run();
    const { project, w } = e.item;
    if (open) openApp(project, w, proxied);
    else go({ page: "branch", project: project.label, worktree: w.label });
  };
  const item = chosen?.kind === "branch" ? chosen.item : null;
  const picture = item ? cover(item.w, item.project) : undefined;
  const firstVerb = entries.findIndex((e) => e.kind === "verb");

  return (
    <dialog className="palette" ref={ref} aria-label="Find a branch" onClose={onClose} onClick={(e) => e.target === ref.current && onClose()}>
      <div className="palette-box">
        <div className="palette-find">
          <Icon name="search" />
          <input
            autoFocus
            role="combobox"
            aria-expanded="true"
            aria-controls="palette-list"
            aria-activedescendant={chosen ? `palette-${Math.min(at, entries.length - 1)}` : undefined}
            aria-label="Find a branch, a project or something to do"
            placeholder="Find a branch, a project or something to do"
            value={text}
            onChange={(e) => (setText(e.target.value), setAt(0))}
            onKeyDown={(e) => {
              const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
              if (step && entries.length) {
                e.preventDefault();
                setAt((at + step + entries.length) % entries.length);
              }
              if (e.key === "Enter") {
                e.preventDefault();
                run(chosen, e.metaKey || e.ctrlKey);
              }
            }}
          />
        </div>
        <ul id="palette-list" role="listbox" aria-label="Results">
          {entries.map((e, i) => (
            <li
              key={e.kind === "verb" ? e.verb.id : e.item.id}
              id={`palette-${i}`}
              role="option"
              aria-selected={e === chosen}
              className={`${e.kind}${i === firstVerb && i > 0 ? " first" : ""}`}
              ref={e === chosen ? (el) => el?.scrollIntoView({ block: "nearest" }) : undefined}
              onMouseMove={() => i !== at && setAt(i)}
              onClick={(ev) => run(e, ev.metaKey || ev.ctrlKey)}
            >
              {e.kind === "verb" ? (
                <>
                  <span className="palette-icon">
                    <Icon name={e.verb.icon} size={15} />
                  </span>
                  <span className="palette-name">{e.verb.text}</span>
                </>
              ) : (
                <>
                  <Thumb project={e.item.project} w={e.item.w} />
                  <span className="palette-name">{e.item.title}</span>
                  <span className="palette-where">{e.item.where}</span>
                </>
              )}
            </li>
          ))}
          {entries.length === 0 ? <li className="palette-none">Nothing matches “{text}”. Try a word of the branch, its project or its last commit.</li> : null}
        </ul>
        <div className="palette-keys" aria-hidden="true">
          <span>
            <kbd>↑</kbd> <kbd>↓</kbd> move
          </span>
          <span>
            <kbd>Enter</kbd> go
          </span>
          <span>
            <kbd>{navigator.platform.startsWith("Mac") ? "⌘" : "Ctrl"} Enter</kbd> open in the browser
          </span>
        </div>
      </div>
      {item ? (
        <aside className="palette-card" aria-hidden="true">
          {picture ? <img src={api.pictureUrl(item.project.id, item.w.key, { page: picture.page, v: picture.at })} alt="" /> : <Thumb project={item.project} w={item.w} size="large" />}
          <strong>{item.title}</strong>
          <p>
            <Dot tone={item.tone} /> {item.reason}
          </p>
          {facts(item.w) ? <p>{facts(item.w)}</p> : null}
          {item.w.url ? <code>{shortUrl(item.w.url)}</code> : null}
        </aside>
      ) : null}
    </dialog>
  );
}
