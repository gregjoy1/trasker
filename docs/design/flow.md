# Flow

The rules for lanes and statuses.

## `Lane` [first]

**Definition.** A permanent area of work with its own workflow, such as Email, Finance or one code repository.

**Attributes.** `name`, `key`, `description`, `default_status`.

**Relationships.** 1..n `Status`, 0..n `Task`, 0..n `Label`.

**Commands.** `create`, `update`, `archive`, `restore`, `redact`.

**Constraints**
- The key is one word of 2 to 10 characters: uppercase letters and digits. It starts with a letter. It has no hyphen, because a hyphen comes before the task number.
- The command line accepts a key in uppercase or lowercase. Thus `web-12` finds `WEB-12`.
- The key is unique and cannot change. The tracker never uses a key or a task number again.
- A lane must have one or more statuses for open tasks, one or more `done` statuses, and one or more `canceled` statuses.
- The default status must be open, and it cannot be archived.
- `update` changes the name, the description and the default status.
- A lane with open tasks cannot be archived.
- An archived lane is read-only, except for `restore` and `redact`. This also applies to its statuses, its labels and its tasks. Its old data stays readable.

**What an archive refuses.** In an archived lane, the tracker refuses each command that needs more than `read` there. Only `restore`, `redact` and the commands for [grants](access.md#grant-first) still operate.

- An admin of the lane can still give and revoke its grants, because they control who can read the old data. A grant of `work` gives only `read` there until a `restore`.
- `next` refuses an archived lane that the caller names.
- A sub-task cannot get a parent in an archived lane, because it needs `work` on the parent.
- A task of a different lane can still have a [relation](work.md#relation-first) to a task in an archived lane, if `work` on the first task is sufficient. A mention needs no `work` on the mentioned task, so it also operates.
- A second `create` with the [`external_ref`](events.md#rules-for-all-changes) of a task that exists changes nothing. Thus it also succeeds in an archived lane.

**Default setup.** A new lane gets Triage, Backlog, Todo, In Progress, In Review, Done and Canceled. Todo is the default status, so agents find new tasks immediately. A task can go to Done without a review.

A lane can have a different default status. A program that imports external work, such as email, must name the Triage status when it creates a task.

**Work between lanes.** Work can go to a different lane in three ways:

1. **Create a task there.** Add `spawned_from` to show the cause.
2. **Comment on a task there,** so that a different agent can read it.
3. **Create a sub-task there,** so that the parent waits for it.

## `Status` [first]

**Definition.** A step in the workflow of one lane.

**Attributes.** `name`, `type`, `position`, `color`, `description`.

**Types**

| Type | Meaning | Open or closed |
| --- | --- | --- |
| `triage` | New, and not reviewed | Open |
| `backlog` | Accepted, but not planned | Open |
| `todo` | Planned, and waits for an actor | Open |
| `active` | In work. A lane can have many, such as Planning and Execute. | Open |
| `review` | The work is ready, and waits for a check by a different actor. Optional in each lane. | Open |
| `done` | Completed | Closed |
| `canceled` | Stopped, declined or duplicate | Closed |

**Commands.** `create`, `update`, `reorder`, `archive`, `restore`, `redact`.

**Constraints**
- The name is unique in the lane. See [Unique names](text.md#unique-names-first). The type cannot change after creation.
- A new status is the last one of its lane. `reorder` moves it.
- `reorder` changes all positions in one command. The caller gives the complete order: each status of the lane that is not archived, exactly one time. Otherwise the tracker refuses, so that no one moves a status that they did not see. The archived ones come after the others, in their old order.
- A status with open tasks cannot be archived. Move the tasks first.
- The default status, and the last status with the type `done` or `canceled`, cannot be archived. The default status is open, so each lane also keeps an open one.
- An archived status stays on its closed tasks, and a [filter](queries.md#queries-first) still finds it. No task can move to it or start in it, and it cannot become the default status. A type never selects it. It keeps its name, and `update` can still change it.

**Review.** The tracker does not enforce a review. Each team decides who reviews a task and what proof it needs.
- An actor with `work` can move its own task to `done`.
- A reviewer can add proof as an artifact, such as a test report.
- An agent can ask a human a question and wait for the answer before it continues.

## Why the model has this form

- **Free names, fixed types.** Each lane uses its own words. Agents and queries use the type, so they operate in all lanes.
- **Review is a type.** A reviewer can find waiting work in all lanes. Planning and Execute are only names, because the two mean that an actor does the work.
- **Triage is a status.** A new email is a task immediately, and its history starts at the first moment.
- **The tracker does not move tasks.** A program or agent that reads the event decides the next step. This keeps workflow logic out of the tracker.
