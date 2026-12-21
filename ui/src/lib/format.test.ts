import { describe, expect, it } from "vitest";
import { ago, ansi, duration, initials, stateWord } from "./format";

describe("format", () => {
  it("says durations plainly", () => {
    expect(duration(30)).toBe("a moment");
    expect(duration(40 * 60)).toBe("40 min");
    expect(duration(2 * 3600 + 5)).toBe("2 h");
    expect(ago(100, 100)).toBe("just now");
    expect(ago(0, 7200)).toBe("2 h ago");
  });

  it("names states only when they need a word", () => {
    expect(stateWord({ state: "ready", since: 0 })).toBe("");
    expect(stateWord({ state: "blocked", by: "api", since: 0 })).toBe("waiting for api, which failed");
    expect(stateWord({ state: "failed", reason: { type: "exited", code: 3 }, since: 0 })).toBe("exited with 3");
    expect(stateWord({ state: "failed", reason: { type: "timed_out", seconds: 120 }, since: 0 })).toBe("no answer after 120 s");
  });

  it("colours terminal output", () => {
    const spans = ansi("\u001b[32mready\u001b[0m in \u001b[1m3ms\u001b[22m\r\n\u001b]8;;x\u0007link");
    expect(spans.map((s) => s.text).join("")).toBe("ready in 3ms\nlink");
    expect(spans[0]).toEqual({ text: "ready", classes: ["ansi-32"] });
    expect(spans[2]).toEqual({ text: "3ms", classes: ["ansi-bold"] });
  });

  it("makes initials", () => {
    expect(initials("acme-shop")).toBe("AS");
    expect(initials("portplane")).toBe("PO");
  });
});
