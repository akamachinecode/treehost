# Open questions

Decisions that are still pending. Each one becomes an ADR in [adr/](adr/README.md) once it is resolved, evaluated from first principles. The *starting proposal* is something to argue with, not a decision.

| # | Question | Starting proposal |
|---|---|---|
| Q1 | **Releases and updates.** Which packages, how they are signed, and how the app updates itself | Tauri's bundler and updater, with checksums signed in CI; no paid signing certificates at first |
| Q2 | **Windows processes.** Processes are ended with `taskkill /T`. Is a Job Object needed to never miss a child? | Try it on a real machine first |
| Q3 | **Port 443 on macOS and Windows.** It should need no permission on macOS; on Windows, something else may hold it | Confirm on real machines; the fallback port already covers a refusal |
| Q4 | **Terminals.** Some tools need an interactive terminal, and steps have none | Wait for a real case |
| Q5 | **Other machines over SSH.** The remote side would run the same service | After the first release, if still wanted |
| Q6 | **Recipes shared by a team.** Today a recipe is exported and applied by hand | An export committed in the repository, offered as the first proposal |
| Q7 | **Docker.** Show ports published by `docker ps` and Compose beside the project's steps | Read-only, later |
