import { useEffect, useState } from "react";
import { api } from "../api/client";
import { useStore } from "../api/store";
import type { Picture, ProjectView, WorktreeView } from "../api/types";
import { Icon } from "../components/Icon";
import { attempt, Dot, Segmented } from "../components/ui";
import { failedStep, title, why } from "../lib/desk";
import { compare, verdict, type Box } from "../lib/diff";
import { ago, stateWord, tone } from "../lib/format";
import { openApp } from "../lib/open";
import { columns, mainStep, withNeeds } from "../lib/recipe";
import { href } from "../lib/route";

const pageName = (page: string) => (page === "/" ? "First page" : page);

type Mode = "alone" | "beside" | "over";

/** The one place that shows a branch. It always holds something true: its page
 *  when it works, the steps while it starts, the reason when it failed, and its
 *  last picture, with its age, while it is off. */
export function Stage({ project, w, now, proxied, onOutput }: { project: ProjectView; w: WorktreeView; now: number; proxied: boolean; onOutput: (step: string) => void }) {
  const [picked, setPage] = useState<string | null>(null);
  const [mode, setMode] = useState<Mode>("alone");
  const [against, setAgainst] = useState<"main" | "seen">("main");
  const [marks, setMarks] = useState(false);
  const [split, setSplit] = useState(50);
  const [found, setFound] = useState<Record<string, Box[]>>({});
  const { snapshot } = useStore();

  const main = project.worktrees.find((x) => x.main);
  /** A page's picture, and the one it is compared with. */
  const pair = (page: string) => {
    const mine = w.pictures.find((p) => p.page === page);
    const theirs = main?.pictures.find((p) => p.page === page);
    const seen = against === "seen" && mine?.seen_at !== undefined;
    return {
      mine,
      seen,
      url: mine ? api.pictureUrl(project.id, w.key, { page, v: mine.at }) : null,
      other: seen ? api.pictureUrl(project.id, w.key, { page, v: mine.seen_at!, when: "seen" }) : main && !w.main && theirs ? api.pictureUrl(project.id, main.key, { page, v: theirs.at }) : null,
    };
  };
  const pairs = project.pages.map((page) => ({ page, ...pair(page) }));
  const key = JSON.stringify(pairs.map((p) => [p.page, p.url, p.other]));
  useEffect(() => {
    let gone = false;
    setFound({});
    for (const p of pairs) {
      if (!p.url || !p.other) continue;
      void compare(p.url, p.other).then(
        (b) => !gone && setFound((f) => ({ ...f, [p.page]: b })),
        () => undefined,
      );
    }
    return () => {
      gone = true;
    };
  }, [key]);

  // Nobody chose a page: the first one, unless only another differs.
  const first = project.pages[0] ?? "/";
  const differs = project.pages.filter((p) => (found[p]?.length ?? 0) > 0);
  const page = picked !== null && project.pages.includes(picked) ? picked : found[first]?.length === 0 && differs.length > 0 ? differs[0] : first;
  const { mine: now_, seen, url, other } = pair(page);
  const base = seen ? "seen" : "main";
  const than = seen ? "your last look" : "main";
  const boxes = found[page] ?? null;
  const elsewhere = differs.filter((p) => p !== page);

  const step = failedStep(w);
  if (step) return <Failure project={project} w={w} step={step} onOutput={onOutput} />;

  const starting = w.summary === "starting";
  const off = w.summary === "off";
  const comparable = !starting && now_ !== undefined && (!w.main || now_.seen_at !== undefined);
  const shown: Mode = comparable ? mode : "alone";
  const errors = now_?.errors ?? [];
  if (off && w.pictures.length === 0) return <Never project={project} w={w} proxied={proxied} pictures={Boolean(snapshot?.settings.pictures && snapshot.camera.browser)} />;
  const alt = `${title(w)}, ${page === "/" ? "first page" : page}`;

  return (
    <section className={`stage${off ? " off" : ""}`} aria-label="What it looks like">
      <div className="stage-bar">
        {project.pages.length > 1 ? <Segmented label="Page" value={page} options={project.pages.map((p) => [p, pageName(p)])} onChange={setPage} /> : null}
        <span className="grow" />
        {comparable ? (
          <>
            {now_?.seen_at && !w.main && shown !== "alone" ? (
              <Segmented
                label="Compare with"
                value={base}
                options={[
                  ["main", "main"],
                  ["seen", "Your last look"],
                ]}
                onChange={setAgainst}
              />
            ) : null}
            <Segmented
              label="View"
              value={shown}
              options={[
                ["alone", "This branch"],
                ["beside", w.main ? "Beside your last look" : "Beside main"],
                ["over", w.main ? "Over your last look" : "Over main"],
              ]}
              onChange={(m) => (setMode(m), w.main && setAgainst("seen"))}
            />
          </>
        ) : null}
      </div>

      {shown === "alone" ? (
        <div className={`frames${now_?.phone ? "" : " single"}`}>
          <figure className="frame desktop">
            {url ? <img src={url} alt={alt} /> : starting ? null : <Empty w={w} pictures={snapshot?.settings.pictures ?? true} browser={snapshot?.camera.browser} />}
            {marks && boxes ? <Marks boxes={boxes} /> : null}
            {starting ? <Starting project={project} w={w} /> : null}
            {off ? (
              <button type="button" className="wake" onClick={() => openApp(project, w, proxied)}>
                <span>Open it</span>
                <small>{now_ ? `This is how it was ${ago(now_.at, now)}` : "This page has no picture yet"}</small>
              </button>
            ) : null}
            {!off && !starting && url ? <button type="button" className="through" aria-label={`Open ${title(w)}`} onClick={() => openApp(project, w, proxied, page)} /> : null}
          </figure>
          {now_?.phone ? (
            <figure className="frame phone">
              <img src={api.pictureUrl(project.id, w.key, { page, v: now_.at, size: "phone" })} alt={`${alt}, on a phone`} />
            </figure>
          ) : null}
        </div>
      ) : !other ? (
        <div className="frames single">
          <div className="frame desktop empty-frame">
            <p>
              There is no picture of main{page === "/" ? "" : `’s ${page}`} to compare with yet.
              <br />
              It gets one the next time it runs.
            </p>
            <button className="btn" disabled={main?.summary !== "off"} onClick={() => main && void attempt(() => api.start(project.id, main.key))}>
              {main?.summary === "off" ? "Start main" : "Main is running, its picture is on its way"}
            </button>
          </div>
        </div>
      ) : shown === "beside" ? (
        <div className="frames pair">
          <figure className="frame desktop">
            <img src={url!} alt={alt} />
            {marks && boxes ? <Marks boxes={boxes} /> : null}
            <figcaption>This branch</figcaption>
          </figure>
          <figure className="frame desktop">
            <img src={other} alt={`The same page: ${than}`} />
            {marks && boxes ? <Marks boxes={boxes} /> : null}
            <figcaption>{base === "seen" ? "When you last looked" : "main"}</figcaption>
          </figure>
        </div>
      ) : (
        <div className="frames single">
          <figure className="frame desktop over">
            <img src={other} alt={`The same page: ${than}`} />
            <img src={url!} alt={alt} style={{ clipPath: `inset(0 ${100 - split}% 0 0)` }} />
            {marks && boxes ? <Marks boxes={boxes} /> : null}
            <span className="over-line" style={{ left: `${split}%` }} />
            <figcaption>This branch</figcaption>
            <figcaption className="right">{base === "seen" ? "When you last looked" : "main"}</figcaption>
            <input type="range" min={0} max={100} value={split} aria-label="How much of this branch shows" onChange={(e) => setSplit(Number(e.target.value))} />
          </figure>
        </div>
      )}

      <div className="stage-says">
        {now_ && (now_.status ?? 200) >= 400 ? (
          <span className="state bad">
            <Dot tone="bad" /> The page answers {now_.status}
          </span>
        ) : null}
        {boxes && comparable ? (
          <span>
            {verdict(boxes.length, than)}
            {boxes.length > 0 ? (
              <button type="button" className="link" aria-pressed={marks} onClick={() => setMarks(!marks)}>
                {marks ? "Hide them" : "Show where"}
              </button>
            ) : null}
          </span>
        ) : null}
        {comparable && elsewhere.length > 0 ? (
          <span>
            {boxes?.length ? "Also different:" : "Different:"}
            {elsewhere.map((p) => (
              <button key={p} type="button" className="link" onClick={() => setPage(p)}>
                {pageName(p)}
              </button>
            ))}
          </span>
        ) : null}
        {errors.length > 0 ? <Errors list={errors} /> : null}
        <span className="grow" />
        {w.taking_picture ? <span className="faint">Taking its picture</span> : now_ && !off ? <Taken p={now_} now={now} changed={w.work?.changed_at} /> : null}
      </div>
    </section>
  );
}

function Taken({ p, now, changed }: { p: Picture; now: number; changed?: number }) {
  return (
    <span className="faint">
      Picture from {ago(p.at, now)}
      {changed && changed > p.at + 5 ? ", before the last change" : ""}
    </span>
  );
}

function Marks({ boxes }: { boxes: Box[] }) {
  return (
    <span className="marks" aria-hidden="true">
      {boxes.map((b, i) => (
        <i key={i} style={{ left: `${b.x * 100}%`, top: `${b.y * 100}%`, width: `${b.w * 100}%`, height: `${b.h * 100}%` }} />
      ))}
    </span>
  );
}

function Errors({ list }: { list: string[] }) {
  return (
    <details className="errors">
      <summary>
        <span className="state bad">
          <Dot tone="bad" /> {list.length} {list.length === 1 ? "error" : "errors"} in its console
        </span>
      </summary>
      <ul>
        {list.map((e) => (
          <li key={e}>
            <code>{e}</code>
          </li>
        ))}
      </ul>
    </details>
  );
}

function Empty({ w, pictures, browser }: { w: WorktreeView; pictures: boolean; browser?: string }) {
  return (
    <div className="no-picture">
      <Icon name="camera" size={28} />
      <p>
        {!pictures
          ? "Pictures are turned off in Settings."
          : !browser
            ? "Pictures need Chrome, Edge, Brave, Chromium or Firefox on this computer."
            : w.summary === "running"
              ? "Its picture is on its way."
              : ""}
      </p>
    </div>
  );
}

/** Nothing to show yet: what will happen, and the one button. */
function Never({ project, w, proxied, pictures }: { project: ProjectView; w: WorktreeView; proxied: boolean; pictures: boolean }) {
  const main = mainStep(project.recipe);
  const needed = main ? withNeeds(project.recipe, [main.id]) : new Set<string>();
  const steps = columns(project.recipe)
    .flat()
    .filter((id) => needed.has(id));
  const list = steps.length > 1 ? `${steps.slice(0, -1).join(", ")}, then ${steps.at(-1)}` : steps[0];
  return (
    <section className="stage never" aria-label="What it looks like">
      <p>
        It has not run here yet. Open it and Treehost starts {list}
        {pictures ? ", and takes its picture." : "."}
      </p>
      <button className="btn primary" onClick={() => openApp(project, w, proxied)}>
        Open <Icon name="external" size={14} />
      </button>
    </section>
  );
}

/** The steps while they start, each with its own clock. */
function Starting({ project, w }: { project: ProjectView; w: WorktreeView }) {
  const [t, setT] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const i = setInterval(() => setT(Date.now() / 1000), 500);
    return () => clearInterval(i);
  }, []);
  const main = mainStep(project.recipe);
  const needed = main ? withNeeds(project.recipe, [main.id]) : new Set(project.recipe.steps.map((s) => s.id));
  const steps = columns(project.recipe)
    .flat()
    .filter((id) => needed.has(id) || (w.instances[id] && w.instances[id].state !== "off"));
  return (
    <div className="starting" role="status">
      <h2>Starting</h2>
      <ol>
        {steps.map((id) => {
          const i = w.instances[id] ?? { state: "off", since: 0 };
          const done = i.state === "ready" || i.state === "done";
          return (
            <li key={id} className={done ? "done" : tone(i)}>
              <span className="tick">{done ? <Icon name="check" size={14} /> : null}</span>
              <span>{id}</span>
              <span className="faint">{done ? "" : i.state === "starting" ? `${Math.max(0, Math.round(t - i.since))} s` : stateWord(i)}</span>
            </li>
          );
        })}
      </ol>
    </div>
  );
}

/** A failure takes the picture's place: which step, why, its last words, and
 *  the one thing to press. */
function Failure({ project, w, step, onOutput }: { project: ProjectView; w: WorktreeView; step: string; onOutput: (step: string) => void }) {
  const i = w.instances[step];
  const cause = why(w, step);
  const waits = Object.entries(w.instances)
    .filter(([, x]) => x.state === "blocked")
    .map(([id]) => id);
  return (
    <section className="stage failure" aria-label={`${step} didn’t start`}>
      <h2>
        <Icon name="warn" size={20} /> {step} didn’t start
      </h2>
      <p>
        {cause ? `${cause[0].toUpperCase()}${cause.slice(1)}.` : "It ended without saying why."}
        {waits.length ? ` ${waits.join(" and ")} ${waits.length === 1 ? "waits" : "wait"} for it.` : ""}
      </p>
      {i?.excerpt?.length ? <pre className="excerpt">{i.excerpt.join("\n")}</pre> : null}
      <div className="failure-do">
        <button className="btn primary" onClick={() => void attempt(() => api.start(project.id, w.key))}>
          Try again
        </button>
        <button className="btn" onClick={() => onOutput(step)}>
          All its output
        </button>
        <a className="btn" href={href({ page: "project", project: project.label, tab: "recipe" })}>
          Change how it starts
        </a>
        <span className="grow" />
        <button className="btn quiet" onClick={() => void attempt(() => api.stop(project.id, w.key))}>
          Leave it off
        </button>
      </div>
    </section>
  );
}

