import { useState } from "react";
import { api } from "../api/client";
import type { ProjectView, Settings } from "../api/types";
import { ProjectIcon } from "../components/ProjectIcon";
import { cover } from "../components/Thumb";
import { attempt } from "../components/ui";
import { count, hasApp } from "../lib/desk";
import { href } from "../lib/route";

/** The first screen: one question, where the projects live. */
export function Welcome({ settings }: { settings: Settings }) {
  const [folder, setFolder] = useState("~/Repos");
  if (settings.folders.length > 0) {
    return (
      <div className="hello">
        <Mark />
        <h1>Looking for projects</h1>
        <p>
          Treehost looks for git repositories in {settings.folders.join(", ")}, and shows each one here with its branches.
        </p>
        <a className="btn" href="#/settings">
          Look somewhere else
        </a>
      </div>
    );
  }
  return (
    <form
      className="hello"
      onSubmit={(e) => {
        e.preventDefault();
        void attempt(() => api.settings({ ...settings, folders: [folder] }));
      }}
    >
      <Mark />
      <h1>Where do your projects live?</h1>
      <p>Treehost finds the git repositories in this folder and gives every branch you have checked out its own address. Opening an address starts the app; leaving it alone stops it.</p>
      <div className="hello-row">
        <label className="sr-only" htmlFor="folder">
          Folder
        </label>
        <input id="folder" className="input mono" value={folder} onChange={(e) => setFolder(e.target.value)} />
        <button className="btn primary" type="submit">
          Find projects
        </button>
      </div>
    </form>
  );
}

/** Nothing new and nothing running: the projects, each as it last looked. */
export function Quiet({ projects }: { projects: ProjectView[] }) {
  const apps = projects.filter(hasApp);
  return (
    <article className="page" aria-label="Projects">
      <header className="page-head">
        <h1>Nothing new</h1>
      </header>
      <p className="muted">When a branch changes, it shows up here with its picture. Until then, your projects:</p>
      <div className="wall">
        {apps.map((p) => {
          const main = p.worktrees.find((w) => w.main);
          const picture = main ? cover(main, p) : undefined;
          return (
            <a key={p.id} href={href({ page: "project", project: p.label, tab: "branches" })}>
              <span className="thumb large" aria-hidden="true">
                {main && picture ? <img src={api.pictureUrl(p.id, main.key, { page: picture.page, v: picture.at })} alt="" /> : <ProjectIcon id={p.id} label={p.label} size="big" />}
              </span>
              <strong>{p.label}</strong>
              <span className="faint">{p.worktrees.length > 1 ? count(p.worktrees.length - 1, "branch", "branches") : "Only its main checkout"}</span>
            </a>
          );
        })}
      </div>
    </article>
  );
}

/** Treehost's mark: a trunk and three limbs, two of them lit. */
function Mark() {
  return (
    <svg className="mark" viewBox="40 28 176 196" width="72" height="80" aria-hidden="true">
      <g className="mark-wood">
        <path d="M128 212V70" />
        <path d="M128 178C92 178 68 158 68 124" />
        <path d="M128 150c36 0 60-16 60-46" />
      </g>
      <circle cx="128" cy="62" r="25" className="lit" />
      <circle cx="68" cy="116" r="25" className="lit" />
      <circle cx="188" cy="98" r="25" />
    </svg>
  );
}
