# Domain docs

This repository has one context.

| Before you | Read |
| --- | --- |
| Name anything: a type, a test, an issue, an error | `GLOSSARY.md`. Use its terms, and none that it lists under _Avoid_. |
| Build or change behaviour | The file for that concern in `docs/design/`. Its rules are authoritative. |
| Choose an approach that crosses modules or crates | `docs/adr/`, and "Decisions that changed" in `docs/design/scope.md` |
| Plan work | `docs/first-version.md`: the build order and the checks for each step |

- If a concept is not in the glossary, either use an existing term or note the gap for `/domain-modeling`.
- If code must differ from a rule in `docs/design/`, change the rule in the same commit.
- If your output contradicts an ADR, say so: _Contradicts ADR-0002 (current state is the source of truth), but worth reopening because…_
