import type { ProjectView } from "../api/types";
import { href } from "../App";
import { ProjectIcon } from "../components/ProjectIcon";
import { RecipePage } from "./Recipe";
import { Worktrees } from "./Worktrees";

export function ProjectPage({ project, tab }: { project: ProjectView; tab: "worktrees" | "recipe" }) {
  return (
    <div className="page">
      <div className="page-head">
        <ProjectIcon id={project.id} label={project.label} big />
        <h1>{project.label}</h1>
        <span className="grow" />
      </div>
      <nav className="tabs" aria-label={project.label}>
        <a className="tab" href={href({ page: "project", project: project.label, tab: "worktrees" })} aria-current={tab === "worktrees" ? "page" : undefined}>
          Worktrees
        </a>
        <a className="tab" href={href({ page: "project", project: project.label, tab: "recipe" })} aria-current={tab === "recipe" ? "page" : undefined}>
          Recipe
        </a>
      </nav>
      {tab === "recipe" ? <RecipePage key={project.id} project={project} /> : <Worktrees project={project} />}
    </div>
  );
}
