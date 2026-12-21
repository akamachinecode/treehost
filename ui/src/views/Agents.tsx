import { useEffect, useState } from "react";
import { api } from "../api/client";
import { setActivity, useStore } from "../api/store";
import type { Info } from "../api/types";
import { Icon } from "../components/Icon";
import { attempt, toast } from "../components/ui";
import { ago } from "../lib/format";

export function AgentsPage() {
  const { activity, snapshot } = useStore();
  const [info, setInfo] = useState<Info | null>(null);
  useEffect(() => {
    void api.activity(100).then(setActivity, () => undefined);
    void api.info().then(setInfo, () => undefined);
  }, []);
  const exe = info?.exe ?? "portplane";
  const config = JSON.stringify({ mcpServers: { portplane: { command: exe, args: ["mcp"] } } }, null, 2);
  const projectId = (label?: string) => snapshot?.projects.find((p) => p.label === label)?.id;

  return (
    <div className="page narrow">
      <div className="page-head">
        <h1>Agents</h1>
      </div>
      <p className="muted" style={{ marginBottom: 24 }}>
        Agents use Portplane the way you do: they ask for a worktree’s address instead of starting a second server, run its tests, and change
        recipes. What they did shows here, and recipe changes can be undone.
      </p>

      <h2 className="section-title">What happened</h2>
      {activity.length === 0 ? (
        <p className="faint">Nothing yet.</p>
      ) : (
        <div className="list">
          {activity.map((a, i) => (
            <div className="list-item" key={`${a.at}-${i}`}>
              <div className="grow">
                <div>
                  <strong>{a.who === "you" ? "You" : a.who}</strong> {a.what}
                </div>
                <div className="faint small">
                  {[a.project, a.worktree && a.worktree !== "main" ? a.worktree : null].filter(Boolean).join(" / ")}
                  {a.project ? " · " : ""}
                  {ago(a.at)}
                </div>
              </div>
              {a.change !== undefined && projectId(a.project) ? (
                <button className="btn small" onClick={() => void attempt(() => api.undo(projectId(a.project)!, a.change).then(() => toast("Undone")))}>
                  <Icon name="undo" size={14} /> Undo
                </button>
              ) : null}
            </div>
          ))}
        </div>
      )}

      <h2 className="section-title">Connect an agent</h2>
      <p className="muted" style={{ marginBottom: 12 }}>
        Add Portplane as an MCP server in Claude Code, Codex, Cursor or any agent that speaks MCP:
      </p>
      <pre className="code">{config}</pre>
      <div style={{ display: "flex", gap: 8, marginTop: 12 }}>
        <button className="btn small" onClick={() => void navigator.clipboard.writeText(config).then(() => toast("Copied"))}>
          <Icon name="copy" size={14} /> Copy
        </button>
      </div>
      <p className="note">
        Tools: list_projects, list_worktrees, preview, stop, run, logs, get_recipe, change_recipe (with a dry run) and undo. From a terminal, the same
        works with <span className="mono">portplane preview</span>, <span className="mono">portplane run test</span> and{" "}
        <span className="mono">portplane status</span>.
      </p>
    </div>
  );
}
