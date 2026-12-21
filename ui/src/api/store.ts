// The app's state: the last snapshot, patched by each update from the event
// stream. Components read it with useStore().

import { useSyncExternalStore } from "react";
import { follow } from "./client";
import type { Activity, Snapshot, Update } from "./types";

export interface Store {
  snapshot: Snapshot | null;
  connected: boolean;
  activity: Activity[];
}

let state: Store = { snapshot: null, connected: false, activity: [] };
const listeners = new Set<() => void>();

function set(next: Store) {
  state = next;
  for (const l of listeners) l();
}

/** Applies one update to a snapshot. Pure, for tests. */
export function apply(snapshot: Snapshot | null, u: Update): Snapshot | null {
  switch (u.type) {
    case "snapshot":
      return u.snapshot;
    case "project": {
      if (!snapshot) return snapshot;
      const exists = snapshot.projects.some((p) => p.id === u.project.id);
      const projects = exists
        ? snapshot.projects.map((p) => (p.id === u.project.id ? u.project : p))
        : [...snapshot.projects, u.project].sort((a, b) => a.label.localeCompare(b.label));
      return { ...snapshot, projects };
    }
    case "worktree": {
      if (!snapshot) return snapshot;
      return {
        ...snapshot,
        projects: snapshot.projects.map((p) =>
          p.id !== u.project
            ? p
            : { ...p, worktrees: p.worktrees.map((w) => (w.key === u.worktree.key ? u.worktree : w)) },
        ),
      };
    }
    case "activity":
      return snapshot;
  }
}

let started = false;

export function start() {
  if (started) return;
  started = true;
  follow(
    (u) => {
      const activity = u.type === "activity" ? [u.activity, ...state.activity].slice(0, 200) : state.activity;
      set({ ...state, snapshot: apply(state.snapshot, u), activity });
    },
    (connected) => set({ ...state, connected }),
  );
}

export function setActivity(activity: Activity[]) {
  set({ ...state, activity });
}

export function useStore(): Store {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => state,
  );
}
