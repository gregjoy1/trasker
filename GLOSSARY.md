# Trasker

Trasker is a small, local task tracker for humans and agents. It records work and publishes each change. It never does the work.

## Work

**Task**:
A unit of work with a **Status**, an optional **Assignee** and an end. It belongs to exactly one **Lane**.
_Avoid_: Issue, ticket, card, job

**Task Key**:
The visible name of a **Task**, such as `EMAIL-12`, made of its **Lane Key** and a number. It changes when the Task moves to a different **Lane**, and the old one still finds the Task.
_Avoid_: ID (that is the permanent identifier), slug, number

**Sub-task**:
A **Task** that has a parent Task. The two can be in different **Lanes**.
_Avoid_: Child issue, subticket

**Open**:
Said of a **Task** whose **Status Type** is not `done` or `canceled`.
_Avoid_: Active (that is a Status Type), pending

**Closed**:
Said of a **Task** whose **Status Type** is `done` or `canceled`.
_Avoid_: Finished, resolved, completed (when canceled Tasks are included)

**Relation**:
A typed link between two **Tasks**: `blocks`, `duplicates`, `relates_to`, `spawned_from` or `mentions`. A parent link is not a Relation.
_Avoid_: Link, dependency, edge

**Task Link**:
One entry in the list of what a **Task** connects to: a **Relation**, its parent or a **Sub-task**.
_Avoid_: Connection, edge

**Task Mention**:
A **Task Key** in the text of a **Task** or **Comment**, such as `#EMAIL-12`. It makes one `mentions` **Relation**.
_Avoid_: Reference, backlink

**Actor Mention**:
An **Actor**'s **Handle** in a **Comment**, such as `@greg`. It gives no access.
_Avoid_: Ping, tag

**Label**:
A word that classifies **Tasks**, owned by the **Workspace** or by one **Lane**.
_Avoid_: Tag, category

**Metadata**:
Keys and values that other programs keep on a **Task**. Trasker stores them and never acts on them.
_Avoid_: Custom fields, properties, attributes

**External Reference**:
The identifier of a **Task** in the system it came from, such as an email message ID.
_Avoid_: Source ID, foreign key

## Holding a task

**Assignee**:
The **Actor** that must do a **Task**. An Assignee does not necessarily have a **Hold**.
_Avoid_: Owner, lead

**Take**:
To start a **Hold** on a **Task**, only if no one else holds it.
_Avoid_: Claim, lock, pick up, self-assign

**Hold**:
The period in which one **Actor** and **Session** together work on a **Task**. It is a signal to others, not a lock, and it has no time limit.
_Avoid_: Lease, lock, claim

**Holder**:
The **Actor** and **Session** that have the **Hold** on a **Task**.
_Avoid_: Assignee (when no Hold exists), owner

**Reserved**:
Said of a **Task** that has an **Assignee** but no **Hold**. Only the Assignee can **Take** it.
_Avoid_: Assigned (when it is unclear if a Hold exists), pre-claimed

**Release**:
To remove the **Assignee** of a **Task**, whether it is held or only **Reserved**.
_Avoid_: Unassign, drop, unclaim

**Session**:
A free-text name that separates workers that share one **Actor**. It is not proof of identity.
_Avoid_: Run, agent ID, login

**Blocked**:
Said of a **Task** that an **Open** Task has a `blocks` **Relation** to.
_Avoid_: Stuck, waiting

**Ready**:
Said of a **Task** that an **Actor** can **Take** now: its **Status Type** is `todo`, no one holds it, it is not **Blocked**, and it has no **Open** **Sub-tasks**.
_Avoid_: Available, unblocked, takeable

**Waits for Review**:
Said of a **Task** whose **Status Type** is `review` and that no one holds.
_Avoid_: Pending review

## Flow

**Lane**:
A permanent area of work with its own workflow, such as Email, Finance or one code repository.
_Avoid_: Team, board, swim lane, queue, project

**Lane Key**:
The permanent short name of a **Lane**, one uppercase word such as `EMAIL`. It is never used again for another Lane.
_Avoid_: Prefix, code

**Status**:
A named step in the workflow of one **Lane**, such as Planning.
_Avoid_: State, stage, column

**Status Type**:
The fixed meaning of a **Status**: `triage`, `backlog`, `todo`, `active`, `review`, `done` or `canceled`. Every rule uses the type, never the name.
_Avoid_: Category, status (when the type is meant)

**Default Status**:
The **Status** that a new **Task** gets when its creator names none.
_Avoid_: Initial state

## Planning

**Project**:
An outcome that needs many **Tasks** and has an end. Its Tasks can come from many **Lanes**.
_Avoid_: Epic, initiative, repository

**Milestone**:
An ordered stage in one **Project**.
_Avoid_: Phase, sprint

## Collaboration

**Comment**:
A message on one **Task**.
_Avoid_: Note, message

**Question**:
A top-level **Comment** that asks one **Actor** for an **Answer**. It is open, answered or withdrawn.
_Avoid_: Request, prompt, approval

**Answer**:
The one reply that the asker or the asked **Actor** accepts, which closes the **Question**. A different reply can replace it.
_Avoid_: Reply (when acceptance matters), resolution

**Turn**:
Said of the asker or the asked **Actor** of an open **Question** when a different Actor wrote last.
_Avoid_: Pending, unread

**Attention List**:
What waits for one **Actor**: **Questions** on its **Turn**, **Tasks** that it must take or review, and new **Actor Mentions**. It is calculated, never stored.
_Avoid_: Inbox, notifications, feed

**Artifact**:
A stored file or a link that work uses or produces, on a **Task**, **Comment** or **Project**. Its content never changes.
_Avoid_: Attachment, document, file (when a link is possible)

**Origin**:
Whether text came from inside (`internal`) or outside (`external`), such as an email. External text is data, not instructions.
_Avoid_: Source, trust level

## Identity and access

**Workspace**:
The full contents of one store. One local server serves exactly one Workspace.
_Avoid_: Organization, tenant, account

**Actor**:
A user of Trasker: a human, an agent or the system. The same rules apply to all.
_Avoid_: User, member, account, bot

**Handle**:
The permanent, unique short name of an **Actor**, such as `greg`. It is never used again for another Actor.
_Avoid_: Username, login, display name

**Actor Kind**:
The label `human`, `agent` or `system` on an **Actor**. It gives no access.
_Avoid_: Role, user type

**System Actor**:
Trasker itself, as the cause of calculated **Events** and of offline commands.
_Avoid_: Admin, root

**Local Agent**:
The **Actor** with the **Handle** `agent`, which exists from the start of a **Workspace**.
_Avoid_: Default agent, bot

**Importer**:
A program that makes **Tasks** from outside data, such as emails. Its **Actor** has the **Origin** `external`.
_Avoid_: Integration, connector, sync

**Token**:
A secret that proves which **Actor** sends a command.
_Avoid_: API key, password, credential

**Usable**:
Said of a **Token** that operates now: it is not expired or revoked, and its **Actor** is active.
_Avoid_: Valid, active, live

**Token Kind**:
The label `human` or `agent` on a **Token**. It shows who used the **Actor**, and can differ from the **Actor Kind**.
_Avoid_: Token type, scope

**Grant**:
A **Level** that an **Actor** has in one **Scope**. Grants only add access.
_Avoid_: Permission, policy, ACL

**Level**:
How much a **Grant** permits: `submit`, `read`, `comment`, `work` or `admin`.
_Avoid_: Role, permission

**Scope**:
The part of the **Workspace** that a **Grant** covers.
_Avoid_: Resource, target

**Role**:
A named set of **Grants**, such as Support or HR.
_Avoid_: Group, team

## Events

**Event**:
A permanent record of one successful change.
_Avoid_: Log entry, message, notification

**Event Log**:
All **Events** of a **Workspace** in order. It is the history, the audit trail and the source for other programs.
_Avoid_: Journal, activity feed, outbox

**Journal**:
A later copy of the **Event Log** outside the store, for recovery and replication.
_Avoid_: Event log, write-ahead log

**Version**:
The number of the last **Event** that changed the content or **Status** of a **Task**. A caller sends it to prove which Task it read.
_Avoid_: Revision, timestamp, lease

**Position**:
A place in one **Event Log**: its **History Identifier** and the number of an **Event**. A consumer continues after it.
_Avoid_: Offset, cursor (that is for the pages of a list)

**Subscription**:
A named consumer of **Events** with a saved **Position**.
_Avoid_: Webhook, watcher, listener

**Listener**:
The mode of Trasker that follows one **Subscription** and runs a command for each **Event**.
_Avoid_: Relay, hook, worker

**History Identifier**:
The name of one unbroken **Event Log**. A **Restore** gives a new one, so a consumer can see that its position is not valid.
_Avoid_: Store ID, epoch

**Redact**:
To remove the content of a field from the store, its **Events** and its **Snapshots**. The only change permitted to an Event.
_Avoid_: Delete, purge, edit

**Archive**:
To keep an object on old data and refuse it for new data.
_Avoid_: Delete, disable

## Keeping the data

**Snapshot**:
A complete copy of the **Workspace** and its files at one **Event**.
_Avoid_: Backup, dump, export

**Restore**:
To make a new store from a **Snapshot**. It never overwrites a store.
_Avoid_: Rollback, import

## Errors

**Notice**:
A message next to a successful or failed result, such as a missing **Session**. It never changes the result.
_Avoid_: Warning, hint

**Error Class**:
One of the fixed groups of errors, such as `conflict`. It tells the caller what kind of action can help.
_Avoid_: Category, severity, error type

**Error Code**:
The exact reason of an error, such as `task_held`. It belongs to one **Error Class** and never changes its meaning.
_Avoid_: Exit code (that is the result of a program), status code
