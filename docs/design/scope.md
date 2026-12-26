# Not included

What the design leaves out, and why.

| Subject | Reason |
| --- | --- |
| Agent runs, sessions as objects, leases, schedules | A factory defines how agents do work. It is a separate project. |
| A command log before the database | The later journal gives recovery and replication without this risk. See [Journal](later.md#journal-later). |
| Gates on a status, such as closed sub-tasks | They force a fixed order of work. A closed list of sub-tasks also does not prove that planning is complete. Add them later if necessary. |
| Approvals | The meaning of an approval is not clear yet. It can be a test result, a check by an agent or a decision by a human. Add them later if necessary. |
| Automation rules | A program that follows the events can do this. |
| Read log | The owner selected writes only. See [What the log records](events.md#event-first). |
| Tasks changed directly in the store, without a server | Parallel agents could conflict. |
| Many workspaces in one server | A separate server for each workspace is simpler and keeps data separate. |
| Sprints and estimates | Agents do not work in fixed time periods. |
| Portfolio levels above a project, and health reports | Not necessary for a small tracker. |
| Documents | Files in a repository and artifacts are sufficient. |
| Templates, and a copy of the setup of a lane | A client can create tasks and statuses from its own templates. |
| Custom fields with types, rules and forms | Metadata is sufficient for other programs. |
| Metadata on projects and lanes | Start with tasks. The same design can apply to them later. |
| Saved views and dashboards | Filters are part of a query. A user interface can save them. |
| Notifications and stored inboxes | The [attention list](queries.md#attention-list-first) shows what waits for an actor, and the tracker calculates it. A client can make notifications from events. |
| A lead for a project | The description can name the person. |
| A command that marks a duplicate | Add a `duplicates` relation, and cancel the task. |
| Search in the content of files | Search finds the artifact by its title. |
| Reactions and drafts | User interface functions only. |
| Customers, releases and pull requests as objects | An artifact can point to them. |
| Single sign-on, invitations and billing | Not necessary for a self-hosted tool. |

## Decisions that changed

The design tried these ideas first. Read this before you suggest one of them again.

| Subject | First idea | Now | Reason |
| --- | --- | --- | --- |
| Inline mode (a command opens the store directly, with no server) | Included | Set aside for now | Subagents in separate worktrees could run it at the same time and conflict. A simple server replaces it. |
| Agent runs with a time-limited claim | Proposed | Removed | Execution belongs to the factory. |
| Taking a task | A normal assignment update | A separate atomic `take` operation, and `release` | Two agents must not get the same task. |
| Core crate | One `trasker-core` crate | `trasker-domain` for the rules and `trasker-operations` for the steps | The compiler keeps storage and network code out of the domain. |
| Client connection | A private protocol, with an optional REST API later | One HTTP API in the first version | One interface is easier to build, test and protect. A web UI can use it immediately. |
| Listener | A separate binary called `relay` | A part of the `trasker` binary, called the listener | It is a client, as the command line is, and the name describes the function. |
| Listener outputs | Shell command, web request and WebSocket | Shell command only | A command can do the other two. |
| Listener configuration | A filter and a command for each listener, in a configuration | None. The subscription has the filter, and `listener run` gets the command. | Two copies of a filter can disagree. |
| Read log | Proposed, for incident investigation | Removed. The tracker records writes only | Consequence: the log cannot show which information an agent read. |
| Name of the unit of work | Issue | Task | The word also suits company work. MCP tool names need a prefix, because agents often have their own task tools. |
| Artifact content | A link or a small text, with no binary data | Any file, or a link | Users want to upload screenshots, transcripts and binaries. |
| Approval | A gate that needs a human, and then an `approve` permission | Removed for now | Its meaning is not clear yet, and simple use does not need it. |
| Extra data on a task | No custom fields | Generic metadata keys and values | Other programs can extend a task without another data store. |
| Sub-task gate on a status | Kept, to stop execution before planning is complete | Removed | The skills use blockers and the map, not the status of the parent. Build tasks below the same parent would also close the gate. |
| Priority of a new task | `none` | `medium`. The value `none` does not exist. | A task marked `low` came before the tasks that no one marked. Triage already shows which tasks need a review. |
| Default status | Triage | Todo | Agents look for ready work and do not see tasks in Triage. |
| Default token of the command line | The human token. The settings of the agent tool, and a skill, select the agent token. | The agent token. A human uses `--as human`. | Any program can run an agent, and one missing setting made the agent an admin. A human who forgets the flag only gets less access. |
| Workspace and lane of a repository | A file in the repository, and a default workspace | Entries for directories in the client configuration. There is no default workspace. | The names are personal, and a public repository must not contain them. A new worktree does not have an uncommitted file. |
| Binaries | One binary with a mode for each function | `trasker` for the clients and `trasker-server` for the store. See [ADR-0008](../adr/0008-separate-client-and-server-binaries.md). | The client cannot contain store code, and a sandbox needs only the client. |
| Start of the server | The client started it if none answered | A user or an agent runs `trasker-server start` | The client had many rules for when it could start a server, and it had to know the data directory. |
| Size limits of metadata and files | Settings of the workspace | Fixed limits, and a workspace has no settings | No one needs a different limit yet. A setting needs rules for old data that is above a new limit. |
| First version | 13 crates, journal, roles, MCP and access by status | 5 crates, without the other items | A simple tracker does not need them at the start. |
| Write log | An inbox that is written before the database | A journal that follows the database | Two systems could disagree, and a failure of the log would stop all writes. |
