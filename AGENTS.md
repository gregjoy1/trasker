## Commands

Run `make setup` once per clone. It enables the git hooks in `.githooks/`.

- `make fmt`: format all code. Run it before you commit.
- `make check`: check format, clippy, tests, docs, unused dependencies and crate layers. Run it before you hand off work; the pre-push hook and CI run it too.
- `make check-slow`: check the time target with 100,000 tasks, and run the long random and kill tests, in a release build. It needs a few minutes. Run it after a change to a query, an index or the write thread. CI runs it after each merge, and a release needs it.
- `make sample NAME=busy`: try a development build. It makes a throwaway workspace with invented data and starts its server. Run the `source` command that it prints in each shell that uses the sample. `NAME=new` gives an empty lane, and `NAME=large` gives 100,000 tasks. A second run makes the sample again.

When a hook fails, fix the cause and commit again. Never use `--no-verify`.

## Code

- `trasker-domain` decides every rule. It takes times, identifiers and facts as arguments. `docs/design/architecture.md` gives the layers and the steps of a command.
- Return a specific error type. Lints refuse `unwrap`, `expect` and `panic!` outside tests.
- Run a development build only on a throwaway workspace, with its own configuration files. `make sample` makes one. The `trasker` workspace holds the real work of this project and gets new versions only from a release. A development build could upgrade its store, and the released program then refuses to open it.
- To silence a lint, use `#[expect(lint, reason = "...")]` on the smallest item.
- In a module that handles operations, objects or events, add `#![warn(clippy::wildcard_enum_match_arm)]`, so that a new case does not compile until the module handles it.

## Agent skills

### Issue tracker

Issues live as local Markdown files under `.scratch/<feature>/`. See `docs/agents/issue-tracker.md`.

### Domain docs

Single-context: `GLOSSARY.md`, `docs/design/` and `docs/adr/`. See `docs/agents/domain.md` before you name or change domain behaviour.
