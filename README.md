# trasker

[![Continuous integration](https://github.com/gregjoy1/trasker/actions/workflows/CI.yml/badge.svg)](https://github.com/gregjoy1/trasker/actions/workflows/CI.yml)

> [!WARNING]
> `trasker` is not complete. Agents and humans can create, find, take and close tasks in lanes, and read the events. The [build plan](docs/first-version.md) lists the parts that do not exist yet.

`trasker` is a small, local task tracker for humans and agents. It is two small programs, a command line and a server, with one data directory. To discard everything, delete the directory.

- **Share work safely.** Many agents can ask for the next task at the same time, and each gets a different one.
- **Keep humans in the loop.** Agents ask questions on a task. You see the open questions in one place and answer them.
- **See what happened.** Each change adds a permanent event that says who changed what.
- **Extend it.** Other programs follow the events and send commands through one HTTP API.

`trasker` records work. It never starts, schedules or stops an agent.

## Download

Each [release](https://github.com/gregjoy1/trasker/releases) has one archive for each platform. The archive contains two programs:

- `trasker`: the command line
- `trasker-server`: the server

## Build from source

Install [Rust](https://www.rust-lang.org/tools/install). `rust-toolchain.toml` selects the version.

```bash
cargo build --release
./target/release/trasker --version
./target/release/trasker-server --version
```

## Contribute

```bash
make setup   # enable the git hooks, once per clone
make fmt     # format the code
make check   # run every check that CI runs
```

`make check` needs [cargo-machete](https://github.com/bnjbvr/cargo-machete) and [jq](https://jqlang.org).

To release, set `version` in `Cargo.toml`, merge it, and push a tag with the same version, such as `0.1.0`. GitHub Actions builds both programs, puts them in one archive for each platform, and publishes the release.

## Documentation

| Document | Contents |
| --- | --- |
| [Vision](docs/vision.md) | Why the project exists, and its use cases |
| [Glossary](GLOSSARY.md) | The words that the project uses |
| [Design](docs/design/README.md) | The rules that the program must obey |
| [First version](docs/first-version.md) | The build order and the checks for each step |
| [Decisions](docs/adr) | Why the architecture has its form |

## License

[MIT](LICENSE)
