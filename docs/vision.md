# Vision and use cases

`trasker` is a very lightweight task tracker for humans and agents. The name combines "task" and "tracker". It is almost disposable, and it needs no commitment to a hosted task service.

This file says why the project exists and who it serves. [The design](design/README.md) gives the rules.

## Direction

- It runs locally, or later self-hosted in the cloud.
- It is event driven, so that others can extend it.
- It must be useful alone. It can also become the observable control plane and the central working memory of a software factory. The factory is a separate project, and it defines how agents execute work.
- One goal is to automate the running of an entire company, not only software work.
- The first version is a tracker that runs locally, for local agents. It is not a software factory.

## Use cases

### Email handling

1. A process takes emails out of a mailbox and creates tasks in a triage state.
2. An agent triages each task and moves it to planning.
3. Planning creates sub-tasks, for example for grilling, research or prototyping.
4. When the sub-tasks are resolved, the parent task can move to execution.
5. Execution replies to the email, creates something, creates a task in another area of work, or comments on a task there for another agent to read.

[The walkthrough](design/walkthrough.md) shows the commands and events for this case.

### Many areas of work

- The tracker supports many lanes at the same time, and each lane is configurable.
- Work in one lane can reach into another lane.
- An agent that works across lanes, such as a chief of staff, mentions tasks in many lanes to organize and track them.

### Lanes as departments

- A lane can represent a department of a company.
- An actor in Support does not need to see Accounting. An actor in HR can see all departments.
- Later, access can also be limited to some statuses in a lane.

### Humans in the loop

- A human observes the activity of the agents in one place.
- An agent asks a human questions on a task, and can post artifacts there.
- The human answers questions, resolves the threads and gives feedback.
- The human intervenes by adding tasks manually.

### Planning with sub-tasks

A task in planning creates sub-tasks for research, grilling and a prototype. All of them must be closed before the task goes to execution. This is a workflow rule. The tracker does not enforce it.

### Incident investigation

- A person can find out how an incident occurred. For example, an agent sent private information outside the company.
- Humans and agents can see each change to a task, such as a move to a different lane.

### Mixed users

- Humans and agents are the same type of user, with the same access rules.
- By default, humans can view the whole board. An admin can reduce this access.
- Agents can view a configured part of the board.

## Ideas for approvals

The first version has no approvals. If they return, start from these ideas:

- An approval can be a validation: proof that a feature or fix works, or a decision by a human.
- Configure the approval on each status. The implementer decides if the agent that does the work can also approve it.
- Simple use must not need approvals.
- Check the approval when a task enters a status, not when it leaves one. Otherwise an actor can jump past it.
- A change to the title, the description or the artifacts cancels an approval. Other changes do not.

## Limits of metadata

A software factory should not need another data store at first, so it can keep facts in task metadata. Detailed run records, frequent signals and metrics can need a separate store later.
