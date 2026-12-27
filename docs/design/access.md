# Identity & Access

The rules for workspaces, actors, tokens, roles and grants.

## `Workspace` [first]

- **Definition.** The full contents of one store. A server serves one workspace. Later, many servers can serve the same one. See [Many servers](later.md#many-servers-behind-a-load-balancer-later).
- **Attributes.** `id`, `name`.
- **Commands.** `initialize`, `update`.
- **Initialize.** `trasker-server init` makes a new workspace. See [Make a workspace](running.md#make-a-workspace).
- **Name.** The name is only for display, and `update` changes it. A new name changes no file. See [Workspace names](running.md#client-configuration).
- **Constraints.** A store has exactly one workspace. To serve two workspaces, run two servers.

## `Actor` [first]

- **Definition.** A user of the tracker. Each user is an actor, and the same rules apply to all.
- **Attributes.** `id`, `handle`, `display_name`, `kind`, `origin`, `state`.
- **Kinds.** `human`, `agent` or `system`. The kind is a label. It gives no access and changes no rule. It selects only the first grants of a new actor and the usual kind of its tokens.
- **Origin.** The usual value is `internal`. Set `external` for an importer. Then the tracker marks everything that this actor creates as external, also a new actor. An internal actor can also mark one object as external, for example when it pastes an email. No one can change the mark to `internal`.
- **System.** The `system` actor is the tracker itself. It has no token. It causes the calculated events and the events of [offline commands](running.md#offline-commands).
- **Commands.** `create`, `update`, `deactivate`, `reactivate`, `redact`.
- **Constraints.** The [handle](text.md#handles-first) is unique and cannot change. `actor create` says so. A deactivated actor stays in the history, and its tokens do not operate. The `system` actor cannot be deactivated.
- **Last admin.** The tracker refuses a command that would leave no usable workspace admin, with the code `last_one`. A usable admin is an active actor that has `admin` on the workspace and a token that operates. This one rule applies to `grant revoke`, `actor deactivate` and `token revoke`. A token that expires later counts until then.
- **Deactivate.** All tokens of the actor stop from the next command. The same command [releases](work.md#task-first) each task that the actor holds or that is reserved for it, in all lanes. Thus no task waits for an actor that cannot work. This release needs no other access. The actor keeps its grants and its tokens. `reactivate` makes the tokens and grants operate again, except those that were revoked or expired. It gives no task back. Each release has the reason `assignee deactivated`, which [all readers of the task see](events.md#event-first). Thus they learn that this actor was deactivated then. They still cannot read its `state` or its events. A repeat of either command changes nothing.
- **Sessions.** A command can carry a free-text `session` name. The tracker records it on the event. It can separate subagents that share one actor. The orchestrator selects it. The caller supplies it, so it is not proof of identity.

## `Token` [first]

- **Definition.** A secret that proves which actor sends a command.
- **Attributes.** `name`, `actor`, `kind`, `created_at`, `expires_at`, `revoked_at`.
- **Commands.** `create`, `revoke`, `redact`.
- **Constraints.** The tracker shows the secret one time and stores only a hash of it. The command line can [save it](running.md#identity) and not print it.
- **Name.** It is optional, and tells the tokens of an actor apart. The usual name is that of the kind, `human` or `agent`. It is not unique, so `revoke` needs the `id` of the token.
- **Kind.** Each token is for `human` or `agent` use. The usual value is the kind of its actor. An admin can select the other one. Thus a human can also have a token for an agent that works in the name of that human. The kind cannot change.
- **Effect of the kind.** Each event records the token and its kind. Thus the history shows if a human or an agent used the actor. The kind is a label, as for an actor, and it does not limit access. Give an agent its own actor if it needs less access.
- **Time limit.** `create` accepts an optional `expires_at`. The token does not operate from that time. Without it, only `revoke` stops the token.
- **Revoke.** The token does not operate from the next command, also for a command that already waits. No one can start it again. A second `revoke` changes nothing.
- **Last admin token.** The tracker refuses to revoke the last token of the [last admin](#actor-first). Make a new token first.
- **Usable.** A reply says in `is_usable` if the token operates now: it is not expired or revoked, and its actor is active.
- **Lost token.** An admin makes a new token for any other actor. If the admin token itself is lost, `trasker-server reset-token` replaces it. This offline command needs access to the data directory. See [Reset a lost admin token](running.md#reset-a-lost-admin-token-first).

## `Role` [later]

- **Definition.** A named set of grants, such as Support, Accounting or HR.
- **Attributes.** `name`, `description`.
- **Relationships.** 0..n `Grant`, 0..n `Actor`. An actor can have many roles.
- **Commands.** `create`, `update`, `assign`, `unassign`, `archive`, `restore`.
- **Constraints.** The name is unique. A change to a role applies immediately to all its actors. An archived role gives no access.

A lane can represent a department. Roles then show who can see it:

| Role | Example grants |
| --- | --- |
| Support | `work` on the Support lane. It cannot see Accounting. |
| HR | `read` on the workspace, thus on all lanes. |
| Email triage | `work` on the Email lane, but only in the Triage status. |

## `Grant` [first]

- **Definition.** A permission level in one scope. It belongs to exactly one `Actor`, or later to one `Role`.
- **Attributes.** `actor`, `level`, `scope`, `revoked`.
- **Commands.** `give`, `revoke`.
- **Give.** The caller always names the scope: one lane, or the whole workspace. No default selects it, so that no one gives access by mistake. If the actor already has a grant with the same level and scope, nothing changes. A different level in the same scope is a second grant.
- **Revoke.** A revoked grant gives no access, and lists do not show it. It never operates again: a new `give` makes a new grant.
- **Constraints.** The `system` actor has no token, so it can have no grants. The tracker refuses to revoke the grant of the [last admin](#actor-first).

**Levels**

| Level | Permits |
| --- | --- |
| `submit` | Create tasks only, also with artifacts. The caller gets the new key, but cannot read the lane. |
| `read` | Read objects and events. |
| `comment` | `read`, plus add comments, questions and answers. |
| `work` | `comment` and `submit`, plus change tasks, relations and artifacts. A new question with artifacts needs it too. |
| `admin` | `work`, plus change the setup and the grants of the scope. |

**Scopes**

| Scope | Covers | Version |
| --- | --- | --- |
| `workspace` | Everything | [first] |
| `lane` | One lane and its tasks | [first] |
| `lane` with statuses | The tasks of one lane that are in the named statuses. It does not permit `admin`. | [later] |
| `project` | One project, its milestones and its artifacts. It does not cover the tasks, which their lanes control. | [first] |
| `task` | One task and all its sub-tasks | [later] |

**First grants**
- `trasker-server init` creates one human with `admin` on the workspace, and one agent. Each has its own token. `trasker init` gives this agent `work` on each lane that it makes. The agent has no project grant. An admin adds one for each project that the agent needs.
- Each other new human gets `work` on the workspace. An admin can replace this with smaller grants.
- Each other new agent gets no grants. An admin must add them.
- If an actor has no grants, each reply [tells it so](api.md#replies-first). Otherwise an empty list looks like a fault.
- Later, the workspace can have settings, such as a default role for each kind.

**Access rules**
1. An actor gets the sum of its grants. No grant removes access.
2. An object that the actor cannot read looks as if it does not exist. See [Hidden objects](errors.md#hidden-objects-first).
3. If a linked task is not readable, the tracker shows only its key and whether it is open. It does not show a `mentions` relation at all. For a project that is not readable, it [shows nothing](#grant-first).
4. A `mentions` relation needs only the right to write the text. Each other relation needs `work` on one of the two tasks and `read` on the other. In `create`, the right to create the new task is sufficient for its own side. A `blocks` relation always needs `work` on the blocked task. To remove a relation, `work` on one side is sufficient, also if the caller cannot read the other task.
5. A new sub-task needs `work` on the parent and `submit` in the lane of the sub-task. To give a task a different parent, the caller needs `work` on the task and on the new parent.
6. A new assignee must have `work` on the task.
7. Only a workspace admin can redact, make or list snapshots, or manage actors, grants of the workspace and tokens.
8. An actor needs `work` on a project to add a task to it. To remove a task from a project, `work` on the task is sufficient.
9. If an admin removes a grant, access stops immediately, also for a holder. The task stays assigned until a release. Only a [deactivation](#actor-first) releases the tasks of an actor.
10. If a token is revoked or an actor is deactivated, the server also closes its open event streams.

**Who can read and create other objects**

The same rules apply to an object and to its events.

| Object | Who can read it | Who can create or change it |
| --- | --- | --- |
| Handle, display name and kind of an actor | Each actor with a token | Workspace admin |
| Other data and events of an actor | The actor and workspace admins. The [release of a task](#actor-first) shows a deactivation to the readers of the task. | Workspace admin |
| Name of the workspace, and labels of the workspace | Each actor with a token | Workspace admin |
| `Lane`, `Status` and the labels of a lane | `read` on the lane. `submit` shows only the lane name, key and statuses. | `admin` on the lane. A new lane needs `admin` on the workspace. |
| `Relation` of the type `mentions` | `read` on the current lanes of both tasks | The tracker |
| Event of a relation | `read` on the current lanes of both tasks | The tracker |
| `Task`, `Comment`, other relations, and artifacts of a task | `read` on the current lane of the task | See the levels and rules above |
| `Project` and its artifacts | `read` on the project or the workspace | `work` on the project. A new project needs `work` on the workspace. |
| `Grant` | The actor that has it, and admins of its scope | Admin of its scope |
| `Token` (never the secret) | The actor that has it, and workspace admins | Workspace admin |
| `Subscription` | Its owner and workspace admins | Its owner |

A change in an [archived lane](flow.md#lane-first) is refused also for its admin. But the admin can still give and revoke the grants of the lane.

`submit` shows a part of a lane, but no event of it, because `lane.created` also contains the description. It also does not show the labels of the lane. Thus a caller with only `submit` can create a task with the labels of the workspace, and all other labels are unknown to it. An actor always knows the handles of the others, but not their events.

A relation event needs `read` on both tasks, because it contains the `id` of each one. The list of links shows no `id` of a hidden task.

A parent is different: `task.created` and `task.parent_changed` show its `id`, also to a caller that cannot read it. The `id` shows only that the parent exists.

A list of grants shows the grants of the caller, and those in each scope that it administers. After a revoke, the actor and these admins can still read the two events of the grant. The events have only the `id` of the lane or the project, but the grant itself shows the key or the name. Thus an actor that can no longer see the lane or the project finds the events, and the grant is hidden. `submit` on a project shows its name only here, in the grants of the actor.

An event names other objects only by their identifiers, never by their text. For example, `relation.added` does not contain the title of the other task. Thus an event does not show the text of an object that the reader cannot read.

**Hidden lanes in an event.** A reader of the current lane of a task sees the full history of the task: the contents, old texts, and each change of the status, the labels and the assignee. But the history does not say which lane the task was in, if the reader does not have `read` on that lane now.

- The reply [hides](api.md#form-of-an-event) the `id` of the lane, also in `lanes`, and the key that the task had there. For example, a task moves from ENG to HR and then to OPS. A reader of only OPS sees that the task moved two times, and sees the key `OPS-1`. It does not see `ENG-1`, `HR-1` or the two lanes.
- `submit` on the old lane is not sufficient, because it shows no task of the lane.
- The access at the time of the read decides. After a new grant, the reader sees the values. After a revoke, they are hidden again.
- All other values stay. The `id` of a status or a label of the old lane shows only that the object exists. A text that a person wrote does not change, also if it contains an old key.
- An event of a relation also hides the old lanes of its two tasks.
- An event of a grant always shows the `id` of its lane or its project. Otherwise the actor could not know which access it got or lost.
- An old key continues to find the task. Thus a reader that already knows `HR-1` can use it.

**Hidden projects of a task.** For a reader of a task that cannot read its project, the task looks like one without a project.

- `project` is `null` in the task and in a list. A filter for the project gives the error of a missing one.
- In `task.created` and `task.project_changed`, `project` is `null` in place of a hidden project. It is not `{"hidden": true}`, because that would show that there is a project. For example, a task goes from Launch to a hidden project. A reader of only Launch sees that the task went out of Launch.
- If the reader can read neither the old nor the new project, `task.project_changed` is not in its events.
- The `version` and `updated_at` of the task still change. Thus the reader can learn that something changed, but not what. A `version_conflict` also leaves out the change.
- As for a hidden lane, the access at the time of the read decides.

**Access by status [later]**
1. An actor with a grant for some statuses can move a task to any status of that lane. This is how it hands the task to the next actor.
2. The actor can create tasks only in the named statuses. For example, a mail importer can be limited to Triage.
3. After it moves a task out of the named statuses, the actor cannot read the task. If it holds the task, it keeps its access until the release.
4. While the task is in a readable status, the actor can read its full history.
5. A change of status can thus change who sees a task. This is intentional.

**Limit.** The server enforces the grants. A program that can open the data directory can read everything. For a firm limit, prevent access to the directory with a sandbox, or use a remote server.

## Why the model has this form

- **One type for humans and agents.** Access, assignment, comments and events operate the same way for both.
- **Roles come later.** Grants for each actor are sufficient for a small number of actors.
- **`submit` is a separate level.** An agent can send work to a lane and not see its contents.
- **Labels do not give access.** Otherwise, each user who can edit labels can change who sees a task.
