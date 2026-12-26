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
}
