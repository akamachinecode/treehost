import { api } from "../api/client";
import type { Picture, ProjectView, WorktreeView } from "../api/types";
import { Icon } from "./Icon";
import { ProjectIcon } from "./ProjectIcon";

/** The picture that stands for a branch: its first page. */
export function cover(w: WorktreeView, project: ProjectView): Picture | undefined {
  return w.pictures.find((p) => p.page === project.pages[0]) ?? w.pictures[0];
}

/** A branch's small picture. The slot always tells the truth: a failure or a
 *  start takes the picture's place, and a branch never opened shows its
 *  project's icon. */
export function Thumb({ project, w, size = "small" }: { project: ProjectView; w: WorktreeView; size?: "small" | "medium" | "large" }) {
  const p = cover(w, project);
  const failed = w.summary === "failed" || (w.summary === "running" && (p?.status ?? 200) >= 400);
  return (
    <span className={`thumb ${size}${failed ? " failed" : p ? "" : " bare"}`} aria-hidden="true">
      {failed ? (
        <Icon name="warn" size={size === "small" ? 18 : 26} />
      ) : p ? (
        <img src={api.pictureUrl(project.id, w.key, { page: p.page, v: p.at })} alt="" loading="lazy" decoding="async" />
      ) : (
        <ProjectIcon id={project.id} label={project.label} size={size === "small" ? undefined : "big"} />
      )}
      {w.summary === "starting" ? <span className="thumb-busy" /> : null}
    </span>
  );
}
