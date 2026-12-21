// Mirrors crates/core (recipe, state) and crates/service/src/view.rs.

export type StepId = string;

export type Command =
  | { type: "script"; name: string }
  | { type: "exec"; argv: string[] };

export type Kind = "service" | "once";

export type Ready =
  | { type: "address"; path?: string }
  | { type: "port" }
  | { type: "output"; contains: string }
  | { type: "finished" };

export type Port = "auto" | { fixed: number };

export type When = { type: "every_start" } | { type: "files_changed"; files: string[] };

export interface Step {
  id: StepId;
  folder?: string;
  command: Command;
  kind: Kind;
  ready: Ready;
  needs?: StepId[];
  main?: boolean;
  port?: Port;
  when?: When;
  env?: Record<string, string | null>;
}

export interface Action {
  id: StepId;
  folder?: string;
  command: Command;
  needs?: StepId[];
}

export interface Recipe {
  steps: Step[];
  actions?: Action[];
}

export type Failure =
  | { type: "exited"; code?: number; signal?: number }
  | { type: "timed_out"; seconds: number }
  | { type: "spawn"; message: string };

export type State =
  | { state: "off" }
  | { state: "waiting" }
  | { state: "blocked"; by: StepId }
  | { state: "starting" }
  | { state: "ready" }
  | { state: "done" }
  | { state: "failed"; reason: Failure }
  | { state: "stopping" };

export type InstanceView = State & {
  port?: number;
  url?: string;
  pid?: number;
  since: number;
  external?: boolean;
  excerpt?: string[];
};

export type RunStatus = "waiting" | "running" | "passed" | "failed" | "cancelled";

export interface RunRecord {
  status: RunStatus;
  who: string;
  started_at: number;
  finished_at?: number;
  exit_code?: number;
  summary?: string;
  last_lines?: string[];
  note?: string;
}

export type Summary = "off" | "starting" | "running" | "failed";

export interface WorktreeView {
  key: string;
  label: string;
  branch?: string;
  path: string;
  main: boolean;
  summary: Summary;
  keep_running: boolean;
  url?: string;
  since?: number;
  instances: Record<StepId, InstanceView>;
  runs: Record<StepId, RunRecord>;
}

export interface ProblemView {
  code: string;
  message: string;
}

export interface ChangeView {
  id: number;
  at: number;
  who: string;
  summary: string;
}

export interface ProjectView {
  id: string;
  label: string;
  name: string;
  path: string;
  package_manager?: string;
  recipe: Recipe;
  problems: ProblemView[];
  columns: StepId[][];
  history: ChangeView[];
  worktrees: WorktreeView[];
}

export interface Settings {
  folders: string[];
  idle_minutes: number;
  ready_timeout_seconds: number;
  api_port: number;
  proxy_port: number;
  proxy: boolean;
}

export interface ProxyView {
  running: boolean;
  port?: number;
  trusted: boolean;
  problem?: string;
  ca_file?: string;
}

export interface Snapshot {
  version: string;
  projects: ProjectView[];
  settings: Settings;
  proxy: ProxyView;
}

export interface Activity {
  at: number;
  who: string;
  what: string;
  project?: string;
  worktree?: string;
  change?: number;
}

export interface RecipeOutcome {
  saved: boolean;
  change?: number;
  problems: ProblemView[];
  columns: StepId[][];
  summary: string;
}

export interface FolderView {
  folder: string;
  name?: string;
  scripts: Record<string, string>;
}

export interface Info {
  version: string;
  pid: number;
  home: string;
  exe?: string;
  port: number;
}

export type Update =
  | { type: "snapshot"; snapshot: Snapshot }
  | { type: "project"; project: ProjectView }
  | { type: "worktree"; project: string; worktree: WorktreeView }
  | { type: "activity"; activity: Activity };
