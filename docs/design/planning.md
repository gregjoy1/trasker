# Planning

The rules for projects and milestones.

## `Project` [first]

- **Definition.** An outcome that needs many tasks and has an end. A project can include tasks from many lanes.
- **Attributes.** `name`, `description`, `status`, `target_at`.
- **Relationships.** 0..n `Task`, 0..n `Milestone`, 0..n `Artifact`.
- **Commands.** `create`, `update`, `set_status`, `archive`, `restore`, `redact`.
- **Constraints.** The name is [unique in the workspace](text.md#unique-names-first). A task has a maximum of one project. Users cannot add tasks to an archived project. All other changes still operate. A project does not complete automatically.
- **Lifecycle.** `planned` → `active` → `done` or `canceled`. These statuses are fixed. A new project is `planned`. A person can move it from each status to each other one, for example to correct a mistake.
- **Shared knowledge.** Put research that many tasks need on the project, as an artifact.

## `Milestone` [later]

- **Definition.** An ordered stage in one project.
- **Attributes.** `name`, `position`, `target_at`.
- **Relationships.** Exactly 1 `Project`, 0..n `Task`.
- **Commands.** `create`, `update`, `reorder`, `archive`, `restore`.
- **Constraints.** The milestone of a task must belong to the project of the task. If the project changes, the tracker removes the milestone.
- **Calculated value.** A milestone is complete when it has tasks and all of them are closed.

## Why the model has this form

- **Lane and project are different.** A lane shows what kind of work it is, and never ends. A project shows why the work occurs, and ends.
- **A milestone is not a label.** It has an order, a date and a completion state. A label has none of these.
