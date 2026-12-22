import { useEffect, useRef, useState } from "react";
import { api } from "../api/client";
import { Icon } from "../components/Icon";
import { copy } from "../components/ui";
import { ansi } from "../lib/format";

export interface OutputTarget {
  project: string;
  worktree: string;
  title: string;
  step?: string;
  action?: string;
}

const MAX = 400_000;

/** One step's or action's output, live, in a panel that stays closed until asked for. */
export function OutputDrawer({ target, onClose }: { target: OutputTarget; onClose: () => void }) {
  const [text, setText] = useState("");
  const pre = useRef<HTMLPreElement>(null);
  const stick = useRef(true);

  useEffect(() => {
    setText("");
    const q = target.step ? { step: target.step } : { action: target.action };
    const es = new EventSource(api.logStreamUrl(target.project, target.worktree, q));
    es.addEventListener("output", (e) => {
      const chunk = JSON.parse((e as MessageEvent).data as string) as string;
      setText((t) => {
        if (chunk.startsWith("\u001bc")) return chunk.slice(2);
        const next = t + chunk;
        return next.length > MAX ? next.slice(next.length - MAX) : next;
      });
    });
    return () => es.close();
  }, [target.project, target.worktree, target.step, target.action]);

  useEffect(() => {
    if (stick.current && pre.current) pre.current.scrollTop = pre.current.scrollHeight;
  }, [text]);

  const close = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    close.current?.focus();
    return () => before?.focus();
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, [onClose]);

  return (
    <>
      <div className="drawer-backdrop" onClick={onClose} />
      <section className="drawer" role="dialog" aria-label={`Output of ${target.title}`} aria-modal="true">
        <div className="drawer-head">
          <h2>{target.title}</h2>
          <span className="grow" />
          <button className="btn small" onClick={() => copy(ansi(text).map((s) => s.text).join(""), "Output copied")}>
            <Icon name="copy" size={14} /> Copy
          </button>
          <button className="btn quiet icon" ref={close} aria-label="Close" onClick={onClose}>
            <Icon name="close" />
          </button>
        </div>
        <pre
          className="terminal"
          ref={pre}
          tabIndex={0}
          onScroll={(e) => {
            const el = e.currentTarget;
            stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
          }}
        >
          {text ? ansi(text).map((s, i) => (s.classes.length ? <span key={i} className={s.classes.join(" ")}>{s.text}</span> : s.text)) : <span className="faint">No output yet.</span>}
        </pre>
      </section>
    </>
  );
}
