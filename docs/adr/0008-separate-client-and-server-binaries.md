# Separate client and server binaries

The project builds two binaries, as Postgres has `psql` and `postgres`. `trasker` is the client, with the command line and the listener. `trasker-server` owns the store. Each one has its own configuration, and they share only the HTTP API. The compiler then keeps store code out of the client, and a sandbox or a container needs only the client.

This does not limit an agent that has the same user account, because it can run both. Tokens and file permissions are the limit.

## Considered Options

- **One binary with a mode for each function.** It is simpler to install, and one `init` can do the full setup. But only a review keeps the modes separate, and each sandbox also gets the server.
- **A client that starts the server.** The first command after a restart of the computer then works. But the client must know the server configuration, and it needs rules to prevent a start inside a sandbox or during a restore.

## Consequences

- The first setup has more steps: `trasker-server init`, `trasker-server start` and `trasker init`.
- After a restart of the computer, someone must start the server, or a service manager must do it.
