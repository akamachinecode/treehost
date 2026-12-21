import { useEffect, useState, type ReactNode } from "react";
import { api } from "../api/client";
import { useStore } from "../api/store";
import type { Info, Settings } from "../api/types";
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
  const { proxy, camera } = snapshot;
  const linux = navigator.userAgent.includes("Linux");
  const mod = navigator.platform.startsWith("Mac") ? "⌘" : "Ctrl";

  return (
    <article className="page narrow" aria-label="Settings">
      <header className="page-head">
        <h1>Settings</h1>
      </header>

      <h2>Where your projects are</h2>
      <div className="sets">
        {s.folders.map((f) => (
          <Row key={f} name={<code>{f}</code>}>
            <button className="btn small quiet" aria-label={`Stop looking in ${f}`} onClick={() => void save({ ...s, folders: s.folders.filter((x) => x !== f) })}>
              Remove
            </button>
          </Row>
        ))}
        <form
          className="set"
          onSubmit={(e) => {
            e.preventDefault();
            if (!folder.trim()) return;
            void save({ ...s, folders: [...s.folders, folder.trim()] }).then(() => setFolder(""));
          }}
        >
          <input className="input mono" aria-label="Add a folder" placeholder="~/Repos" value={folder} onChange={(e) => setFolder(e.target.value)} />
          <button className="btn" type="submit" disabled={!folder.trim()}>
            Add folder
          </button>
        </form>
      </div>
      <p className="muted">Treehost looks for git repositories up to four folders deep, and follows their worktrees wherever they are.</p>

      <h2>Running</h2>
      <div className="sets">
        <Row name={<label htmlFor="idle">Stop a branch when nobody uses it</label>} help="Counted from the last request to its address. Opening the address starts it again.">
          <select id="idle" className="input" value={s.idle_minutes} onChange={(e) => void save({ ...s, idle_minutes: Number(e.target.value) })}>
            <option value={0}>Never</option>
            <option value={15}>After 15 minutes</option>
            <option value={30}>After 30 minutes</option>
            <option value={60}>After an hour</option>
            <option value={240}>After 4 hours</option>
          </select>
        </Row>
        <Row name={<label htmlFor="timeout">Time a step has to get ready</label>} help="After this it counts as failed, and what waits for it does not start.">
          <select id="timeout" className="input" value={s.ready_timeout_seconds} onChange={(e) => void save({ ...s, ready_timeout_seconds: Number(e.target.value) })}>
            <option value={60}>1 minute</option>
            <option value={120}>2 minutes</option>
            <option value={300}>5 minutes</option>
            <option value={900}>15 minutes</option>
          </select>
        </Row>
      </div>

      <h2>Pictures</h2>
      <div className="sets">
        <Row
          name={<label htmlFor="pictures">Take pictures of each branch</label>}
          help={
            !s.pictures
              ? "Off: branches show their project’s icon."
              : camera.browser
                ? `Taken with ${camera.browser}, out of sight, when a branch starts and when it changes. They stay on this computer.`
                : "This computer has no browser Treehost can use for them: Chrome, Edge, Brave, Chromium or Firefox."
          }
        >
          <input id="pictures" type="checkbox" className="switch" checked={s.pictures} onChange={(e) => void save({ ...s, pictures: e.target.checked })} />
        </Row>
      </div>

      <h2>Addresses</h2>
      <div className="sets">
        <Row
          name={<label htmlFor="proxy">Give every branch a .localhost address</label>}
          help={
            proxy.running
              ? `On port ${proxy.port ?? 443}. ${proxy.problem ?? ""}`
              : (proxy.problem ?? (s.proxy ? "Starting" : "Off: apps open at 127.0.0.1 and their port, and do not start when you open them."))
          }
        >
          <input id="proxy" type="checkbox" className="switch" checked={s.proxy} onChange={(e) => void save({ ...s, proxy: e.target.checked })} />
        </Row>
        {proxy.ca_file && (!proxy.trusted || (proxy.problem && linux)) ? (
          <Row
            name="Trust Treehost’s certificates"
            help={
              <>
                Browsers then open the addresses without a warning{linux ? ", and without a port number" : ""}. It only covers names that end in .localhost on this computer, and your system asks for your password once. In a
                terminal: <code>treehost trust</code>
              </>
            }
          >
            <button
              className="btn primary"
              onClick={() =>
                void attempt(async () => {
                  const r = await api.trust();
                  toast(r.problems.length ? r.problems[0] : "Trusted. Restart your browser if it still warns.");
                })
              }
            >
              Trust
            </button>
          </Row>
        ) : null}
      </div>

      <h2>Keyboard</h2>
      <dl className="keys">
        <dt>
          <kbd>{mod} K</kbd> or <kbd>/</kbd>
        </dt>
        <dd>Find a branch, a project or something to do</dd>
        <dt>
          <kbd>J</kbd> and <kbd>K</kbd>
        </dt>
        <dd>Next and previous branch</dd>
        <dt>
          <kbd>O</kbd>
        </dt>
        <dd>Open the branch in the browser</dd>
      </dl>

      <p className="about muted">
        Treehost {snapshot.version}. Its files are in <code>{info?.home}</code>
      </p>
    </article>
  );
}

function Row({ name, help, children }: { name: ReactNode; help?: ReactNode; children: ReactNode }) {
  return (
    <div className="set">
      <div>
        <div>{name}</div>
        {help ? <p className="muted">{help}</p> : null}
      </div>
      {children}
    </div>
  );
}
