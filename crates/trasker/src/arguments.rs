use std::{num::NonZeroU32, path::PathBuf};

use clap::{Args, Parser, Subcommand};

use crate::commands::{
    actor::ActorCommand, artifact::ArtifactCommand, comment::CommentCommand, event::EventCommand,
    grant::GrantCommand, init::InitArguments, label::LabelCommand, lane::LaneCommand,
    project::ProjectCommand, question::QuestionCommand, relation::RelationCommand,
    search::SearchArguments, status::StatusCommand, summary::SummaryArguments, task::TaskCommand,
    token::TokenCommand, workspace::WorkspaceCommand,
};

/// Tracks the work of humans and agents.
#[derive(Debug, Parser)]
#[command(name = "trasker", version)]
pub(crate) struct Arguments {
    #[command(flatten)]
    pub(crate) common: CommonArguments,

    #[command(subcommand)]
    pub(crate) command: Command,
}

/// Each variable in `selection.rs` can give the same value as its flag.
#[derive(Debug, Args)]
#[command(next_help_heading = "Common options")]
pub(crate) struct CommonArguments {
    /// Read this client configuration, not the usual one [variable: `TRASKER_CONFIG`]
    #[arg(long, global = true, value_name = "FILE")]
    pub(crate) config: Option<PathBuf>,

    /// Use this workspace of the client configuration [variable: `TRASKER_WORKSPACE`, except for
    /// `init`]
    #[arg(long, global = true, value_name = "NAME")]
    pub(crate) workspace: Option<String>,

    /// Use this server, such as `unix:///path/to/socket` [variable: `TRASKER_CONNECTION`]
    #[arg(long, global = true, value_name = "ADDRESS")]
    pub(crate) connection: Option<String>,

    /// Act with this saved token [variable: `TRASKER_AS`]
    #[arg(long = "as", global = true, value_name = "TOKEN")]
    pub(crate) saved_token: Option<String>,

    /// Name the worker that sends the command [variable: `TRASKER_SESSION`]
    #[arg(long, global = true, value_name = "NAME")]
    pub(crate) session: Option<String>,

    /// Wait this time for each reply. Without it, 30 seconds [variable: `TRASKER_TIMEOUT`,
    /// except for the transfer of a file, where the limit is for the time without data]
    #[arg(long, global = true, value_name = "SECONDS")]
    pub(crate) timeout: Option<NonZeroU32>,

    /// Name this command, so that the same command with the same name changes
    /// nothing. Use it to repeat a command whose reply was lost
    #[arg(long, global = true, value_name = "ID")]
    pub(crate) request_id: Option<String>,

    /// Print JSON for programs
    #[arg(long, global = true)]
    pub(crate) json: bool,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Connect this directory to a workspace and a lane. It ignores the variables
    /// `TRASKER_WORKSPACE` and `TRASKER_LANE`, because the connection stays after a
    /// variable is gone
    Init(InitArguments),
    /// The users of the tracker: humans, agents and importers
    #[command(subcommand)]
    Actor(ActorCommand),
    /// Files and links that work uses or produces, such as reports and pull requests
    #[command(subcommand)]
    Artifact(ArtifactCommand),
    /// Messages on tasks
    #[command(subcommand)]
    Comment(CommentCommand),
    /// The history: a permanent record of each change
    #[command(subcommand)]
    Event(EventCommand),
    /// What each actor can do, and where
    #[command(subcommand)]
    Grant(GrantCommand),
    /// Print the guide for agents: how to work with trasker. It needs no server
    Guide,
    /// Words that classify tasks
    #[command(subcommand)]
    Label(LabelCommand),
    /// Permanent areas of work
    #[command(subcommand)]
    Lane(LaneCommand),
    /// Outcomes that need many tasks, also from different lanes
    #[command(subcommand)]
    Project(ProjectCommand),
    /// Questions to one actor on a task
    #[command(subcommand)]
    Question(QuestionCommand),
    /// Links between tasks
    #[command(subcommand)]
    Relation(RelationCommand),
    /// Find tasks, comments, questions, projects and artifacts by their words. The
    /// best match is first. It does not find words in files or in metadata. For
    /// metadata, use `task list --metadata`
    Search(SearchArguments),
    /// The steps in the workflow of a lane. `lane show` lists them
    #[command(subcommand)]
    Status(StatusCommand),
    /// Show what waits for you, the held tasks and the recent changes. Start with
    /// it: a reply to an older session can wait there. The commands in it have no
    /// common options, so add those that you use, such as `--as` and `--session`
    Summary(SummaryArguments),
    /// Units of work
    #[command(subcommand)]
    Task(Box<TaskCommand>),
    /// Secrets that prove which actor sends a command
    #[command(subcommand)]
    Token(TokenCommand),
    /// The full contents of one store
    #[command(subcommand)]
    Workspace(WorkspaceCommand),
}
