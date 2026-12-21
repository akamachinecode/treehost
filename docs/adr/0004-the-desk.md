# ADR-0004: The desk: branches that want a look, each with its picture

- **Status:** Accepted
- **Date:** 2026-12-22
- **Builds on:** [ADR-0001](0001-worktree-previews.md)
- **Amends:** [ADR-0003](0003-calm-interface.md): its colours, its typefaces, and what shows on hover

## What it has to do

The first interface listed projects, and inside each one its worktrees, with a dot, an address and buttons. It worked, and it still made you do the work: remember which branches exist, start one, open it, find the page, remember how it looked before, and compare in your head. That is a control panel for servers. The question people come with is another one: **what did my agents and I change, does it look right, and what do I do with it?**

So the window has to say which branches want a look and why, show how each one looks without starting anything, say what is different from the main branch, and offer one thing to press.

## Criteria

| Criterion | Weight | Why |
|---|---|---|
| Answers "what is new, and does it look right?" without a click | High | It is the reason to open the window |
| Never shows something that is not true | High | A picture that lies is worse than none |
| Easy to read by default, WCAG 2.2 AA | High | [ADR-0003](0003-calm-interface.md) |
| Works with every framework, with nothing to install in the project | High | The recipe is the only configuration |
| The first minute has something to press | Medium | A new user has no pictures yet |

## Options

We looked at forty screens of shipped apps with a similar problem: inboxes, review tools, deployment dashboards, design file browsers and version histories.

| | A. A list and one open branch, like an inbox | B. A wall of pictures | C. A full-screen comparison |
|---|---|---|---|
| Says what is new and why | Yes: the order and one line | No: every picture weighs the same | Only for one branch |
| Shows how a branch looks | Large, for the open one | Small, for all | Large, twice |
| With thirty branches | The list folds | A wall to search | Not a place to start |
| On a narrow window | List, then branch | Few pictures fit | Works |

## Verdict

**A, with a small picture in every row from B, and C as a view of the open branch.** We call it the desk.

```mermaid
flowchart LR
  subgraph L[The list]
    N[New since you looked] --> R[Running] --> T[Lately] --> P[Projects]
  end
  L --> B["The branch<br/>its picture, what differs from main,<br/>what it changes, its checks"]
  P --> Tree["The project as a tree<br/>one limb per branch"]
  Tree --> B
  Tree --> S["How it starts<br/>one drawing, one panel"]
```

### What the list says

- **Each branch is in one place, by whose turn it is.** *New since you looked* holds branches that changed or failed after you last saw them. Then what is running, then the latest work. What is older than two weeks, or finished, is in its project.
- **One line says why:** "Claude is working on it", "Port 3000 is already in use", "Stops in 24 min".
- **Looking is enough.** A branch stops being new when it has been on screen for a moment, or when you open its address. The open branch keeps its place in the list until you leave it.
- **Branches have titles.** `claude/checkout-in-steps` reads "Checkout in steps". A name that says nothing falls back to the last commit.

### One place for the picture

The branch page has one slot, and it always holds something true:

| The branch is | The slot shows |
|---|---|
| Running | Its page, on a desktop and on a phone. A press opens it |
| Starting | Its steps, each with a clock |
| Failed | Which step, why in a sentence, the lines that say it, and *Try again* |
| Off | Its last picture in black and white, with its age, and *Open it* |
| Never run | What opening it will start, and *Open* |

- **Pictures come from a browser that is already installed** (Chrome, Edge, Brave, Chromium; Firefox takes plainer ones), out of sight, through the same proxy as everyone. It takes one when a branch gets ready and when its code settles after a change. A picture never starts a branch and never counts as using it. Pictures stay on this computer, and Settings turns them off.
- **What is different is said in words first:** "Looks different from main in 2 places. Also different: /cart". *Beside main* and *Over main* show it, and so does your own last look. A project can name more pages than its first. A branch opens on the page that changed.
- **Agents see the same picture,** through the MCP tool `picture`, with the page's status and console errors.

### The tree

A project's page draws its branches as they are: the main checkout is the trunk, each worktree is a limb, with a bud for each commit and a ring for work not committed yet. What runs is lit. The app's icon is the same drawing. Finished branches fold into one line that offers to remove their worktrees; git still refuses when one holds uncommitted work, and the branch stays.

### How it starts

The drawing is the editor. There is one drawing of the steps and one panel for the chosen one, instead of a drawing, a list of cards and a panel. *Try it* runs the main checkout on the same drawing. Of thirty scripts, the six likely ones are offered first.

### How it looks

- **The apps bring the colour.** Around their pages, the window is lichen grey by day and pine by night. Green (`#1B7345` light, `#86D8A8` dark) means alive and marks the one main action. Blue means new to you. Amber and red only carry state. All text has a contrast of at least 4.5 to 1.
- **Atkinson Hyperlegible Next and its Mono,** made by the Braille Institute to keep similar letters apart, which matters for branch names and ports. Text is 15 px, nothing is under 13 px, and there are no capitals for labels. Both are bundled: 81 KB instead of 245 KB.
- **Buttons do not hide.** The few there are stay visible. This replaces the hover rule of ADR-0003.
- **The page a browser gets while a branch starts** looks the same: the last picture, the steps with their clocks, or the reason of a failure.

**Cost we accept:**

- A computer with none of those browsers gets no pictures. The list then shows project icons.
- Taking pictures costs a browser process for a few seconds after a start or a change. One runs at a time.
- A page behind a sign-in is pictured as the sign-in page.
- Pages that change by themselves (a clock, random data) look "different from main".

**What would make us revisit it:** people who turn the pictures off, lists where "new" is mostly noise, or a need to sign in before a picture.
