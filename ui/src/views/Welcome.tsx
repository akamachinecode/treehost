import { useState } from "react";
import { api } from "../api/client";
import { useStore } from "../api/store";
import { attempt } from "../components/ui";

/** The first screen: one question, where the projects live. */
export function Welcome() {
  const { snapshot } = useStore();
  const [folder, setFolder] = useState("~/Repos");
  const settings = snapshot?.settings;
  const hasFolders = (settings?.folders.length ?? 0) > 0;

  if (hasFolders) {
    return (
      <div className="page narrow">
        <div className="empty">
          <h1>Looking for projects…</h1>
          <p className="muted">
            Portplane looks for git repositories in {settings!.folders.join(", ")}. A repository shows up here with its worktrees as soon as
            it is found.
          </p>
          <a className="btn" href="#/settings">
            Change folders
          </a>
        </div>
      </div>
    );
  }

  return (
    <div className="page narrow">
      <form
        className="empty"
        onSubmit={(e) => {
          e.preventDefault();
          if (!settings) return;
          void attempt(() => api.settings({ ...settings, folders: [folder] }));
        }}
      >
        <h1>Where do your projects live?</h1>
        <p className="muted">
          Portplane finds every git repository in this folder and its worktrees, and gives each one an address that starts it when you open it.
        </p>
        <div className="row-form">
          <label className="sr-only" htmlFor="folder">
            Folder
          </label>
          <input id="folder" className="input mono" value={folder} onChange={(e) => setFolder(e.target.value)} />
          <button className="btn primary" type="submit">
            Add
          </button>
        </div>
      </form>
    </div>
  );
}
