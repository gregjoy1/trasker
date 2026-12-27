use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

/// Owns the workspaces of trasker on this computer.
#[derive(Debug, Parser)]
#[command(name = "trasker-server", version)]
pub(crate) struct Arguments {
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Make a new workspace
    Init(InitArguments),
    /// Start the server of a workspace in the background, and wait until it is ready
    Start(ServerArguments),
    /// Run the server of a workspace in the foreground
    Run(ServerArguments),
    /// Stop the server of a workspace
    Stop(ServerArguments),
    /// List the workspaces that have a server configuration
    List,
}

#[derive(Debug, Args)]
pub(crate) struct InitArguments {
    /// The name of the workspace: lowercase letters, digits and single hyphens
    pub(crate) workspace: String,

    /// The permanent handle of the human, such as `greg`
    #[arg(long)]
    pub(crate) handle: Option<String>,

    /// Accept the permanent handle, and do not ask
    #[arg(long)]
    pub(crate) yes: bool,

    /// Write the server configuration to this file, not to the usual one
    #[arg(long, value_name = "FILE")]
    pub(crate) config: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub(crate) struct ServerArguments {
    /// The name of the workspace
    pub(crate) workspace: String,

    /// Read this server configuration, not the usual one
    #[arg(long, value_name = "FILE")]
    pub(crate) config: Option<PathBuf>,
}
