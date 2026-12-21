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

/** A small menu that opens under its button and closes on a click outside or Escape. */
export function Menu({ button, children, label }: { button: ReactNode; children: (close: () => void) => ReactNode; label: string }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);
  return (
    <div className="menu-anchor" ref={ref}>
      <button type="button" className="btn ghost small icon" aria-label={label} aria-expanded={open} onClick={(e) => {
        e.stopPropagation();
        setOpen(!open);
      }}>
        {button}
      </button>
      {open ? (
        <div className="menu" role="menu" style={{ right: 0, top: "calc(100% + 4px)" }} onClick={(e) => e.stopPropagation()}>
          {children(() => setOpen(false))}
        </div>
      ) : null}
    </div>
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
