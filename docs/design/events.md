# Events

The rules for events, subscriptions and every write. R1 to R9 are here.

## `Event` [first]

**Definition.** A permanent record of one change.

**Attributes**

| Attribute | Note |
| --- | --- |
| `format_version` | The version of the event format. See [Upgrades](storage.md#upgrades-first). |
| `number` | Position in the log. It always increases. Numbers can have gaps. |
| `id` | Permanent and unique. Consumers use it to find repeats. |
| `occurred_at` | When the change occurred. The server sets it. |
| `actor`, `session` | Who caused the change. |
| `token`, `token_kind` | The identifier of the token, and `human` or `agent`. Never the secret. The server sets both. They are empty for the `system` actor and offline commands. |
| `type` | Such as `task.lane_changed`. |
| `subject` | The object that changed. |
| `lanes` | The lanes that the change concerns. A lane move has two. Filters use this value. It does not control access. The reply [hides a lane](access.md#grant-first) that the caller cannot read. |
| `changes` | Old and new values. They are complete, so a reader can build the current state from the events. For a status, they also give the old and new status type. |
| `caused_by` | Optional. The event that made the caller act. The listener and the command line set it automatically. |
| `request_id` | Optional. The caller supplies it to make a retry safe. See R8. |

`caused_by` lets a user follow one email through many lanes. It also helps a consumer find loops, in which two agents react to each other.

**Event types**

| Subject | Events |
| --- | --- |
| Task content | `task.created`, `task.updated`, `task.labels_changed`, `task.metadata_changed`, `task.parent_changed`, `task.project_changed`, `task.milestone_changed` [later] |
| Task flow | `task.status_changed`, `task.lane_changed` |
| Task assignment | `task.taken`, `task.released`, `task.assigned` |
| Task, calculated | `task.blocked`, `task.unblocked`, `task.sub_tasks_closed` |
| `Relation` | `relation.added`, `relation.removed` |
| `Comment` | `comment.added`, `comment.edited`, `comment.mentioned` |
| Question | `question.asked`, `question.replied`, `question.answered`, `question.withdrawn` |
| `Artifact` | `artifact.added`, `artifact.archived`, `artifact.restored` |
| `Lane`, `Status`, `Label`, `Project`, `Milestone` [later] | `created`, `updated`, `archived`, `restored` for each. `Project` also has `project.status_changed`. |
| `Workspace` | `workspace.initialized`, `workspace.updated` |
| `Actor` | `actor.created`, `actor.updated`, `actor.deactivated`, `actor.reactivated` |
| `Role` [later] | `role.created`, `role.updated`, `role.assigned`, `role.unassigned`, `role.archived`, `role.restored` |
| `Token` | `token.created`, `token.revoked`. They never contain the secret or its hash. |
| `Grant` | `grant.given`, `grant.revoked` |
| `Subscription` | `subscription.created`, `subscription.updated`, `subscription.removed` |
| Removed text | `redacted` for each object, such as `task.redacted` or `lane.redacted` |

A `reorder` of statuses gives one `status.updated`, with the old and the new `position`, for each status whose position changed. The events of one command can show two statuses with the same position until the last one.

`task.lane_changed` has the old and the new lane and key. The stored event always has both. A reply [hides](access.md#grant-first) the lane and the key of each side that the caller cannot read. The new status is in exactly one event:

- If the status type stays the same, `task.lane_changed` has the old and the new status.
- If the type changes, `task.status_changed` comes after `task.lane_changed` and has them.

The other events of a move come after `task.lane_changed`, and name only the new lane in `lanes`: `task.labels_changed`, `task.status_changed` and `task.released`. The sub-tasks that the command cancels come before all of these.

`task.project_changed` has the old and the new project, or `null`. A reader that [cannot read a project](access.md#grant-first) sees `null` in its place. If only `null` remains on both sides, the reader does not get the event.

`grant.revoked` has the old actor, level and scope, and no new values. Thus a reader learns which access ended without `grant.given`.

The subject of `comment.mentioned` is the comment, and `changes` has the mentioned `actor`. It comes directly after the `comment.added`, `comment.edited` or `question.asked` that causes it, and has the same actor.

The subject of each question event is the question, not the reply. A question has the `id` of its comment.

- A new question gives only `question.asked`, with all values of the comment, the asked actor and the session. It gives no `comment.added`, so a reader that wants each new text needs both types.
- A reply to a question gives `comment.added` with the reply as its subject, and `question.replied` after the events of its mentions. This event has `last_reply`, with the old and the new `id`. It comes for each reply, also after `comment reply`.
- `question.answered` has the `answer`, with the old and the new `id`. For the first answer, the old one is `null`, and the event also has the `state`, from `open` to `answered`. For `reply` with `accept`, it is the last event of the command.
- `question.withdrawn` has the `state`, from `open` to `withdrawn`.
- An edit of a question or a reply gives `comment.edited`.

The `system` actor causes the calculated events and the events of [offline commands](running.md#offline-commands). For a calculated event, `caused_by` is the event that started the calculation. It has no `session` or `request_id`, because the event in `caused_by` has them.

`task.released` is a calculated event if a deactivation causes it. After `actor.deactivated`, each task of the actor gets one `task.released`. Its actor is `system`, its `caused_by` is the `actor.deactivated` event, and its reason is `assignee deactivated`. In all other cases, the caller causes `task.released`.

Only the actor and the workspace admins can read `actor.deactivated`. A different reader of the task sees the release with its reason, and only the identifier in `caused_by`. Thus the reason tells each reader of the task that its assignee was deactivated.

**What the log records.** The log records successful writes only. It does not record reads or refused commands. For an incident, it shows who changed what, when, and why. It cannot show which information an actor read. A saved position of a `Subscription` is not a domain change, and it has no event.

## `Subscription` [first]

- **Definition.** A named consumer of events with a saved position.
- **Attributes.** `name`, `owner`, `filter` (see [Filters](#filters-first)), `position`, `state` (`running` or `stopped`).
- **Commands.** `create`, `update`, `acknowledge` (moves the position forward), `rewind`, `start`, `stop`, `remove`, `redact`.

A consumer can get the events in these ways:

| Way | Operation | Version |
| --- | --- | --- |
| `pull` | The consumer asks for the events after its position. | [first] |
| `stream` | The server sends saved events first, and then new events immediately. | [first] |
| `webhook` | The server sends events to a web address and tries again after a failure. | [later] |

**Constraints**
- The name is [unique for its owner](text.md#unique-names-first).
- A new subscription starts at the end of the log, unless the caller selects a position. Thus a new listener does not run its command for all old events.
- Only one stream of a subscription can be open at a time. Thus two copies of a listener do not both run a command. While it is open, the server also refuses a `pull`. When the consumer stops, its connection closes, and the subscription is free immediately.
- The server cannot see that two programs both use `pull`, because no connection stays open. Use a stream to prevent this.
- Different programs use different subscriptions. The number of subscriptions has no limit.
- A stopped subscription gives no events, and the server closes its stream.
- Events arrive in order. An event can arrive more than one time, so consumers must ignore repeats.
- A consumer gets only the events that its owner can read at the time of delivery.
- If a task moves to a lane that the consumer cannot read, the consumer gets a notice with the old key only.
- A consumer can also read the events without a subscription, and keep its own [position](api.md#positions). Many consumers can do this at the same time, such as user interfaces. A position contains the history identifier of the store, and the server refuses a different one. See [Snapshots and restore](storage.md#snapshots-and-restore-first).

## Filters [first]

A subscription, the plain event stream and the list of events accept the same filters.

| Filter | Selects | Example |
| --- | --- | --- |
| `lane` | Events that concern the lane | `--lane SHOP` |
| `type` | One event type, or a group of types | `--type comment.added` |
| `subject` | Events of one object | `--subject ENG-40` |

- A caller can repeat each filter. A repeated filter means "one of these".
- An event must match each kind of filter that the caller gives. Without a filter, all events match.
- A lane in the filter needs `read`, as in the [list of tasks](api.md#lists-first).
- A `subject` is an identifier, the key of a task or a lane, or the handle of an actor. A key has uppercase letters and a handle has lowercase ones, so the server can tell them apart. For all other objects, give the identifier.
- If the caller cannot read the events of a `subject`, the server refuses it. For an identifier, a hidden object and a missing one get the same `not_found`.

**Values of `type`**

| Value | Matches |
| --- | --- |
| `comment.added` | Exactly this type |
| `task` | Each type that starts with `task.` |
| `task.*` | The same as `task`. In a shell, it needs quotes. |
| `task.status_changed:done` | A status change to a status of the type `done` |

- Each value stands alone. For example, this subscription gets all task events and one other type:

  ```sh
  trasker subscription create triage --type task --type comment.added
  ```

- A group follows the names of the events. Thus `task` does not include comments, questions, relations or artifacts. For everything around a task, name each group: `--type task --type comment --type question --type relation --type artifact`.
- A group is stored as a group. Thus it also matches types that a later version adds.
- `*` can stand only for the full second part. The server refuses `*.created` and `task.*_changed`.
- Only `task.status_changed` accepts a status type after a colon. The filter uses the new status type, not the old one.
- To find each task that closes, use `task.status_changed:done` and `task.status_changed:canceled`. A task that someone creates in a closed status has only `task.created`, so it does not match.
- The server refuses an unknown type, group or status type with `invalid_value`.

## Rules for all changes

- **R1. One transaction.** A change and its events are saved together, or not at all.
- **R2. Current state is the source of truth.** In usual operation, the tracker does not calculate the state from the events. Only the later journal does this.
- **R3. No silent replacement.** A command that changes a task must supply the version that the caller read. The tracker refuses an old version and changes nothing. `take`, `release` and `assign` check the holder instead. A `set_status` that also releases checks both. `set_metadata` does not need one, because it changes each key separately. If a caller gives one, the tracker checks it.
  - The version is the number of the last event that changed the title, description, priority, `due_at`, parent, project, milestone, labels, status or lane. If one command causes many such events, the last number counts.
  - The version does not change for the holder, metadata, comments, relations or artifacts. Thus an agent can read a task, take it and then change it.
  - Any newer version is a conflict, also if the two changes are to different fields. The tracker cannot know if a new label is important to the caller.
  - A caller must only copy a version and send it back. It must not calculate with it.
  - Each task command returns the current version.
  - Other objects have no version. The last change is used, and the events keep the old value.
- **R4. No repeat imports.** `external_ref` is unique in the workspace. A second `create` with the same value changes nothing and returns the existing task. It also adds no artifacts. The access to the lane in the command comes first. The tracker does not use the other values of the command, so it does not check them against the store. If the caller cannot read the existing task, it gets the same as for a [repeat](api.md#replies-first): only the key if it has `submit` in the lane of that task, and otherwise `not_found` with the `id`.
- **R5. No loops.** Parent links and `blocks` relations cannot make loops.
- **R6. No open work below closed work.** A closed task has no open sub-tasks. To reopen a sub-task, reopen its parent first.
- **R7. Events do not change.** `redact` is the only exception.
- **R8. Safe retries.** The command line sends a `request_id` with each write. See [Lost replies](command-line.md#lost-replies-first). A command can carry a `request_id`, which is unique for each actor. A repeat with the same content changes nothing, and [returns the object as it is now](api.md#replies-first). For `take` and `next`, the caller must check the holder, because the task can have a new one. A `next` that finds nothing changes nothing, so the tracker does not remember its `request_id`. A repeat of it looks again, and can take a task. The tracker stores only a hash of the content and the identifier of the result. A repeat with different content is refused. The session is not a part of the content, so a new session can repeat the command of an old one. The tracker forgets a `request_id` after 7 days, and the next write removes it from the store. The events of the command keep it. `token.create` does not accept one, because the tracker does not keep the secret.
- **R9. All checks are in the transaction.** The tracker starts the write transaction first. Then it checks access, loads the objects, applies the rules and saves. Thus two commands at the same time cannot both pass a check and together break a rule.

## Remove objects and text

| Operation | Applies to | Effect |
| --- | --- | --- |
| Cancel | `Task`, `Project` | The object closes and stays readable. |
| Archive | `Lane`, `Status`, `Label`, `Project`, `Milestone`, `Artifact`, `Role` | The object stays on old data. New data cannot use it. |
| Revoke or deactivate | `Token`, `Grant`, `Actor` | Access stops. The history stays. |
| Remove | `Relation`, `Subscription` | The object goes. The events stay. |
| Redact | Any free text in any object, metadata, and the file of an `Artifact` | The tracker removes the content from the store and its snapshots. See below. |
| Delete the store | Everything | The workspace is gone. |

#### Redaction

**If a secret leaked, change the secret first.** Redaction limits the damage, but it cannot prove that no one read the text.

1. A user selects one or more fields of an object. Redaction removes the full field, not a part of it. The command is the same for all objects.
2. It applies to each free text field. Examples are titles, names, descriptions, comments, URIs, file names, `external_ref`, session names, release reasons and metadata. A session name or a release reason is also in events, so the user can select an event.
3. It removes the field from the object, and updates the mentions. It also removes the field from all events of that object, and from the search index. It removes a session name from all tasks and events.
4. A required field gets the text `[redacted]`. A name that must be unique also gets a number.
5. The tracker keeps a hash of a removed `external_ref`. Thus R4 still operates, and a second import does not bring the text back.
6. It deletes a stored file, unless a different artifact uses the same content. The server checks this again at the moment of the deletion, because an upload can bring the same content back. The reply lists those artifacts, so the user can redact them too.
7. It cleans the database file, because SQLite usually keeps deleted text on the disk. See [SQLite rules](storage.md#sqlite-rules).
8. It makes a new snapshot and deletes all older snapshots, because they contain the text. It also deletes the removed file from the snapshot directory. Thus older recovery points are lost.
9. It leaves a visible event with the actor, the time, the object and the field names. For metadata, the event says only `metadata`. It never gives the key, because the key can be the text to remove.

[Redact a field](command-line.md#redact-a-field-first) gives the command and its warning.

**Only old text is wrong.** Redaction also removes the current text of the field, even if someone already corrected it. Save the good text first, and write it back after the redaction. The tracker cannot prove that the current text is clean.

**Handles and lane keys.** Redaction cannot remove them. Texts, commits and other programs contain names such as `@greg` and `ENG-40`, so a removal would break references and still leave copies. A user can redact the `display_name`. For a different handle, create a new actor and deactivate the old one. The old handle stays visible.

Snapshots and redactions never operate at the same time.

#### An incomplete redaction [first]

The server can stop during a redaction, a disk can be full, or the snapshot directory can be missing. The first step removes the text from the objects, events and search index. The other steps can follow later.

- One transaction removes the text from the database, adds the event of step 9, and saves a mark that the redaction is not complete. If the server stops before this transaction is saved, nothing changed.
- The mark names each stored file to delete, and the snapshot directory at that time. It does not contain the removed text, and it does not record progress. A second redaction adds its files to the same mark.
- The work outside this transaction is a fixed list of steps: delete the file, clean the database file, make the new snapshot, and delete the old copies. Each step is safe to repeat. The last step removes the mark.
- If a step fails, the mark stays. The command still succeeds, because the text is not in the store and the event exists. The reply lists the remaining steps and the reason in `incomplete`.
- A server that starts and finds the mark tries all these steps one time before it accepts requests. Then it starts, also if a step failed. Otherwise a disk that is not connected would stop all agents. The event is not added again.
- While the mark exists, the server tries again each hour. `trasker snapshot create` tries immediately. The [warning](storage.md#snapshots-and-restore-first) to workspace admins says that old snapshots or the database file can still contain the text.
- The new snapshot always comes before the deletion of the old ones, also if the disk is full. Thus one recovery point always exists. The user can free space, or delete the old snapshots.
- If the server configuration now names a different snapshot directory, the server completes the steps there and removes the mark. It deletes nothing in the earlier directory. It writes to its log that the user must delete the old snapshots there.
- The new snapshot also contains the mark. A store that is restored from it repeats the steps, which does no damage.

Redaction cannot remove these copies:
- Copies of the text in other objects. The user must search for them.
- Copies that event consumers, listener commands or agents already have.
- Backups and snapshots that a user moved to a different place.
- Snapshots in an earlier snapshot directory, after a change of the server configuration.
- An old store that a user kept after a restore, and its snapshots.

## Why the model has this form

- **State and events, not events only.** Normal tables keep queries and upgrades simple. The events still give a full history.
- **The version is an event number.** Two changes can get the same time, and a clock can move back, so a time is not safe. A separate counter is one more value to maintain. With the event number, the tracker finds the changes after a version directly in the log.
- **One log for three uses.** History, audit and integration read the same record, so they cannot disagree.
