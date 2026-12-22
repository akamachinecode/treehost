import { useEffect, useState } from "react";

export type Route =
  | { page: "home" }
  | { page: "branch"; project: string; worktree: string }
  | { page: "project"; project: string; tab: "branches" | "recipe" }
  | { page: "agents" }
  | { page: "settings" };

export function parse(hash: string): Route {
  const parts = hash.replace(/^#\/?/, "").split("/").filter(Boolean).map(decodeURIComponent);
  if (parts[0] === "p" && parts[1]) {
    if (parts[2] === "w" && parts[3]) return { page: "branch", project: parts[1], worktree: parts[3] };
    return { page: "project", project: parts[1], tab: parts[2] === "recipe" ? "recipe" : "branches" };
  }
  if (parts[0] === "agents") return { page: "agents" };
  if (parts[0] === "settings") return { page: "settings" };
  return { page: "home" };
}

export function href(r: Route): string {
  switch (r.page) {
    case "branch":
      return `#/p/${encodeURIComponent(r.project)}/w/${encodeURIComponent(r.worktree)}`;
    case "project":
      return `#/p/${encodeURIComponent(r.project)}${r.tab === "recipe" ? "/recipe" : ""}`;
    case "agents":
      return "#/agents";
    case "settings":
      return "#/settings";
    case "home":
      return "#/";
  }
}

export function go(r: Route) {
  location.hash = href(r);
}

export function useRoute(): Route {
  const [route, setRoute] = useState(() => parse(location.hash));
  useEffect(() => {
    const on = () => setRoute(parse(location.hash));
    addEventListener("hashchange", on);
    return () => removeEventListener("hashchange", on);
  }, []);
  return route;
}
