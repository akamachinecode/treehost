// A small set of line icons, drawn on a 16px grid.

const paths: Record<string, string> = {
  play: "M5 3.5v9l7.5-4.5z",
  stop: "M4.5 4.5h7v7h-7z",
  restart: "M12.5 8a4.5 4.5 0 1 1-1.3-3.2M12.5 3v2.5H10",
  external: "M9 3.5h3.5V7M12.5 3.5 7 9M11 9.5v3H3.5V5h3",
  more: "M3.5 8h.01M8 8h.01M12.5 8h.01",
  undo: "M6 4 3 7l3 3M3 7h6.5a3.5 3.5 0 0 1 0 7H8",
  plus: "M8 3.5v9M3.5 8h9",
  close: "M4 4l8 8M12 4l-8 8",
  check: "M3.5 8.5 6.5 11.5 12.5 4.5",
  chevron: "M6 4l4 4-4 4",
  arrow: "M3 8h10M9.5 4.5 13 8l-3.5 3.5",
  output: "M3 4.5h10M3 8h7M3 11.5h9",
  folder: "M2.5 4.5h4l1.5 1.5h5.5v6.5h-11z",
  pin: "M6 2.5h4l-.5 4 2 2v1h-7v-1l2-2zM8 9.5v4",
  settings: "M8 5.5a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5M8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M3.4 12.6l1.4-1.4M11.2 4.8l1.4-1.4",
  agent: "M5 6.5h.01M11 6.5h.01M3.5 3.5h9v7h-5l-3 2.5v-2.5h-1z",
  copy: "M5.5 5.5h7v7h-7zM3.5 10.5v-7h7",
  search: "M7 3a4 4 0 1 1 0 8 4 4 0 0 1 0-8M10 10l3 3",
  camera: "M2.5 5.5h2.5l1-1.5h4l1 1.5h2.5v7h-11zM8 7a2 2 0 1 1 0 4 2 2 0 0 1 0-4",
  warn: "M8 2.8 14 13H2zM8 6.8v2.8M8 11.4h.01",
  back: "M10 4 6 8l4 4",
  trash: "M3 4.5h10M6.5 4.5v-1.5h3v1.5M4.5 4.5l.5 8.5h6l.5-8.5",
  chat: "M3 3.5h10v7H8l-3 2.5v-2.5H3z",
};

export function Icon({ name, size = 16, label }: { name: keyof typeof paths | string; size?: number; label?: string }) {
  const fill = name === "play" || name === "stop";
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill={fill ? "currentColor" : "none"}
      stroke={fill ? "none" : "currentColor"}
      strokeWidth={name === "more" ? 2.4 : 1.5}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden={label ? undefined : true}
      role={label ? "img" : undefined}
      aria-label={label}
    >
      <path d={paths[name] ?? ""} />
    </svg>
  );
}
