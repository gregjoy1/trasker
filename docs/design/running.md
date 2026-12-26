# Running trasker

The modes of the program, the first start, connections and the listener.

## One program, separate modes [first]

One Rust binary contains all modes. The arguments select the mode.

| Mode | Function |
| --- | --- |
| Server | Owns the store. Enforces all rules. Runs without a user interface by default. |
| Client | The [command line](command-line.md) for humans and agents. It sends commands and queries to a server. |
| Listener | Follows the event stream and runs a shell command for each event. |

Each mode is as separate and simple as possible:

- Only the server and the offline commands use `trasker-operations` and the drivers.
- The client and the listener use only the HTTP API of the server.
- Each mode has its own module, and later its own crate. See [Crates](architecture.md#crates).

In the first version, one server is the only writer, so agents in many worktrees do not conflict.

### Offline commands

Three commands open a store without a server: `init`, `restore` and the reset of a lost token. They use the same lock as the server. Thus they refuse to operate while a server uses the store.

## Start a workspace [first]

`trasker init` makes a new workspace. It does these steps:

1. It creates the data directory. Only the user of the computer can read it.
2. It creates one human admin, one first lane, and one agent with `work` on that lane.
3. It saves the two tokens under the names `human` and `agent`, and adds the workspace to the [client configuration](#client-configuration). The default is `agent`. It tells the user to act as the human with `--as human`.
4. It offers a starter set of labels for the agent skills, such as `ready-for-agent`.
5. In a repository, it writes a small file that names the workspace and the default lane. The file contains no secret and no path, so the user can commit it.

- **Identity.** The token decides the identity. See [Identity](#identity).
- **More repositories.** A command adds a lane for a different repository, gives the local agent `work` on it, and writes its file. It needs the token of an admin.
- **Default lane.** In a repository with this file, commands use its lane, unless the user names a different one.
- **Many workspaces.** The client configuration gives each workspace its connection, data directory and tokens.
- **Disposable project.** Use `trasker init` with a new workspace name and its own data directory. To remove such a project, stop its server, and delete that directory and its entry in the configuration. If its snapshots are in a different directory, delete them too.

This separation prevents mistakes. It does not stop an agent that has the same user account and looks for the admin token.

## Connections

**HTTP API.** The server has one HTTP API with JSON messages. The body of a file upload or download is the file itself, not JSON. The command line, the listener, scripts and the later user interfaces all use it. There is no second, private protocol.

- Each command and query of the model has one request. For example, `POST /tasks/ENG-40/take` takes a task.
- The event stream uses the same API, as a response that stays open.
- Locally, the API uses a Unix socket. By default, the server opens no network port.
- Remote connections come later, as the first work after the first version. Until then, an agent on a different computer, such as a cloud agent, cannot use the tracker. Remote connections use a host and port, and the configuration must switch them on.
- A remote connection must use HTTPS, because each request contains the token. The server must refuse a remote address without it.

**MCP [later].** The server can also offer MCP for agents, as an option. Until then, agents use the command line. MCP uses the same operations as the HTTP API. MCP tool names have a prefix. Many agents have their own tools for tasks, and the names could conflict.

### Client configuration

The client reads one TOML file. It gives each workspace a connection and its saved tokens.

```toml
default_workspace = "trasker"

[workspaces.trasker]
connection = "unix:///path/to/socket"
data_dir = "/path/to/data"     # only where the client can start the server
default_as = "agent"

[workspaces.trasker.tokens]    # a name for each token, and the file with its secret
human = "/path/to/human-token"
agent = "/path/to/agent-token"
```

The client finds each value separately, in this order: the flag, the variable, the repository file, the configuration. The repository file can give only the workspace and the lane.

| Value | Flag | Variable | In the configuration |
| --- | --- | --- | --- |
| Configuration file | `--config` | `TRASKER_CONFIG` | |
| Workspace | `--workspace` | `TRASKER_WORKSPACE` | `default_workspace` |
| Connection | `--connection` | `TRASKER_CONNECTION` | `connection` |
| Saved token, by name | `--as` | `TRASKER_AS` | `default_as` |
| Secret of a token | None, because other processes can read arguments | `TRASKER_TOKEN` | |
| Session | `--session` | `TRASKER_SESSION` | |

- **Different setups.** A different file can hold a different setup, for example for a sandbox or to test one agent.
- **Missing file.** If the caller names a configuration file that does not exist, the client refuses. It does not use the usual file.
- **Network.** A connection can later be `https://host:port`. The first version refuses it with a clear message.
- **Replaced connection.** If a flag or a variable replaces the connection, the client refuses to send a saved token. The caller must also give `TRASKER_TOKEN`. Otherwise a wrong address could receive the secret of a different server.
- **Session.** Without a session name, `take` and `next` print a warning.
- **Expected values.** The command line reads the task version and the expected holder itself, and sends them. If a command replaces a title or a description, the caller must give the version that it read.
- By default, the local store and socket are in the user directory, not in a repository. Thus all worktrees use the same server.

### Identity

The token decides the actor and the kind. A client cannot send a different actor or kind as text, because the server does not trust such a value.

- **Default.** `trasker init` sets the `agent` token as the default. Thus a caller that selects nothing does not get the access of the admin. Later, MCP also uses the `agent` token, and the terminal UI uses the `human` token.
- **Act as the human.** Use `--as human`, or a shell alias such as `alias tg='trasker --as human'`. Do not export `TRASKER_AS=human`. Each agent that starts from that shell inherits it, and then acts as the admin.
- **Names.** The name of a saved token exists only in the configuration. It is not the handle of an actor. `--as` does not search the actors on the server.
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

- Permit the one socket, if the sandbox can do that. Start the server first, outside the sandbox. Give the agent a configuration without `data_dir`, so that its client never starts a server.
- Otherwise, run `trasker` outside the sandbox, for example as a tool that the program provides. `trasker` then has the full access of the user.
- Block the file of the human token.

A skill teaches an agent the commands. The identity does not depend on it.

### Local server

- The client starts the server only if all these conditions are true:
  1. The configuration gives a `data_dir` for the workspace.
  2. No flag or variable replaces the connection.
  3. The socket file is missing (`ENOENT`), or no server listens on it (`ECONNREFUSED`).
- If the socket gives `EPERM` or `EACCES`, a sandbox or a file permission blocks it. A server can still be running. The client does not start one. It stops with the exit code `4` and explains the cause.
- If the client cannot write to the data directory, it does not try again. It stops with the exit code `4` and explains the cause.
- If a user stops the server with the stop command, the automatic start does not operate. A user must start the server again. Thus an agent cannot start it during a restore or a removal.
- The automatic start never makes a new workspace. If there is none, the client tells the user to run `trasker init`.
- With SQLite, a lock permits only one server for each store. The server gets the lock before it removes an old socket file. Thus two clients can start it at the same time without damage.
- The server is independent of the process that started it. It does not stop when an agent stops.
- The socket path must be short, because macOS permits only 104 bytes.
- The client and the server compare their protocol versions. If they differ, the client explains how to restart the server.
- The server operates until a user stops it.
- The data directory must be on a local disk. SQLite cannot use WAL mode on a network disk.

## Listener [first]

The listener has one output: it runs a configured shell command for each event.

A command can do all other work. For example, it can send a web request with `curl`, or publish the event to a local message service for a web UI.

- The configuration can have many listeners. Each one has a filter and a command.
- The listener uses a `Subscription`, so it continues from its saved position after a restart.
- A user starts the listener. It has its own actor, token and grants.
- It runs one command at a time, in event order. A slow command thus delays the next one. A time limit stops a command that does not end.
- If a command fails, the listener records the failure in its own output and continues with the next event. It does not try again.
- After a crash, a command can get the same event again.
- Thus the listener is a best-effort tool. A program that must not miss work must follow the stream itself.
- **Loops.** The listener gives the command the event identifier in an environment variable. It also gives the command its own connection and token, in `TRASKER_CONNECTION` and `TRASKER_TOKEN`, and removes `TRASKER_AS`. The `trasker` command line reads these values. It sets `caused_by`, and it operates as the actor of the listener, not as the default agent. By default, the listener ignores events that its own actor caused. Thus a command that adds a comment does not start itself again.
- Two listeners with different actors can still cause a loop. A listener can also cause one through calculated events, because the `system` actor causes them. `caused_by` shows such loops.
- **The listener must send the event to a command as JSON on standard input.** It must never put event text in the command itself. Otherwise the title of an email could run code.

A program that needs many events quickly can read the event stream of the HTTP API directly, and not start a process for each event. The command line can also print the stream as one line of JSON for each event. The web UI [later] uses the stream.
