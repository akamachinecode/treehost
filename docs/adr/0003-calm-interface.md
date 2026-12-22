# ADR-0003: Calm by default: each fact once, colour only for state, details on demand

- **Status:** Accepted, amended by [ADR-0004](0004-the-desk.md) (colours, typefaces, buttons on hover)
- **Date:** 2026-12-21
- **Builds on:** [ADR-0001](0001-worktree-previews.md)

## What it has to do

A window about many projects and worktrees fills up quickly. [Portplane](https://github.com/akamachinecode/portplane), the app before this one, showed what goes wrong. A review of its screens found one failed app reported up to eight times on one screen, decorative colours that looked like states, about 25 icon buttons at once, and text down to 10.5 px. The interface must be easy to read for everyone, people with ADHD or dyslexia included, **as the default and not as a mode to turn on**, without breaking any accessibility rule.

## Criteria

| Criterion | Weight | Why |
|---|---|---|
| Each fact said once on a screen | High | Trust in what it says |
| Easy to read by default | High | A requirement |
| Everything one click or one key away | High | Less on screen must not mean fewer features |
| WCAG 2.2 AA: colour is never the only cue, the keyboard reaches everything | High | A requirement |
| Works offline, the same on every system | High | A local tool |

## Options

| | A reading mode (a setting) | Trim screen by screen | Rules for the whole app |
|---|---|---|---|
| Helps people who never open Settings | No | Yes | Yes |
| Consistent across screens | Yes | No | Yes |
| Two designs to keep working | Yes | No | No |

## Verdict

**Rules for the whole app, which every screen follows:**

1. **Say it once.** A dot shows the state; the word is written only when something needs a look (Starting, Failed…). Running is the green dot and a live address; off is neither. Screen readers always hear the state.
2. **Colour means state.** Green (`#3dd68c` dark, `#10804a` light) is for "alive" and for the one main action of a view. Amber and red only carry state. Everything else is a neutral grey.
3. **Details on demand.** Steps, output and actions show when a worktree is opened. Row buttons appear on hover or focus; touch screens show them all.
4. **Text that is easy to read.** Inter at 14 px, Geist Mono for addresses and commands, nothing below 12 px, no capitals for labels, no tight letter spacing. Both fonts are bundled.
5. **A project shows its own icon,** its favicon or logo from where frameworks keep them, else its initials in grey. Only image files under 512 KB are read, and an SVG never runs scripts.
6. **Plain CSS** with custom properties, and `light-dark()` pairs for the two themes.

**Cost we accept:**

- Actions that appear on hover are one more movement for a mouse user who never noticed them.
- Fewer rows fit on a screen.
- About 245 KB of fonts in the binary.

**What would make us revisit it:** people asking where an action went (it should then stay visible), contrast or size complaints, or a screen where the folded details are needed every time.
