use clap::{Args, Subcommand};
use trasker_protocol::{ShowWorkspace, UpdateWorkspace, Workspace};

use super::call;
use crate::{
    arguments::CommonArguments, error::ClientError, output::Output, text_argument::TextArguments,
};

#[derive(Debug, Subcommand)]
pub(crate) enum WorkspaceCommand {
    /// Show the name of the workspace in its store. `--json` also gives its
    /// identifier
    Show,
    /// Change the name of the workspace in its store. It changes no file. It needs
    /// `admin` on the workspace
    Update(UpdateArguments),
}

#[derive(Debug, Args)]
pub(crate) struct UpdateArguments {
    /// The new name: 1 to 32 lowercase letters, digits and single hyphens. It
    /// starts with a letter. `-` reads standard input
    #[arg(long)]
    name: String,
}

pub(super) fn run(
    command: WorkspaceCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    match command {
        WorkspaceCommand::Show => call(common, output, &ShowWorkspace {}, name),
        WorkspaceCommand::Update(arguments) => {
            call(common, output, &update(arguments)?, name)?;
            output.notice(
                "local_names_stay",
                "This name is only for display. The client configuration, the server \
                 configuration and the directories keep the name that they have. Use that name \
                 for --workspace and for trasker-server.",
            );

            Ok(())
        }
    }
}

fn update(arguments: UpdateArguments) -> Result<UpdateWorkspace, ClientError> {
    Ok(UpdateWorkspace {
        name: TextArguments::default().one_line(arguments.name)?,
    })
}

fn name(workspace: &Workspace) -> String {
    workspace.name.clone()
}
