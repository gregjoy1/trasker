# Queries and search

What a caller can list, filter, sort and search.

## Queries [first]

A caller can list tasks with these filters, and can combine them:

| Filter | Selects |
| --- | --- |
| Lane, project | Tasks in one or more of them |
| Status, status type | Tasks in one or more of them |
| Parent | Direct sub-tasks of a task, or all levels below it |
| Label | Tasks that have a label, or do not have it |
| Holder | Tasks held by or assigned to one actor or session, or tasks that no one holds |
| Priority, `created_at`, `updated_at`, `due_at` | Tasks in a range |
| Metadata | Tasks with the exact value of a key |
| Calculated value | Ready, blocked, or waits for review |

- **Order.** A caller can sort by priority, `created_at`, `updated_at` or `due_at`. The default is the highest priority first, and then the oldest first.
- **Access.** The result contains only tasks that the caller can read.
- **Example.** An agent asks for ready sub-tasks of one parent that have the label `ready-for-agent`. The `next` command does this and takes the best task in one step.
- **Other lists.** A caller can list all direct links of a task: its parent, sub-tasks, relations and mentions. A caller can also list its comments, its artifacts, and the open questions for an actor.
- **Summary.** One query returns the open questions for the caller, the held tasks with their age, and the recent changes.

## Search [first]

Text search includes tasks, comments, projects and artifact titles. It does not include the content of files. Metadata has its own exact search. See [Task metadata](work.md#task-first). Results contain only objects that the caller can read.
