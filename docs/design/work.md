# Work

The rules for tasks, relations and labels.

## `Task` [first]

**Definition.** A unit of work with a status, an optional assignee and an end.

**Attributes**

| Attribute | Required | Note |
| --- | --- | --- |
| `id` | yes | Permanent and unique. The program creates it, not the database. See [Names and text](text.md#permanent-identifiers-first). |
| `key` | yes | Visible name, such as `EMAIL-12`. It changes if the task moves to a different lane. |
| `title` | yes | |
| `lane`, `status` | yes | The status must belong to the lane. |
| `version` | yes | A value that prevents lost changes: the number of the last event that changed the task. See [R3](events.md#rules-for-all-changes) for the changes that count. |
| `origin` | yes | `internal` or `external`. It never changes. See [External content](external-content.md). |
| `created_by`, `created_at`, `updated_at` | yes | The server sets them. A take, a release and an assignment set `updated_at`, but do not change the `version`. |
| `description` | no | Markdown. |
| `description_origin` | with a description | `internal` or `external`. The server sets it with each new description. See [External content](external-content.md). |
| `assignee`, `assignee_session`, `taken_at` | no | The actor that must do the task, its session, and the start of the hold. See below. |
| `priority` | yes | `low`, `medium` (default), `high` or `urgent`. |
| `parent` | no | One parent task, in any lane. |
| `project`, `milestone` | no | One of each. Tasks from different lanes can have the same project. |
| `labels` | no | Many. |
| `due_at` | no | When the task must be complete. |
| `external_ref` | no | The identifier in the source system, such as an email message ID. |
| `metadata` | no | Keys and values that other programs use. See below. |

**Commands**

| Command | Effect |
| --- | --- |
| `create` | Adds a task in any status of the lane, such as Backlog. The caller names a status, or a type, as in `set_status`. Without them, the task gets the default status. The same command can add labels, relations, a parent, a project, metadata and artifacts, so other actors never see an incomplete task. See [Artifact](collaboration.md#artifact-first). |
| `update` | Changes the title, description, priority, `due_at`, parent, project, milestone or labels. |
| `take` | Assigns the task to the caller, but only if no one holds it. |
| `next` | Finds the best task that matches a filter, and takes it, in one atomic step. See below. |
| `release` | Removes the assignee, and with it any hold or reservation. It can carry a reason. |
| `assign` | Reserves the task for a named actor. The hold starts when that actor uses `take`. |
| `set_status` | Moves the task to a different status of the same lane. The caller names a status, or a type. A type selects the first status of that type, by position. The command can also release the task, if the caller has the right to release it. |
| `move_lane` | Moves the task to a different lane. |
| `set_metadata` | Sets or removes one or more metadata keys. |
| `redact` | Removes the content of a field from the store. See [Redaction](events.md#redaction). |

**Take and release**

1. `take` is one atomic operation. If two callers try at the same time, one succeeds and the other gets a refusal.
2. The holder is the actor and its session together. A task is **held** when it has a `taken_at` value.
3. The same actor and session can repeat `take` safely. The reply shows that it already held the task, because `taken_at` is still the start of the first hold.
4. If the caller gives no session, a second `take` gets a refusal, also for the same actor. Thus two agents without a session name cannot both succeed.
5. An orchestrator selects the session names of its subagents. If it gives two subagents the same session, it must coordinate them.
6. `assign` sets the assignee, but no session and no `taken_at`. Only that actor can then take the task. The first of its sessions to use `take` gets it. If the task was held, that hold ends.
7. `take` and `assign` refuse a closed task.
8. `release`, `assign` and a `set_status` that also releases name the assignee, session and `taken_at` that the caller expects. If one of them changed, the tracker refuses. Thus a late command cannot remove a newer hold.
9. A release also ends a reservation from `assign`. To reserve the task again, use `assign` again. Any session of the assigned actor can release the task, but it must [name the hold](command-line.md#expected-holder-first) of a different session. Thus a new session can continue after the old one stopped. A lane admin can release it too.
10. If a task is assigned to a different actor, only that actor or a lane admin can use `assign`.
11. A task that closes is always released. The caller does not need the right to release it.
12. A task is never assigned to a [deactivated actor](access.md#actor-first). The tracker releases all tasks of an actor when an admin deactivates it, and they keep their statuses. `assign` refuses a deactivated actor. The end of a grant releases nothing.
13. A hold has no time limit. Lists show how long each task is held, so a human can find an agent that stopped.

**Find the next task**

- `next` returns only open, unblocked tasks that no one holds and that have no open sub-tasks. Thus an agent gets a piece of the work, not its parent. The caller must have `work` on them.
- It ignores tasks that are assigned to other actors.
- It takes the task with the highest priority, and then the oldest. It ignores `due_at`. This is the default order of a [task list](queries.md#order-first), so a human can predict the result.
- It accepts some of the [filters](queries.md#queries-first) of a task list. Without a filter for status or type, it uses the type `todo`. With a filter, it can find tasks for review, or tasks in Execute.
- A released task keeps its status. If an agent stops in an `active` status, the default `next` does not find that task. Use a filter, or move the task to a `todo` status.

**A hold is a signal, not a lock.** Any actor with `work` can still change a task that a different actor holds. The task `version` prevents lost changes.

**Sub-tasks**

- A task can have any number of sub-tasks, at any depth. Loops are not permitted.
- A sub-task can be in a different lane from its parent.
- A parent cannot become `done` while it has open sub-tasks.
- If a caller cancels a parent, it must also choose to cancel its open sub-tasks. Otherwise the tracker refuses. This applies at all depths, and the caller must have `work` on each of these sub-tasks. Each one gets the first `canceled` status, by position, of its own lane. The tracker cancels the deepest ones first, so no event shows open work below closed work. This choice has no effect if the new status has a different type.
- When the number of open sub-tasks becomes zero, the tracker publishes `task.sub_tasks_closed` for the parent. The cause can also be a sub-task that got a different parent. The tracker does not move the parent. If a command cancels a parent and its sub-tasks, each of these parents gets the event too.
- Open sub-tasks do not stop other status changes of the parent. An actor can list them before it moves the parent.

**Project**

- To add a task to a project, the caller needs `work` on the project, and the usual access to the task.
- To remove a task from its project, access to the task is sufficient. This is also so for a project that the caller cannot read, and for a new project that replaces it.
- An [archived project](planning.md#project-first) refuses a new task. A command that names the project that the task already has changes nothing, so the tracker does not refuse it.

**Move to a different lane**

1. The task gets a new key. The old key continues to find the task.
2. The caller can select the new status. Otherwise the task gets the first status of the same type. If there is none, the task gets the default status. An archived status is never selected. The rules for a new status also apply here: for sub-tasks, a closed parent, blockers and holds. If the status type changes, the tracker also publishes `task.status_changed`. Thus a [filter](events.md#filters-first) for closed tasks finds the move.
3. The tracker removes labels that belong to the old lane. The labels of the workspace stay, and so do the parent, the sub-tasks, the relations and the project. The project stays also if it is archived, or if the readers of the new lane cannot read it.
4. The tracker releases the task if the assignee cannot work in the new lane. Otherwise a hold or a reservation stays.
5. The full history moves with the task. Thus readers of the new lane can read the old events. The events do not show them a [lane that they cannot read](access.md#grant-first), or the key that the task had there. The client warns the user before the move.
6. The caller needs `admin` on the old lane and `submit` on the new lane. Thus a deceived agent cannot show a private history to a different lane.
7. For private work, create a new task in the other lane, and do not move the old one.
8. A move to the lane that the task has changes nothing, so the client does not warn the user. The tracker refuses it with the code `already_in_lane` if the caller selects a different status, or a type that the status of the task does not have. Use `set_status` for that.

**Metadata**

Metadata lets another program keep structured data on a task. For example, a software factory can store a run identifier, a branch name or a pull request number. The tracker stores the data and never acts on it.

| Example key | Example value |
| --- | --- |
| `factory.run_id` | `run-0042` |
| `factory.branch` | `fix-login` |
| `github.pr_number` | `123` |

- **Keys.** A key contains the letters `a` to `z` in any case, digits, `.`, `_` and `-`. The case matters. A key has a prefix that names the program that owns it. The prefix is a convention, and the tracker does not control who uses it.
- **Values.** A value is text, a number, or true or false. A text obeys the rules for a [long text](text.md#text-that-the-tracker-refuses-first), so it cannot be empty. The number `1.0` is the same value as `1`, and the text `1` is a different one. The tracker refuses a very large number, because it cannot keep it exactly. It rounds a decimal with more than about 15 digits. To keep all digits, send the number as a text.
- **Limits.** A task has a maximum of 100 keys. A key has a maximum of 100 characters, and a value has a maximum of 4 KB. The limits are fixed.
- **One key at a time.** A change to one key does not affect the other keys. If one command changes many keys, all changes succeed or none do.
- **Conditional write.** A caller can set a key only if it is empty, or only if it still has an expected value. Thus a program can build its own claim or lock. The condition can also name a key that the command does not change. If one condition is false, the command changes nothing.
- **Version.** A metadata change does not change the task `version`. Thus a program does not cause the edit of an agent to fail. A caller can still give a `version` with a metadata change, and the tracker refuses an old one.
- **Queries.** A caller can find tasks by the exact value of a key.
- **Access.** Each actor that can read the task can read its metadata. A change needs `work`.
- **Move.** Metadata stays on the task when it moves to a different lane.

Metadata holds the current facts about a task. Do not use it for this data:

| Data | Use instead |
| --- | --- |
| Logs and transcripts | An `Artifact` |
| Frequent signals, such as progress or metrics | A separate store. Each metadata change adds a permanent event. |
| Many records for one task, such as five runs | One sub-task for each run, or the old values in the events |
| Secrets | A secret store. All readers of the task can see metadata. |

A link that humans need, such as a pull request, must also be an `Artifact`.

**Calculated values.** The tracker does not store these values as attributes that a user can set.

| Value | Meaning |
| --- | --- |
| Blocked | One or more open tasks have a `blocks` relation to this task. |
| Ready | The status type is `todo`, no one holds the task, it is not blocked, and it has no open sub-tasks. If the task is assigned, it is ready only for that actor. |
| Waits for review | The status type is `review`, and no one holds the task. |

An agent usually uses `next`, or it lists the ready tasks and then uses `take`. A reviewer does the same, with a filter for the type `review`.

**Lifecycle.** The diagram shows the usual path. Users can make other moves, unless a rule stops them.

```mermaid
stateDiagram-v2
    [*] --> todo : usual start
    [*] --> triage : from an importer
    [*] --> backlog
    triage --> backlog : accept
    triage --> todo : accept and plan
    triage --> canceled : decline
    backlog --> todo
    todo --> active : start
    active --> active : next step in the lane
    active --> review : ask for review
    review --> active : changes needed
    review --> done : accept
    active --> done : no review needed
    review --> canceled
    active --> canceled
    done --> active : reopen
    canceled --> backlog : reopen
```

## `Relation` [first]

- **Definition.** A typed link between two tasks. The tasks can be in different lanes.
- **Types**

| Type | Meaning | Inverse view |
| --- | --- | --- |
| `blocks` | The target cannot sensibly start before the source closes. | blocked by |
| `duplicates` | The source is the same work as the target. | duplicated by |
| `relates_to` | The tasks are connected. The direction has no meaning. | the same |
| `spawned_from` | The source was created because of the target. | spawned |
| `mentions` | The text of the source names the target. The tracker makes this relation. | mentioned by |

- **Commands.** `add`, `remove`. They do not apply to `mentions`.
- **Constraints.** A task cannot relate to itself. A pair has a maximum of one relation of each type, in any direction. A second one in the same direction changes nothing. The tracker refuses one in the other direction, except for `relates_to`, which has none, and `mentions`. Two tasks can mention each other. `blocks` relations cannot make a loop.
- **Note.** `blocks` gives information. It does not prevent a status change. The tracker publishes `task.blocked` when a task gets its first open blocker. It publishes `task.unblocked` when no open blocker remains. The cause can be a status change or a change to the relations.

**Mentions**

A user writes `#EMAIL-12` in the description or a comment of a task. [Names and text](text.md#mentions-in-text-first) gives the exact form. The tracker then adds a `mentions` relation from that task to `EMAIL-12`. For example, a coordinating agent can keep one task that mentions tasks in many lanes. It needs no `work` in those lanes.

1. Many mentions of the same task, in the description and in all comments, make only one relation.
2. The tracker updates the relations in the same transaction as the text. When the last mention goes, the relation goes. The author of the text causes the events of the relation. Thus a new text adds relations only for its own mentions, and never for a key in an older text.
3. **A user sees the relation only if the user can read both tasks.** This also applies to its events. For all other users, the relation does not exist. No reply or count shows it.
4. The text itself does not change. A reader of the source task still sees the characters `#HR-5`, but not whether that task exists.
5. The author does not need access to the mentioned task. The reply never tells the author whether the tracker found it.
6. The relation uses the permanent `id`. Thus it continues to operate when a task moves and gets a new key.
7. The tracker ignores a key that does not exist, a task that mentions itself, and text in Markdown code.
8. External text makes no mentions. Otherwise an email could connect itself to internal tasks. The `description_origin` of the task or the `origin` of the comment decides. If an external actor replaces the description of an internal task, the mentions of the old description go. If an internal actor then writes a new description, that one makes mentions again.
9. A mention gives no access, does not block a task, and does not change the `version` of either task.

Sub-tasks, relations and mentions together make a graph of tasks. One query returns all direct links of a task. A client repeats it to follow the graph. For a task that the caller cannot read, it shows only the key and whether the task is open. The parent has the name `sub_task_of`, and a sub-task has the name `parent_of`. `update` changes the parent, and the commands of `Relation` do not accept these names.

## `Label` [first]

- **Definition.** A word that classifies tasks, such as `invoice`.
- **Attributes.** `name`, `color`, `description`, and a scope: the workspace or one lane.
- **Commands.** `create`, `update`, `archive`, `restore`, `redact`.
- **Constraints.** The name is unique in its scope, and a lane label cannot have the name of a workspace label. See [Unique names](text.md#unique-names-first). A lane label applies only to tasks of that lane. Labels do not control access. A command that names an unknown label is refused, so a spelling mistake does not become a label.
- **Scope.** The scope of a label never changes.
- **Archived labels.** `update` also operates on an archived label. Thus a user can give it a different name, and use the old name for a new label.
- **Archived labels on tasks.** An archived label stays on its tasks, and a command can remove it. A task without the label cannot get it. If a command adds it to a task that has it, nothing changes.

## Why the model has this form

- **Two identities.** The permanent `id` lets the visible key change when a task moves.
- **`take` is not an update.** An assignment update lets the second agent replace the first. `take` refuses.
- **`release` names the holder.** Two sessions can try to replace an agent that stopped. Without the name, the second one removes the hold of the first.
- **A mention is a relation, not a new object.** A relation already connects two tasks one time for each type. Thus one list contains all links of a task.
- **Metadata has no fixed structure.** Other programs can extend a task, and the tracker does not need to know their concepts.
- **Each task has a priority.** With a value `none`, a task that someone marked `low` could come before all tasks that no one marked. A new task is `medium`, so `low` always means less important than usual.
- **Ready is calculated.** A stored value can disagree with the blockers. A calculated value cannot.
