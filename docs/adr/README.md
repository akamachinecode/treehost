# Architecture Decision Records

Every significant technical decision is recorded here, so that anyone exploring or contributing to the project understands **why** it is built the way it is.

## How we decide

Every decision is evaluated from first principles, always with the same structure:

1. **What it physically has to do** in *this* app.
2. **Criteria** that actually matter here, and how much each one weighs.
3. **Options** compared against those criteria, with evidence: maintenance status, dependencies, measurements.
4. **Verdict**, the **cost we accept**, and **what would make us revisit it**.

Accepted ADRs are not rewritten. A decision that changes gets a new ADR that supersedes the old one.

## Index

| ADR | Decision | Status |
|---|---|---|
| [0001](0001-worktree-previews.md) | Every worktree gets an address that always works, from one recipe per project | Accepted |
| [0002](0002-rust-and-tauri.md) | Rust for the service and the CLI, Tauri for the desktop app, React for the UI | Accepted |
| [0003](0003-calm-interface.md) | Calm by default: each fact once, colour only for state, details on demand | Accepted, amended by 0004 |
| [0004](0004-the-desk.md) | The desk: branches that want a look, each with its picture | Accepted |

The first commits of this repository were made while Treehost was a branch of [Portplane](https://github.com/akamachinecode/portplane). They call ADR-0001 and ADR-0002 "ADR-0033" and "ADR-0034", their numbers there.
