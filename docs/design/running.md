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
3. It saves the two tokens in the user configuration: one of the kind `human`, and one of the kind `agent`. It sets the default token of each client.
4. It offers a starter set of labels for the agent skills, such as `ready-for-agent`.
5. In a repository, it writes a small file that names the server and the default lane. The file contains no secret and no path, so the user can commit it.

- **Identity.** The token decides the identity. See [Client settings](#client-settings).
- **More repositories.** A command adds a lane for a different repository, gives the local agent `work` on it, and writes its file. It needs the token of an admin.
- **Default lane.** In a repository with this file, commands use its lane, unless the user names a different one.
- **Many stores.** The user configuration connects each server name to a data directory, a socket and its identities.
- **Disposable project.** Use `trasker init` with a new server name and its own data directory. To remove such a project, stop its server, and delete that directory and its entry in the configuration. If its snapshots are in a different directory, delete them too.

This separation prevents mistakes. It does not stop an agent that has the same user account and looks for the admin token.

## Connections

**HTTP API.** The server has one HTTP API with JSON messages. The body of a file upload or download is the file itself, not JSON. The command line, the listener, scripts and the later user interfaces all use it. There is no second, private protocol.

- Each command and query of the model has one request. For example, `POST /tasks/ENG-40/take` takes a task.
- The event stream uses the same API, as a response that stays open.
- Locally, the API uses a Unix socket. By default, the server opens no network port.
- Remote connections come later, as the first work after the first version. Until then, an agent on a different computer, such as a cloud agent, cannot use the tracker. Remote connections use a host and port, and the configuration must switch them on.
- A remote connection must use HTTPS, because each request contains the token. The server must refuse a remote address without it.

**MCP [later].** The server can also offer MCP for agents, as an option. Until then, agents use the command line. MCP uses the same operations as the HTTP API. MCP tool names have a prefix. Many agents have their own tools for tasks, and the names could conflict.

### Client settings

- The client uses the name of a saved server in its configuration. Later, it can also use a host and port.
- **Token.** The token decides the actor and the kind. A client selects it in this order:
  1. The saved token that the user names in the command or in the user interface.
  2. The token in an environment variable.
  3. The default token of this client in the configuration.
- **Default token of each client.** `trasker init` sets the `human` token for the command line. Later, it also sets the `agent` token for MCP and the `human` token for the terminal UI. A user can change each default.
- **Override.** A client can use only a token that it has. It cannot send a different actor or kind as text, because the server does not trust such a value.
- **Agents.** An agent that uses the command line must select its own token, with `--as <token name>` or the environment variable. The setup guide tells the user to set the environment variable in the settings of the agent tool, in a file that is not committed. A skill is the second guard. An agent that has neither acts as the human admin, and the history records it as the human.
- **Session.** The command line takes the session name from `--session`, then from `TRASKER_SESSION`. Without one, `take` and `next` print a warning.
- **Expected values.** The command line reads the task version and the expected holder itself, and sends them. If a command replaces a title or a description, the caller must give the version that it read.
- By default, the local store and socket are in the user directory, not in a repository. Thus all worktrees use the same server.

### Local server

- If the selected local server does not answer, the client starts it. The client never starts a remote server.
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
- **Loops.** The listener gives the command the event identifier in an environment variable. It also gives the command its own server name and token in the same way. The `trasker` command line reads these values. It sets `caused_by`, and it operates as the actor of the listener, not as the default human. By default, the listener ignores events that its own actor caused. Thus a command that adds a comment does not start itself again.
- Two listeners with different actors can still cause a loop. A listener can also cause one through calculated events, because the `system` actor causes them. `caused_by` shows such loops.
- **The listener must send the event to a command as JSON on standard input.** It must never put event text in the command itself. Otherwise the title of an email could run code.

A program that needs many events quickly can read the event stream of the HTTP API directly, and not start a process for each event. The command line can also print the stream as one line of JSON for each event. The web UI [later] uses the stream.
