# Use trasker with the agent skills

How the [skills by Matt Pocock](https://github.com/mattpocock/skills) use `trasker` as their tracker. Use this file as the start of `docs/agents/issue-tracker.md` when this repository moves its own work into `trasker`.

A review on 2026-12-26 compared the skill files with the model. The skills fit, and the model needs no new object. No one has tested this.

## Task structure

```
Feature task (description = the spec)
|- Map task (label wayfinder:map)
|  |- research, grilling, prototype and other decision tasks
|- Build tasks (from to-tickets)
```

- The map is a separate task, because Wayfinder closes a ticket before it adds the tickets that the answer reveals. The open map shows that planning is not complete.
- The map can close when it has no open sub-tasks, its "Not yet specified" section is empty, and the user agrees.
- `to-spec` writes the spec into the description of the feature task, if that task exists.
- For small work, do not make a map. Put the planning tasks directly below the feature task.
- Move the feature task to Execute only when its map and all other planning tasks are closed. The tracker does not enforce this.

## Rules

The [guide](guide.md) gives the general habits, such as taking a task before the work starts. The skills do not say them, so each agent must read the guide. The rules below are only for this workflow.

| Subject | Rule |
| --- | --- |
| Sessions | A new session can release a task of a session that stopped. |
| Work for agents | Build agents take only ready tasks with the label `ready-for-agent`. Wayfinder tasks never have this label, because some need a human. |
| Status | New tasks start in Todo. Give a different status if an agent must not take the task yet. |
| Many build tasks | Close each task when its work is merged into the integration branch. The `implement-spec` skill closes them only at the end. |
| Wayfinder answers | Add the answer as a comment, close the task as `done`, and add a line to the map. Use `canceled` for a task that is out of scope. |
| Grilling | Ask in the live conversation and record the result on the task. Use questions in `trasker` if the human is not present. |
| Missing information | Add a "Needs Info" status with the type `triage`. |
| Pull requests | A merge does not close a task. Close it manually or with a listener command. |

- The glossary, decision records and code stay in the repository. `trasker` only points to them.
- A visual view of the available tasks comes with a later user interface. Use a command line list first.
