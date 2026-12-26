# Design

The rules that `trasker` must obey. These files are authoritative for behaviour. If another document disagrees, the design is correct.

| Read | For |
| --- | --- |
| [Work](work.md) | `Task`, `Relation`, `Label`: take and release, sub-tasks, lane moves, metadata, mentions |
| [Flow](flow.md) | `Lane`, `Status`: workflows, status types, review |
| [Planning](planning.md) | `Project`, `Milestone` |
| [Collaboration](collaboration.md) | `Comment`, `Artifact`: questions, uploads |
| [Identity & Access](access.md) | `Workspace`, `Actor`, `Token`, `Role`, `Grant`: who can read and change what |
| [Names and text](text.md) | Identifiers, handles, mentions in text, sizes, unique names |
| [Events](events.md) | `Event`, `Subscription`, rules R1 to R9, redaction |
| [Errors](errors.md) | The classes and codes of errors, what a caller does next, hidden objects |
| [External content](external-content.md) | Text from outside, such as email |
| [Queries and search](queries.md) | Filters, order, pages, the summary, text search |
| [Architecture](architecture.md) | Crates, dependency rules, code structure, driver traits |
| [Tests](testing.md) | How tests prove parallel and crash behaviour, the end-to-end stories, the sample workspaces, and which tests run separately |
| [Running trasker](running.md) | The two programs, `init`, connections, tokens, both configurations, the local server, the listener |
| [HTTP API](api.md) | Routes, versions, requests, replies, the event stream, file transfers |
| [Command line](command-line.md) | The form of a command, output, exit codes, confirmation |
| [Guide for agents](guide.md) | What `trasker guide` teaches, the skill that points to it, and how both stay correct |
| [Storage](storage.md) | SQLite rules, artifact files, snapshots, restore, upgrades |
| [Walkthrough](walkthrough.md) | One email from start to end, and how humans take part |
| [Later work](later.md) | The journal, many servers, a move to a different driver |
| [Not included](scope.md) | What is left out, why, and which decisions changed |

## Purpose

The tracker stores tasks, moves them through configurable workflows, and publishes each change as an event.

It has five goals:

1. **Small and disposable.** Two small programs and one local data directory are sufficient. To discard everything, delete the directory. A disposable project can have its own data directory.
2. **Shared by humans and agents.** Both use the same objects and commands. Access grants limit what each one sees.
3. **Observable.** Each successful write adds a permanent event. Humans, agents and scripts can read or follow the events.
4. **Open to extension.** Other programs react to events and send commands. The tracker does not know what they do.
5. **A place for humans to take part.** A human can observe the agents, answer their questions, give feedback and add tasks. See [Walkthrough](walkthrough.md).

The tracker must be useful alone. Later, it can be the control plane and the central working memory of a software factory. It can also support the work of a full company, such as email, finance and operations.

**The tracker records work. It does not do work.** It never starts, schedules or stops an agent.

## How to read the design

| Mark | Meaning |
| --- | --- |
| **[first]** | Part of the first version. |
| **[later]** | Part of the model, but not of the first version. |

Object names have a capital letter in code style, such as `Task`. Event names have the form `task.created`. Rules have a number, such as R1, in [Events](events.md#rules-for-all-changes).

**Dates and times.** Each attribute that holds a date or a time has a name that ends in `_at`, such as `due_at`. The value is an exact time in UTC. If a user gives only a date, the client uses the end of that day in the time zone of the user. This rule does not apply to metadata keys, which other programs name.

A task is **closed** when its status type is `done` or `canceled`. Otherwise it is **open**.

## Summary

1. `Task` is the unit of work. It has exactly one `Lane` and one `Status`.
2. `Lane` is a permanent, configurable area of work, such as Email or Engineering. It owns the workflow, the task keys and the usual access limit.
3. `Project` is a temporary outcome. It is optional, and it can include tasks from many lanes.
4. A lane selects its status names. Each status has a fixed type, and the rules use only the type.
5. An actor gets a task through an atomic `take`. Two agents with different session names cannot hold the same task.
6. Actors ask each other questions in comments. Usually, an agent asks a human. Each question stays open until it has an accepted answer.
7. Each change and its event are saved together. The events are the history, the audit trail and the extension point.
8. Grants control access. `human` and `agent` are only labels, and they do not change the rules.
9. The database and the artifact storage each have a driver.

## First version

The first version is a local task tracker for ad hoc projects. It includes:

- The start of a workspace, lanes, tasks, sub-tasks, relations, labels and simple projects.
- Comments, questions, artifacts and metadata.
- `take`, `next` and `release`.
- Actors with tokens, and a grant for each lane.
- The event log, the live event stream and the listener.
- Queries, text search and a summary view.
- Snapshots, restore and redaction.
- One HTTP API on a local socket, and the command line.

The first version does not include the journal, roles, access by status, MCP or remote connections. The model describes them, so that they can come later.

## Objects

| Concern | Object | Purpose | Version |
| --- | --- | --- | --- |
| Work | `Task` | A unit of work | [first] |
| Work | `Relation` | A typed link between two tasks | [first] |
| Work | `Label` | A word that classifies tasks | [first] |
| Flow | `Lane` | An area of work with its own workflow | [first] |
| Flow | `Status` | A step in the workflow of a lane | [first] |
| Planning | `Project` | An outcome that needs many tasks | [first] |
| Planning | `Milestone` | A stage in a project | [later] |
| Collaboration | `Comment` | A message or question on a task | [first] |
| Collaboration | `Artifact` | Something that work uses or produces | [first] |
| Identity & Access | `Workspace` | The full contents of one store | [first] |
| Identity & Access | `Actor` | A human, an agent or the system | [first] |
| Identity & Access | `Role` | A named set of grants, such as HR | [later] |
| Identity & Access | `Token` | Proof of which actor sends a command | [first] |
| Identity & Access | `Grant` | Permission for an actor or a role in a scope | [first] |
| Events | `Event` | A permanent record of one change | [first] |
| Events | `Subscription` | A named consumer with a saved position | [first] |

## Diagram

`Workspace` contains every object. The diagram does not show those links.

```mermaid
erDiagram
    Lane ||--|{ Status : defines
    Lane ||--o{ Task : contains
    Lane |o--o{ Label : "can own"
    Status ||--o{ Task : "is status of"
    Task |o--o{ Task : "is parent of"
    Task ||--o{ Relation : "is source or target of"
    Task }o--o{ Label : has
    Project |o--o{ Task : groups
    Project ||--o{ Milestone : has
    Milestone |o--o{ Task : groups
    Task ||--o{ Comment : has
    Comment |o--o{ Comment : "has replies"
    Task |o--o{ Artifact : has
    Comment |o--o{ Artifact : has
    Project |o--o{ Artifact : has
    Actor |o--o{ Task : "is assignee of"
    Actor ||--o{ Token : has
    Actor }o--o{ Role : has
    Actor |o--o{ Grant : has
    Role |o--o{ Grant : has
    Actor ||--o{ Subscription : owns
    Actor ||--o{ Event : causes
```
