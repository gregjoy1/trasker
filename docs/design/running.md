# Running trasker

The two programs, the first start, connections and the listener.

## Two programs [first]

The project builds two binaries. One download contains both.

| Binary | Function |
| --- | --- |
| `trasker` | The client: the [command line](command-line.md) for humans and agents, and the [listener](#listener-first). It sends commands and queries to a server. |
| `trasker-server` | Owns the store. Enforces all rules. Has no user interface. |

Each program is as separate and simple as possible:

- Only `trasker-server` contains `trasker-operations` and the drivers.
- `trasker` uses only the HTTP API of the server. It never starts a server and never opens a store.
- Each program has its own [configuration](#files). Neither one reads the configuration of the other.
- A container or a sandbox needs only `trasker`.

In the first version, one server is the only writer, so agents in many worktrees do not conflict.

### Offline commands

Three commands of `trasker-server` open a store without a server: `init`, [`restore`](#restore-a-workspace-first) and [`reset-token`](#reset-a-lost-admin-token-first). They use the same lock as the server. Thus they refuse to operate while a server uses the store. The lock is on the file `store.lock`, next to the database. The operating system releases it when the process ends, and no program deletes the file.

The `system` actor causes their events, and the events have no token. No token proves who ran the command, so the log does not name a person.

## Start a workspace [first]

A human starts a workspace one time, and then connects each repository to it.

```sh
trasker-server init personal    # one time for each workspace
trasker-server start personal
trasker init --as human         # makes the first lane, and connects this directory to it
```

### Make a workspace

`trasker-server init <workspace>` makes a store. It never changes the client configuration.

- A workspace name has a maximum of 32 characters: lowercase letters, digits and single hyphens. It starts with a letter.
- `init` asks for the handle of the human, and suggests the user name on the computer. It changes the suggestion to the format of a [handle](text.md#handles-first), so `Greg.Joy` becomes `greg-joy`. A flag can give the handle. The handle of the agent is `agent`. `init` says that a handle is permanent, and that no one can remove it later.
- Without a terminal, `init` refuses unless the caller gives `--yes`.

It does these steps:

1. It checks that the path of the socket is short enough. If not, it refuses.
2. It creates the [directory of the workspace](#files). Only the user of the computer can read it.
3. It creates the `system` actor, one human admin, one agent without grants, and the starter labels for the agent skills. It creates no lane. The starter labels are `ready-for-agent`, `wayfinder:map`, `wayfinder:research`, `wayfinder:prototype`, `wayfinder:grilling` and `wayfinder:task`.
4. It saves the two tokens under the names `human` and `agent`.
5. It writes the [server configuration](#server-configuration) last, with the paths of the data and the snapshots.

If the workspace has a directory or a server configuration, `init` refuses and names it. It never deletes or uses it. If an earlier `init` stopped too soon, the user deletes the directory.

### Connect a directory

`trasker init` connects a directory to a workspace and a lane. It makes the lane if it does not exist. It writes nothing in the repository.

| Lane | What `init` does |
| --- | --- |
| Exists | Adds the directory |
| New | Makes the lane, gives the local agent `work` on it, then adds the directory |

The **local agent** is the actor with the handle `agent`, which `trasker-server init` creates. In the API, `lane create` has the optional field `local_agent_works` for this grant. Its default is `false`, and only `trasker init` sends `true`. A deactivated local agent also gets the grant, and the grant has no effect until an admin reactivates the agent.

If the configuration already has an entry for exactly this directory, `init` changes nothing and shows the entry.

**The directory.** In a repository, `init` adds the root of the main checkout, also when it runs in a linked worktree. In other places, it adds the current directory. A worktree of a bare repository has no main checkout, so `init` adds the worktree itself.

**The values**

| Value | Flag | Asked | Suggested value |
| --- | --- | --- | --- |
| Workspace | `--workspace` | Always | None. The prompt lists the workspaces in the client configuration and in the usual [location](#files). |
| Lane name | `--lane` | Always | The name of the directory |
| Lane key | `--key` | For a new lane | Made from the lane name |

- `init` does not ask for a value that has a flag. With `--yes`, it uses the suggested values.
- `init` ignores `TRASKER_WORKSPACE` and `TRASKER_LANE`. The entry stays after a variable is gone, so the caller must select the values for it.
- `init` finds an existing lane by its name, or by its key in uppercase or lowercase. If more than one lane matches the name, it refuses, and the caller selects one with `--key`.
- `init` refuses an archived lane, because it cannot get new tasks. The error says that an admin can restore it.
- If the suggested key belongs to a lane with a different name, `init` refuses to use that lane. The caller must give `--key`.
- Before it changes anything, `init` shows all values. It says if it creates the lane or uses it. Thus the user sees a spelling mistake.
- Without a terminal, `init` refuses unless the caller gives `--workspace` and `--yes`.
- If the workspace is not in the client configuration, `init` looks for its socket and its tokens in the usual location. It adds the workspace with the default token `agent`, and tells the user to act as the human with `--as human`.
- If the workspace is not there either, `init` refuses and names `trasker-server init`.
- `init` refuses a replaced connection, because it writes an entry for a workspace of the client configuration.

**Access.** `init` sends its commands to the server with the selected token, as each other command does. The server decides:

- A new lane needs `admin` on the workspace. The default `agent` token does not have it, so a human uses `trasker init --as human`.
- The refusal says that the command needs a token with `admin`. It does not suggest `--as human`, because an agent could follow that suggestion without permission.
- An agent that helps a human can use `--as human` when that human wants it. The history then shows the kind `human`. For a separate record, an admin can make a token of the kind `agent` for the human, and save it under its own name.

**A failure.** `init` makes the lane only when the new text of the configuration is on the disk under a temporary name. Thus only a stop of `init`, or an edit at the same time, can leave the lane without its directory. Then run `init` again. It finds the lane and adds the directory. The server makes the lane and the grant of the local agent in one command, so a lane from `init` never exists without the grant.

**The file.** `init` adds its text to the end of the client configuration, and keeps the text and the comments of the user. If the form of the file does not permit an addition, `init` makes no lane. It says how to correct the form, and prints the text that it adds then.

- **Two commands at the same time.** A command that writes the file locks its directory, and reads the file again under the lock. Thus no command loses the entry of another one. A command waits a maximum of 10 seconds for the lock, and then refuses. `init` holds the lock while the server makes the lane.
- **An edit at the same time.** A text editor does not use the lock. If the file changes while `init` prepares the new text, `init` does not write it, and tells the user to run it again. A very short time stays between this last check and the write. `init` can lose an edit that a user saves in that time.
- **A link.** If the file is a symbolic link, `init` writes the file behind it. If that file does not exist, `init` refuses, and makes no lane.
- **A read-only file or directory.** `init` refuses to write there, and makes no lane.
- **A hard link.** `init` replaces the file, so another hard link to it keeps the old text.

### Remove a workspace

1. Stop its server.
2. Delete its server configuration. Thus no one can start it by name.
3. Delete its directory. If its snapshots are in a different directory, delete them too.
4. Delete its entries in the client configuration.

The two tokens prevent mistakes. They do not stop an agent that has the same user account and looks for the admin token. In a deployed environment, the token of the human is not present, so the limit is firm.

## Restore a workspace [first]

A [restore](storage.md#snapshots-and-restore-first) makes a new store from a snapshot. Stop the server first.

```sh
trasker-server snapshots personal
trasker-server restore personal --from 2026-12-25T030000Z-4183
```

**Find a snapshot.** `trasker-server snapshots <workspace>` lists the name, time, event number and size of each snapshot. It reads only the snapshot directory. Thus it also works when the database is lost or the server runs. It shows all histories in the directory, in groups, with the newest first.

| Flag of `restore` | Value | Without the flag |
| --- | --- | --- |
| `--from` | The name or the path of a snapshot | A terminal shows the list and suggests the newest snapshot. Otherwise the command refuses. |
| `--admin` | The handle of the workspace admin that gets a new token | The only active workspace admin |
| `--agent` | The handle of the agent that gets a new token | The actor `agent`, if it is active |
| `--data-dir` | The new data directory | `data-<time>`, next to the usual data directory |
| `--yes` | Accepts the warning | A terminal asks. Otherwise the command refuses. |

- If two histories have a snapshot with the same name, the command refuses the name and asks for the path.
- If the default for `--admin` or `--agent` is not clear, a terminal asks. Otherwise the command refuses and lists the handles.

**On a new computer.** Give the path of the snapshot in `--from`. If the workspace has no server configuration, `restore` writes one in the usual location. It says that the snapshot settings have their default values. Then use `trasker init` to connect each directory.

**Warning**

```text
Restore personal from snapshot 2026-12-25T030000Z-4183.
  Changes after this snapshot are not in the new store.
  All tokens stop. New ones: greg (tokens/human), agent (tokens/agent).
  All subscriptions stop. Each owner must start them again.
  Access returns to its state at the snapshot. Check the grants.
  New data directory: .../personal/data-2026-12-26T101500Z
  The old one stays: .../personal/data
Restore? [y/N]
```

**After the restore.** The command prints the next steps:

1. Start the server.
2. Check the grants.
3. Make the other tokens again, with `token create <actor> --save <name> --replace`. The output lists each actor that had another valid token.
4. Start the subscriptions. The output lists each stopped one and its owner.

## Reset a lost admin token [first]

`trasker-server reset-token <workspace>` gives a workspace admin a new token. Stop the server first.

- `--admin <handle>` selects the admin. The default is the only active workspace admin.
- The command makes one token of the kind `human` and writes it to the token file `human`. It does not print the secret.
- It revokes all other tokens of the kind `human` of that actor. If one of them still operated, the user would not need this command. Tokens of the kind `agent` stay.
- It first shows a warning: the actor, the number of tokens that stop, and the file that it replaces. It then asks, or needs `--yes`.

For any other actor, an admin uses `token create` on the running server. For example, `trasker token create agent --save agent --replace --as human` replaces a lost agent token.

## Connections

**HTTP API.** The server has one HTTP API with JSON messages. The body of a file upload or download is the file itself, not JSON. The command line, the listener, scripts and the later user interfaces all use it. There is no second, private protocol.

- Each command and query of the model has one request. For example, `POST /v1/tasks/ENG-40/take` takes a task. [HTTP API](api.md) gives the form of the requests and replies.
- The event stream uses the same API, as a response that stays open.
- Locally, the API uses a Unix socket. By default, the server opens no network port.
- Remote connections come later, as the first work after the first version. Until then, an agent on a different computer, such as a cloud agent, cannot use the tracker. Remote connections use a host and port, and the server configuration must switch them on.
- A remote connection must use HTTPS, because each request contains the token. The server must refuse a remote address without it.

**MCP [later].** The server can also offer MCP for agents, as an option. Until then, agents use the command line. MCP uses the same operations as the HTTP API. MCP tool names have a prefix. Many agents have their own tools for tasks, and the names could conflict.

### Client configuration

The client reads one TOML file for all workspaces. It gives each workspace a connection and its saved tokens. It also gives directories their workspace and lane.

```toml
[workspaces.personal]
connection = "unix:///path/to/personal/run/socket"
default_as = "agent"
timeout = 30                          # seconds, and the default
mentions = 20                         # rows in the attention list, and the default

[workspaces.personal.tokens]          # a name for each token, and the file with its secret
human = "/path/to/personal/tokens/human"
agent = "/path/to/personal/tokens/agent"

[[directories]]
path = "~/Sites/shop-api"
workspace = "personal"
lane = "SHOP"

[[directories]]                       # two directories can use the same lane
path = "~/Sites/shop-web"
workspace = "personal"
lane = "SHOP"
```

The client finds each value separately, in this order: the flag, the variable, the configuration. Only `trasker init` ignores the variables for the workspace and the lane. See [Connect a directory](#connect-a-directory).

| Value | Flag | Variable | In the configuration |
| --- | --- | --- | --- |
| Configuration file | `--config` | `TRASKER_CONFIG` | |
| Workspace | `--workspace` | `TRASKER_WORKSPACE` | `workspace` of the [directory](#directories) |
| Lane | `--lane` | `TRASKER_LANE` | `lane` of the [directory](#directories) |
| Connection | `--connection` | `TRASKER_CONNECTION` | `connection` |
| Saved token, by name | `--as` | `TRASKER_AS` | `default_as` |
| Secret of a token | None, because other processes can read arguments | `TRASKER_TOKEN` | |
| Session | `--session` | `TRASKER_SESSION` | |
| Event that made the caller act, for `caused_by` | None, because the [listener](#run-the-command) sets it | `TRASKER_CAUSED_BY` | |
| [Time limit](command-line.md#lost-replies-first) in seconds | `--timeout` | `TRASKER_TIMEOUT` | `timeout` |
| Maximum number of [mentions](queries.md#attention-list-first) in the summary | `--mentions`, only for `summary` | `TRASKER_MENTIONS` | `mentions` |

- **Workspace names.** The name in this file is local. `--workspace` and the directories use only this name. It can differ from the name in the store, which is only for display. A change of the name in the store changes no file.
- **Different setups.** A different file can hold a different setup, for example for a sandbox or to test one agent.
- **Missing file.** If the caller names a configuration file that does not exist, the client refuses. It does not use the usual file. Only `trasker init` creates the missing file.
- **Empty variable.** The client refuses a variable that is set but empty. Otherwise a mistake in a script selects a different workspace or token.
- **Network.** A connection can later be `https://host:port`. The first version refuses it with a clear message.
- **Replaced connection.** If a flag or a variable replaces the connection, the client refuses to send a saved token. The caller must also give `TRASKER_TOKEN`. Otherwise a wrong address could receive the secret of a different server.
- **Session.** Without a session name, `take` and `next` print a warning.
- **Expected values.** `--version` gives the task version that the caller read. See [Expected version](command-line.md#expected-version-first). `--expected-assignee` and its related flags give the [expected holder](command-line.md#expected-holder-first). Without them, the command line reads the holder itself, and sends it. A release is then refused if a different session holds the task.

### Directories

The current directory selects the workspace and the lane. There is no default workspace.

1. An entry matches its path and everything below it. The client resolves symbolic links first.
2. The longest path that matches wins. The client does not merge entries.
3. In a linked worktree, the client first looks for the same location in the main checkout. If no entry matches, it uses the path of the worktree itself. Thus all worktrees of a repository use the same lane. A worktree of a bare repository has no main checkout, so only its own path counts.
4. A path is absolute, or starts with `~/`. `lane` is optional. For example, an entry for `~/Sites` can give only a workspace.
5. If a flag or a variable selects a different workspace or replaces the connection, the client ignores the lane of the entry. That lane belongs to the workspace of the entry.
6. If nothing selects a workspace, the client refuses and lists the workspaces. It does not need a workspace if the caller gives both a connection and `TRASKER_TOKEN`, because a server has only one.
7. If the selected workspace is not in the configuration, the client refuses. It never uses a different one instead.

If a user moves a repository, its entry no longer matches. The user must change the path.

In a container, a repository often has a different path. Use `TRASKER_WORKSPACE` and `TRASKER_LANE` there.

### Server configuration

Each server reads one TOML file. `data_dir`, `socket` and the snapshot `directory` are necessary.

```toml
data_dir = "/path/to/personal/data"
socket = "/path/to/personal/run/socket"

[snapshots]
directory = "/Volumes/backup/trasker"   # must exist; `init` creates the usual one
keep = 7                                # the default
```

- **What belongs here.** This file holds the facts about the computer, such as paths. A rule about the content of the workspace belongs in the store. There, a change needs `admin` and makes an event, and a restore keeps it. The first version has no such setting.
- **Changes.** A user stops the server, edits the file, and starts the server again. After an edit of `socket` while the server runs, `stop` still finds the server, and `start` says to stop it first. After an edit of `data_dir`, no command can know which server is the old one. `stop` and `start` then refuse, and name the process on the socket. If both changed, neither command finds the old server. The HTTP API cannot read or change it. Thus an admin token cannot make the server write to a different path.
- **Paths.** Each path in the file is absolute, because the server does not run in the directory of the user.
- **Unknown keys.** The server refuses to start, and names the key. Otherwise a spelling mistake in the snapshot settings has no visible effect.
- **A different file.** Each command that takes a workspace name also accepts `--config` with a path. The server ignores `TRASKER_CONFIG`, which belongs to the client.

### Files

macOS and Linux use the same locations. Both programs obey `XDG_CONFIG_HOME` and `XDG_DATA_HOME`.

| Path | Contents |
| --- | --- |
| `~/.config/trasker/cli/config.toml` | The [client configuration](#client-configuration), for all workspaces |
| `~/.config/trasker/server/<workspace>.toml` | The [server configuration](#server-configuration) of one workspace |
| `~/.local/share/trasker/<workspace>/data/` | The database, its lock, the artifacts and `server.log`. After a restore, the directory is `data-<time>/`. |
| `~/.local/share/trasker/<workspace>/snapshots/` | The snapshots |
| `~/.local/share/trasker/<workspace>/tokens/` | One file for each secret, such as `human` and `agent` |
| `~/.local/share/trasker/<workspace>/run/socket` | The socket |

- **Tokens** are not in `~/.config`, because many users keep that directory in a repository.
- **The socket** is not in `XDG_RUNTIME_DIR`, because Linux can delete that directory while the server runs. The socket has its own directory, so a container can get it without the data.
- **One directory for each workspace** makes a workspace easy to [remove](#remove-a-workspace). All worktrees use the same server.

### Identity

The token decides the actor and the kind. A client cannot send a different actor or kind as text, because the server does not trust such a value.

- **Default.** `trasker init` sets the `agent` token as the default. Thus a caller that selects nothing does not get the access of the admin. Later, MCP also uses the `agent` token, and the terminal UI uses the `human` token.
- **Act as the human.** Use `--as human`, or a shell alias such as `alias tg='trasker --as human'`. Do not export `TRASKER_AS=human`. Each agent that starts from that shell inherits it, and then acts as the admin.
- **Names.** The name of a saved token exists only in the client configuration. It is not the handle of an actor. `--as` does not search the actors on the server.
- **Save a token.** `trasker token create <actor> --save <name>` writes the secret to a file in the [tokens directory](#files) and adds the name to the client configuration. It does not print the secret. It never changes `default_as`. Without `--name`, the token on the server gets the saved name too.
  - A new saved name has 1 to 100 letters, digits, `-`, `_` and `.`. It starts with a letter or a digit, because it is also the name of the file.
  - The file goes in the tokens directory of the local workspace name. If the file exists but the configuration does not name it, the client refuses, also with `--replace`. A different configuration can use that file.
  - Before it sends the command, the client checks that the name is free and that it can write both files. If the name exists, it refuses with `saved_token_exists`, unless the caller gives `--replace`.
  - `--replace` overwrites the file of a saved name after the server made the new token. It does not revoke the old token. It prints the other tokens of that actor that still operate. The file keeps its place, also behind a symbolic link.
  - It needs a workspace from the client configuration. Thus it refuses with a replaced connection.
  - If the save fails after the server made the token, the client removes the new file and gives the error `secret_not_saved`. The message gives the token to revoke. It does not print the secret.
- **Unknown name.** If no saved token has the name, the client refuses before it contacts the server. It lists the saved names.
- **Two selections.** `--as` replaces both variables. If `TRASKER_AS` and `TRASKER_TOKEN` are both set without `--as`, the client refuses.
- **No second choice.** If the selected token is missing or not valid, the command fails. It never uses the default token instead.
- **Secrets.** Each secret is in its own file, which only the user of the computer can read. Thus a sandbox can hide the human token and leave the agent token readable.

### Agents and sandboxes

`trasker` does not know which program runs an agent. Each such program must provide three things:

1. **A token.** Use the default, `TRASKER_AS` or `TRASKER_TOKEN`. A program that calls the HTTP API directly puts the token in each request. The API has no default identity.
2. **A session name** for each worker, also for each subagent. Workers can share one token.
3. **Access to the connection.**

If a sandbox contains the agent:

- Permit the one socket, if the sandbox can do that. Start the server first, outside the sandbox. Install only `trasker` in the sandbox.
- Otherwise, run `trasker` outside the sandbox, for example as a tool that the program provides. `trasker` then has the full access of the user.
- Block the file of the human token.

The [guide](guide.md) teaches an agent how to use the commands, and what to do if no server answers. The identity does not depend on it.

### Local server

| Command | Function |
| --- | --- |
| `trasker-server start <workspace>` | Starts the server in the background, and returns when the server is [ready](api.md#state-of-the-server-first). If the server already runs, the command succeeds and changes nothing. |
| `trasker-server run <workspace>` | Runs the server in the foreground, for `launchd`, `systemd` or a container |
| `trasker-server stop <workspace>` | Stops the server, and returns when it no longer uses the store. If no server runs, the command succeeds and says so. |
| `trasker-server list` | Lists the workspaces that have a server configuration |
| `trasker-server snapshots <workspace>` | Lists the [snapshots](#restore-a-workspace-first) |
| `trasker-server restore <workspace>` | Makes a new store from a [snapshot](#restore-a-workspace-first) |
| `trasker-server reset-token <workspace>` | Replaces a [lost admin token](#reset-a-lost-admin-token-first) |

- **The client never starts a server.** If it cannot reach one, it stops with the exit code `4` and explains the cause:

  | Cause | Message |
  | --- | --- |
  | The socket file is missing (`ENOENT`), or no server listens on it (`ECONNREFUSED`) | No server answers. If it is on this computer, start it with `trasker-server start <workspace>`, outside any sandbox. `trasker-server list` shows the names. |
  | `EPERM` or `EACCES` | A sandbox or a file permission blocks the socket. A server can still be running. The message does not suggest a start. |

- **The log.** `run` writes its log to standard error. `start` adds it to `server.log` in the data directory. If the server stops before it is ready, `start` shows the reason from the log.
- **A store in use.** `run` stops with the exit code `3`. Thus `start` knows that a different server won, and waits for that one.
- **How `stop` finds the server.** It sends `SIGTERM` only if two sources name the same process:

  1. It connects to the socket, and the operating system names the process that listens. It uses the socket that the server wrote in `store.lock`, and then the one in the configuration.
  2. It reads the process number in `store.lock`. The owner of the lock writes it there. The two values are valid only while the lock is held, because an old number could belong to a different program.

  If no process holds the lock, no server uses the store. If a program still listens on the socket in the configuration, `stop` fails and names its process, but sends no signal. It can be the server of a different workspace, or the server of this one before an edit of `data_dir`. If the lock is held but the two numbers differ, or `store.lock` has no number, `stop` waits: the server starts or stops, or an offline command uses the store. After 30 seconds it fails, and sends no signal. It sends the signal immediately after the check of the lock. The operating system could give the number to a new process only in that short time.

  The server first removes its socket file. It then gives open connections 10 seconds to end.
- **How `start` finds the server.** It makes the same comparison, and accepts only an answer from the server of this workspace.
- **Containers.** A container has its own process numbers. If the server runs in a container, use `start` and `stop` in the same container.
- **A socket in use.** Before `run` removes an old socket file, it connects to it. If a process listens, `run` refuses with the exit code `1` and names the socket and the process. While it checks and replaces the file, it locks the directory of the socket. Thus two workspaces with the same socket path cannot remove the socket of each other. It waits a maximum of 10 seconds for this lock, and then refuses. The lock needs read permission on the directory.
- **A full socket.** On macOS, a process that listens refuses a connection while its queue is full. `run` then sees an old socket file, and replaces it. This needs a different process with the same socket path and very many new connections at the same moment, so the design accepts it.
- A stop leaves no mark. Any user of the computer account can start the server again, and an agent can too.
- With SQLite, a lock permits only one server for each store. The server gets the lock before it removes an old socket file. Thus two callers can start it at the same time without damage.
- `restore` holds the lock of the old store until it is complete. Thus no one can start the old server during a restore.
- The server is independent of the process that started it. It does not stop when an agent stops. But a server that starts inside a sandbox keeps the limits of that sandbox, so start it outside.
- The socket path must be short, because macOS permits only 104 bytes.
- The server refuses a client that uses a different [version of the API](api.md#versions-first). The client then explains how to restart the server.
- The server operates until a user stops it.
- The data directory must be on a local disk. SQLite cannot use WAL mode on a network disk.

## Listener [first]

The listener runs one command for each event of a [subscription](events.md#subscription-first). It has no other output, and no configuration.

```sh
trasker subscription create on-close --as notifier \
  --type task.status_changed:done --type task.status_changed:canceled
trasker listener run on-close --as notifier -- ./notify.sh
```

A command can do all other work. For example, it can send a web request with `curl`, or publish the event to a local message service for a web UI.

- **Filter.** The [filter](events.md#filters-first) belongs to the subscription. The listener has no filter of its own.
- **Command.** The words after `--` are a program and its arguments. The listener starts the program directly, without a shell. For a pipe, use `-- sh -c '...'`.
- **Many listeners.** Each `listener run` follows one subscription. For a second command, start a second listener with its own subscription.

### Set up a listener

Give each listener its own actor. An admin does this one time:

```sh
trasker actor create notifier --kind agent --as human
trasker grant give notifier read --lane SHOP --as human
trasker token create notifier --save notifier --as human
```

- `read` is sufficient for a command that only sends a notice. A command that adds comments needs `comment`.
- `listener run` refuses the default token of the configuration. The caller must give `--as`, `TRASKER_AS` or `TRASKER_TOKEN`. The listener ignores the events of its own actor. With the token `agent`, it would thus miss each task that the local agent closes.
- The refusal has the code `identity_not_selected`. It says to use a separate actor.

### Run the command

- The listener runs one command at a time, in event order. A slow command thus delays the next one.
- **The command gets the event as JSON on standard input.** The listener never puts event text in the arguments or in an environment variable. Otherwise the title of an email could run code.
- The output of the command goes to the output of the listener. The listener writes its own messages to standard error.
- When the command ends, the listener acknowledges the event.
- If a command fails, the listener writes the failure to its output and continues with the next event. It does not try again.
- A command has a limit of 60 seconds. `--command-timeout 10m` changes it. At the limit, the listener asks the command and its child processes to stop. After 10 more seconds, it kills them. This is a failure.
- The listener continues to read the stream while a command runs. Thus the server does not close the stream. It keeps a maximum of 1,000 events in memory.

**Environment of the command**

| Variable | Value |
| --- | --- |
| `TRASKER_CONNECTION`, `TRASKER_TOKEN` | The connection and the token of the listener |
| `TRASKER_CAUSED_BY` | The `id` of the event |
| `TRASKER_AS` | Removed |

The `trasker` command line reads these values. Thus it operates as the actor of the listener, not as the default agent, and it sets `caused_by`.

**Loops.** The listener acknowledges the events of its own actor and does not run the command for them. Thus a command that adds a comment does not start itself again. No option changes this. Two listeners with different actors can still cause a loop. A listener can also cause one through calculated events, because the `system` actor causes them. `caused_by` shows such loops.

### Keep a listener running

`listener run` stays in the foreground. A terminal, `launchd` or `systemd` keeps it running.

| Event | What the listener does |
| --- | --- |
| No server answers, at the start or later | Says so one time, and tries again until a server answers. The wait grows from 1 to 30 seconds. |
| The connection stops while a command runs | Lets the command end. When a server answers, it acknowledges the event first. |
| An error that a new try cannot correct, such as `token_invalid`, `subscription_stopped`, `subscription_in_use` or `connection_blocked` | Stops with the [exit code](command-line.md#output-first) of the error |
| A user stops the listener | Stops the command as at the time limit, but does not acknowledge the event. The command gets the event again at the next start. |

- After a crash, a command can also get the same event again.
- After a [restore](storage.md#snapshots-and-restore-first), each subscription is stopped. The owner must use `subscription start` before the listener operates again.
- The listener is a best-effort tool. A program that must not miss work must follow the stream itself.

The listener connects again itself. Thus the supervisor must start it again only after a crash. If the supervisor starts it after each error, a revoked token causes a loop.

For `systemd`, use `~/.config/systemd/user/trasker-on-close.service`:

```ini
[Service]
ExecStart=%h/.local/bin/trasker listener run on-close --workspace personal --as notifier -- %h/bin/notify.sh
Restart=on-abnormal

[Install]
WantedBy=default.target
```

For `launchd`, use `~/Library/LaunchAgents/trasker.on-close.plist`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>trasker.on-close</string>
  <key>ProgramArguments</key>
  <array>
    <string>/Users/me/.local/bin/trasker</string>
    <string>listener</string><string>run</string><string>on-close</string>
    <string>--workspace</string><string>personal</string>
    <string>--as</string><string>notifier</string>
    <string>--</string>
    <string>/Users/me/bin/notify.sh</string>
  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>Crashed</key><true/></dict>
  <key>StandardErrorPath</key><string>/tmp/trasker-on-close.log</string>
</dict>
</plist>
```

Use full paths. Give `--workspace`, because neither program starts in a [directory](#directories) of the configuration.

A program that needs many events quickly can read the event stream of the HTTP API directly, and not start a process for each event. The command [`event follow`](command-line.md#follow-events-first) also prints the stream as one line of JSON for each event. The web UI [later] uses the stream.
