import { useEffect, useRef, useState, type ReactNode } from "react";
import type { Tone } from "../lib/format";

export function Dot({ tone, label }: { tone: Tone; label?: string }) {
  const cls = tone === "off" ? "dot" : `dot ${tone}`;
  return (
    <span className={cls} role={label ? "img" : undefined} aria-label={label} aria-hidden={label ? undefined : true} />
  );
}

export function Segmented<T extends string>({
  value,
  options,
  onChange,
  label,
}: {
  value: T;
  options: [T, string][];
  onChange: (v: T) => void;
  label: string;
}) {
  return (
    <div className="segmented" role="group" aria-label={label}>
      {options.map(([v, text]) => (
        <button key={v} type="button" aria-pressed={v === value} onClick={() => onChange(v)}>
          {text}
        </button>
      ))}
    </div>
  );
}

export function Field({ label, help, children, htmlFor }: { label: string; help?: ReactNode; children: ReactNode; htmlFor?: string }) {
  return (
    <div className="field">
      {htmlFor ? (
        <label className="label" htmlFor={htmlFor}>
          {label}
        </label>
      ) : (
        <span className="label">{label}</span>
      )}
      {children}
      {help ? <span className="help">{help}</span> : null}
    </div>
  );
}

/** A text input that reports its value when it settles, not on every key. */
export function LazyInput({
  value,
  onCommit,
  delay = 500,
  ...rest
}: { value: string; onCommit: (v: string) => void; delay?: number } & Omit<React.InputHTMLAttributes<HTMLInputElement>, "value" | "onChange">) {
  const [text, setText] = useState(value);
  const focused = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    if (!focused.current) setText(value);
  }, [value]);
  const commit = (v: string) => {
    clearTimeout(timer.current);
    if (v !== value) onCommit(v);
  };
  return (
    <input
      {...rest}
      value={text}
      onFocus={() => (focused.current = true)}
      onBlur={() => {
        focused.current = false;
        commit(text);
      }}
      onKeyDown={(e) => {
        if (e.key === "Enter") commit(text);
        rest.onKeyDown?.(e);
      }}
      onChange={(e) => {
        const v = e.target.value;
        setText(v);
        clearTimeout(timer.current);
        timer.current = setTimeout(() => commit(v), delay);
      }}
    />
  );
}

/** A small menu that opens under its button. Arrows move in it; Escape or a
 *  click outside closes it. */
export function Menu({ button, children, label, className = "btn quiet icon" }: { button: ReactNode; children: (close: () => void) => ReactNode; label: string; className?: string }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const items = () => [...(ref.current?.querySelectorAll<HTMLButtonElement>('[role^="menuitem"]:not(:disabled)') ?? [])];
  const close = (focus = false) => {
    setOpen(false);
    if (focus) ref.current?.querySelector("button")?.focus();
  };
  useEffect(() => {
    if (!open) return;
    items()[0]?.focus();
    const onDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [open]);
  const onKeyDown = (e: React.KeyboardEvent) => {
    if (!open) return;
    if (e.key === "Escape") {
      e.stopPropagation();
      close(true);
    }
    const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    e.stopPropagation();
    const all = items();
    all[(all.indexOf(document.activeElement as HTMLButtonElement) + step + all.length) % all.length]?.focus();
  };
  return (
    <div className="menu-anchor" ref={ref} onKeyDown={onKeyDown}>
      <button type="button" className={className} aria-label={label} title={label} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
        {button}
      </button>
      {open ? (
        <div className="menu" role="menu" aria-label={label}>
          {children(() => close())}
        </div>
      ) : null}
    </div>
  );
}

/** A question the user must answer: used only for what cannot be undone. */
export function Ask({ title, action, onYes, onClose, children }: { title: string; action: string; onYes: () => void; onClose: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    ref.current?.showModal();
  }, []);
  return (
    <dialog className="ask" ref={ref} aria-label={title} onClose={onClose} onClick={(e) => e.target === ref.current && onClose()}>
      <h2>{title}</h2>
      <div className="ask-body">{children}</div>
      <div className="ask-end">
        <button className="btn" onClick={onClose}>
          Keep
        </button>
        <button className="btn danger" onClick={() => (onYes(), onClose())}>
          {action}
        </button>
      </div>
    </dialog>
  );
}

/** Copies a text and says so. */
export function copy(text: string, what = "Copied") {
  void navigator.clipboard.writeText(text).then(
    () => toast(what),
    () => toast("The system did not allow copying"),
  );
}

let toastTimer: ReturnType<typeof setTimeout> | undefined;
let toastListener: ((t: string | null) => void) | null = null;

/** Shows a short message at the bottom for a few seconds. */
export function toast(text: string) {
  clearTimeout(toastTimer);
  toastListener?.(text);
  toastTimer = setTimeout(() => toastListener?.(null), 3500);
}

export function Toasts() {
  const [text, setText] = useState<string | null>(null);
  useEffect(() => {
    toastListener = setText;
    return () => {
      toastListener = null;
    };
  }, []);
  return text ? (
    <div className="toast" role="status">
      {text}
    </div>
  ) : (
    <div className="sr-only" role="status" />
  );
}

/** Runs an API call and turns a failure into a toast. */
export async function attempt(fn: () => Promise<unknown>) {
  try {
    await fn();
  } catch (e) {
    toast(e instanceof Error ? e.message : String(e));
  }
}
