# Issue tracker: local Markdown

Issues and specs for this repository are Markdown files in `.scratch/`. Git ignores that directory, because the repository is public. A different worktree does not have it, so read and write the copy in the main checkout: `$(git rev-parse --path-format=absolute --git-common-dir)/../.scratch`. After build step 6, a `trasker` workspace replaces them. `docs/first-version.md` "Move this project into `trasker`" gives the steps.

## Conventions

- One feature for each directory: `.scratch/<feature-slug>/`
- The spec is `.scratch/<feature-slug>/spec.md`
- Each implementation issue is one file: `.scratch/<feature-slug>/issues/<NN>-<slug>.md`, numbered from `01`
- A `Status:` line near the top records the state: `needs-info`, `ready-for-agent`, `ready-for-human`, `claimed`, `done` or `wontfix`
- A `Blocked by: NN, NN` line names the issues that must be `done` first
- Comments go at the bottom of the file, under a `## Comments` heading

## When a skill says "publish to the issue tracker"

Create a file under `.scratch/<feature-slug>/`.

## When a skill says "fetch the relevant ticket"

Read the file at the given path. The user usually gives the path or the number.

## Wayfinding operations

`/wayfinder` uses these. The **map** is a file with one **child** file for each ticket.

- **Map**: `.scratch/<effort>/map.md`
- **Child ticket**: `.scratch/<effort>/issues/NN-<slug>.md`, numbered from `01`, with the question in the body. A `Type:` line records the ticket type (`research`, `prototype`, `grilling` or `task`). A `Status:` line records `open`, `claimed` or `resolved`.
- **Blocking**: a `Blocked by: NN, NN` line near the top. A ticket is unblocked when every file it lists is `resolved`.
- **Frontier**: the files in `.scratch/<effort>/issues/` that are open and unblocked. The lowest number wins.
- **Claim**: set `Status: claimed` and save before any work.
- **Resolve**: add the answer under an `## Answer` heading and set `Status: resolved`. Then add a summary and a link under `## Decisions so far` in `map.md`.
