import { useEffect, useState } from "react";
import { api } from "../api/client";
import { useStore } from "../api/store";
import type { Info, Settings } from "../api/types";
import { Icon } from "../components/Icon";
import { attempt, toast } from "../components/ui";

export function SettingsPage() {
  const { snapshot } = useStore();
  const [info, setInfo] = useState<Info | null>(null);
  const [folder, setFolder] = useState("");
  useEffect(() => {
    void api.info().then(setInfo, () => undefined);
  }, []);
  if (!snapshot) return null;
  const s = snapshot.settings;
  const save = (next: Settings) => attempt(() => api.settings(next));
  const proxy = snapshot.proxy;

  return (
    <div className="page narrow">
      <div className="page-head">
        <h1>Settings</h1>
      </div>

      <h2 className="section-title">Folders</h2>
      <div className="list">
        {s.folders.map((f) => (
          <div className="list-item" key={f}>
            <Icon name="folder" />
            <span className="grow mono">{f}</span>
            <button className="btn ghost small" onClick={() => void save({ ...s, folders: s.folders.filter((x) => x !== f) })}>
              Remove
            </button>
          </div>
        ))}
        <form
          className="list-item"
          onSubmit={(e) => {
            e.preventDefault();
            if (!folder.trim()) return;
            void save({ ...s, folders: [...s.folders, folder.trim()] }).then(() => setFolder(""));
          }}
        >
          <label className="sr-only" htmlFor="new-folder">
            Add a folder
          </label>
          <input id="new-folder" className="input mono" placeholder="~/Repos" value={folder} onChange={(e) => setFolder(e.target.value)} />
          <button className="btn" type="submit">
            Add
          </button>
        </form>
      </div>
      <p className="note">Treehost looks for git repositories up to four folders deep, and follows their worktrees wherever they are.</p>

      <h2 className="section-title">Apps</h2>
      <div className="list">
        <div className="setting">
          <div>
            <label htmlFor="idle">Stop a worktree when nobody uses it</label>
            <div className="help">Counted from the last request to its addresses. Open the address again and it starts again.</div>
          </div>
          <select id="idle" className="input" style={{ width: 160 }} value={s.idle_minutes} onChange={(e) => void save({ ...s, idle_minutes: Number(e.target.value) })}>
            <option value={0}>Never</option>
            <option value={15}>After 15 minutes</option>
            <option value={30}>After 30 minutes</option>
            <option value={60}>After an hour</option>
            <option value={240}>After 4 hours</option>
          </select>
        </div>
        <div className="setting">
          <div>
            <label htmlFor="timeout">Give a service time to get ready</label>
            <div className="help">After this, it counts as failed and what waits for it does not start.</div>
          </div>
          <select id="timeout" className="input" style={{ width: 160 }} value={s.ready_timeout_seconds} onChange={(e) => void save({ ...s, ready_timeout_seconds: Number(e.target.value) })}>
            <option value={60}>1 minute</option>
            <option value={120}>2 minutes</option>
            <option value={300}>5 minutes</option>
            <option value={900}>15 minutes</option>
          </select>
        </div>
      </div>

      <h2 className="section-title">Addresses</h2>
      <div className="list">
        <div className="setting">
          <div>
            <div>.localhost addresses with HTTPS</div>
            <div className="help">
              {proxy.running
                ? `Serving on port ${proxy.port ?? 443}${proxy.trusted ? "" : ". Your system does not trust its certificate yet"}.${proxy.problem ? ` ${proxy.problem}` : ""}`
                : proxy.problem ?? (s.proxy ? "Starting…" : "Off: apps open at 127.0.0.1 and their port.")}
            </div>
          </div>
          <input type="checkbox" aria-label="Serve .localhost addresses" checked={s.proxy} onChange={(e) => void save({ ...s, proxy: e.target.checked })} />
        </div>
        {proxy.ca_file && (!proxy.trusted || (proxy.problem && navigator.userAgent.includes("Linux"))) ? (
          <div className="setting">
            <div>
              <div>Trust Treehost’s certificates</div>
              <div className="help">
                So browsers open the addresses without a warning{navigator.userAgent.includes("Linux") ? ", and so they need no port number" : ""}. Your system asks for
                your password once. From a terminal: <span className="mono">treehost trust</span>
              </div>
            </div>
            <button
              className="btn primary"
              onClick={() =>
                void attempt(async () => {
                  const r = await api.trust();
                  toast(r.problems.length ? r.problems[0] : "Done. Restart your browser if it still warns.");
                })
              }
            >
              Trust
            </button>
          </div>
        ) : null}
      </div>

      <h2 className="section-title">About</h2>
      <div className="list">
        <div className="setting">
          <div>
            Treehost {snapshot.version}
            <div className="help mono">{info?.home}</div>
          </div>
        </div>
      </div>
    </div>
  );
}
