# Contributing to Treehost

Thanks for helping! Treehost gives every git worktree an address that always works. It is in **early development**. Useful contributions right now:

- trying it on your own projects, on macOS and Windows above all, and reporting what it gets wrong;
- new [field notes](docs/field-notes.md): a dev server, framework or setup that does not start from the proposed recipe, and what fixed it;
- comments on the [open questions](docs/open-questions.md).

## Setup

```sh
mise install          # Node and pnpm; Rust comes from rust-toolchain.toml through rustup
mise run test         # Rust and UI tests, end-to-end tests of the binary included
mise run lint         # rustfmt and clippy
mise run e2e          # the UI against the real service, with Playwright
```

The first `mise run e2e` needs a browser: `pnpm -C ui exec playwright install chromium-headless-shell`.

To run a development copy beside an installed one, give it its own data folder and port:

```sh
TREEHOST_HOME=/tmp/treehost-dev ./target/debug/treehost service --port 17481
```

## Decisions

Every significant technical decision is an ADR in [docs/adr](docs/adr/README.md). Read the relevant ADR before proposing a change to it. To change an accepted decision, open an issue first; if it is agreed, a new ADR supersedes the old one.

## Rules

- **Everything is public and in English.** Never include names of clients, employers, private projects, hostnames or personal paths. Use generic examples (`web`, `api`, `my-monorepo`).
- **PR titles follow [Conventional Commits](https://www.conventionalcommits.org/)** (`feat(proxy): …`, `fix(ui): …`, `docs: …`). PRs are squash-merged, so the title becomes the commit.
- **Sign off every commit** (`git commit -s`): it certifies the [Developer Certificate of Origin](https://developercertificate.org/). The project is licensed under [Apache-2.0](LICENSE); there is no CLA.
- Keep PRs focused. Discuss larger changes in an issue first.
