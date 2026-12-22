import { describe, expect, it } from "vitest";
import { href, parse, type Route } from "./route";

describe("routes", () => {
  it("reads back what it writes", () => {
    const all: Route[] = [
      { page: "home" },
      { page: "agents" },
      { page: "settings" },
      { page: "project", project: "shop", tab: "branches" },
      { page: "project", project: "shop", tab: "recipe" },
      { page: "branch", project: "my shop", worktree: "feat-x" },
    ];
    for (const r of all) expect(parse(href(r))).toEqual(r);
  });

  it("goes home when it does not know the way", () => {
    expect(parse("#/nowhere")).toEqual({ page: "home" });
    expect(parse("")).toEqual({ page: "home" });
  });
});
