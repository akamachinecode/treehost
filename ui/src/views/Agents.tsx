import { useEffect, useState } from "react";
import { api } from "../api/client";
import { setActivity, useStore } from "../api/store";
import type { Activity, Info } from "../api/types";
import { Icon } from "../components/Icon";
import { attempt, copy, Segmented, toast } from "../components/ui";
import { title } from "../lib/desk";
import { ago } from "../lib/format";
import { useNow } from "../lib/now";
import { href } from "../lib/route";

type Agent = "claude" | "codex" | "cursor" | "other";

/** What agents did here, and one line to connect another. */
export function AgentsPage() {
  const { activity, snapshot } = useStore();
  const [info, setInfo] = useState<Info | null>(null);
  const [agent, setAgent] = useState<Agent>("claude");
  const now = useNow();
  useEffect(() => {
    void api.activity(100).then(setActivity, () => undefined);
    void api.info().then(setInfo, () => undefined);
  }, []);
  const exe = info?.exe ?? "treehost";
  const quoted = /\s/.test(exe) ? JSON.stringify(exe) : exe;
  const json = JSON.stringify({ mcpServers: { treehost: { command: exe, args: ["mcp"] } } }, null, 2);
  const how: Record<Agent, { say: string; text: string }> = {
    claude: { say: "Run this once in a terminal:", text: `claude mcp add --scope user treehost -- ${quoted} mcp` },
    codex: { say: "Run this once in a terminal:", text: `codex mcp add treehost -- ${quoted} mcp` },
    cursor: { say: "Add this to ~/.cursor/mcp.json:", text: json },
    other: { say: "Any agent that speaks MCP takes this:", text: json },
  };
  const projectId = (label?: string) => snapshot?.projects.find((p) => p.label === label)?.id;

  return (
    <article className="page narrow" aria-label="Agents">
      <header className="page-head">
        <h1>Agents</h1>
      </header>

      <section className="connect">
        <h2>Connect an agent</h2>
        <p className="muted">It then asks Treehost for a branch’s address instead of starting a second server, looks at its own work in a picture, and runs the checks.</p>
        <Segmented
          label="Agent"
          value={agent}
          options={[
            ["claude", "Claude Code"],
            ["codex", "Codex"],
            ["cursor", "Cursor"],
            ["other", "Another"],
          ]}
          onChange={setAgent}
        />
        <p>{how[agent].say}</p>
        <div className="code">
          <pre tabIndex={0}>{how[agent].text}</pre>
          <button className="btn small" onClick={() => copy(how[agent].text)}>
            <Icon name="copy" size={14} /> Copy
          </button>
        </div>
      </section>

      <h2>What they did</h2>
      {activity.length === 0 ? (
        <p className="muted">Nothing yet. What an agent starts, runs or changes shows here, and a change to a recipe can be undone.</p>
      ) : (
        <ol className="did">
          {activity.map((a, i) => (
            <li key={`${a.at}-${i}`}>
              <span>
                <strong>{a.who === "you" ? "You" : a.who}</strong> {a.what}
                <Where a={a} />
              </span>
              <time>{ago(a.at, now)}</time>
              {a.change !== undefined && projectId(a.project) ? (
                <button className="btn small" onClick={() => void attempt(() => api.undo(projectId(a.project)!, a.change).then(() => toast("Undone")))}>
                  <Icon name="undo" size={14} /> Undo
                </button>
              ) : null}
            </li>
          ))}
        </ol>
      )}
    </article>
  );
}

function Where({ a }: { a: Activity }) {
  const { snapshot } = useStore();
  if (!a.project) return null;
  const project = snapshot?.projects.find((p) => p.label === a.project || p.id === a.project);
  const w = project?.worktrees.find((x) => x.label === a.worktree || x.key === a.worktree);
  const to = a.worktree ? href({ page: "branch", project: a.project, worktree: a.worktree }) : href({ page: "project", project: a.project, tab: "recipe" });
  const branch = w && !w.main ? title(w) : a.worktree && a.worktree !== "main" ? a.worktree : null;
  return (
    <>
      {" "}
      in <a href={to}>{branch ?? a.project}</a>
      {branch ? <span className="muted"> of {a.project}</span> : null}
    </>
  );
}
