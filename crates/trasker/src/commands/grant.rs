use clap::{Args, Subcommand};
use trasker_protocol::{
    Choice, GiveGrant, Grant, GrantScope, Level, ListGrants, Page, RevokeGrant,
};

use super::{PageArguments, call, choices, key, list};
use crate::{arguments::CommonArguments, error::ClientError, output::Output, selection::Selection};

#[derive(Debug, Subcommand)]
pub(crate) enum GrantCommand {
    /// Give an actor a level on one lane, on one project or on the whole
    /// workspace. It needs `admin` there. An actor has the sum of its grants
    Give(GiveArguments),
    /// List your grants, and all grants where you have `admin`
    List(PageArguments),
    /// End a grant. Access stops with the next command. It needs `admin` on the
    /// lane, the project or the workspace of the grant
    Revoke(RevokeArguments),
}

#[derive(Debug, Args)]
pub(crate) struct GiveArguments {
    /// The handle of the actor, or its identifier
    actor: String,

    /// How much the actor can do. `submit` only creates tasks
    #[arg(value_parser = choices::<Level>())]
    level: Level,

    #[command(flatten)]
    scope: ScopeArguments,
}

/// What the grant covers. No directory and no variable selects it, so that no one
/// gives access by mistake.
#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
struct ScopeArguments {
    /// The key of the lane that the grant covers. The lane of the directory and
    /// `TRASKER_LANE` have no effect here
    #[arg(long, value_name = "KEY")]
    lane: Option<String>,

    /// The name of the project that the grant covers, in any case, or its
    /// identifier. It gives no access to the tasks of the project
    #[arg(long, value_name = "NAME")]
    project: Option<String>,

    /// Cover everything in the workspace, also each later lane and project
    #[arg(long)]
    whole_workspace: bool,
}

#[derive(Debug, Args)]
pub(crate) struct RevokeArguments {
    /// The identifier of the grant, from `grant list`
    grant: String,
}

pub(super) fn run(
    command: GrantCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    match command {
        GrantCommand::Give(arguments) => call(common, output, &give(arguments), row),
        GrantCommand::List(page) => {
            let selection = Selection::find(common)?;

            list(&selection, output, page, |page| ListGrants { page }, rows)
        }
        GrantCommand::Revoke(RevokeArguments { grant }) => {
            call(common, output, &RevokeGrant { grant }, row)
        }
    }
}

fn give(arguments: GiveArguments) -> GiveGrant {
    let GiveArguments {
        actor,
        level,
        scope:
            ScopeArguments {
                lane,
                project,
                whole_workspace,
            },
    } = arguments;

    GiveGrant {
        actor,
        level,
        lane: lane.map(|lane| key(&lane)),
        project,
        whole_workspace,
    }
}

fn rows(page: &Page<Grant>) -> String {
    if page.items.is_empty() {
        return "No grants.".to_owned();
    }

    page.items.iter().map(row).collect::<Vec<_>>().join("\n")
}

fn row(grant: &Grant) -> String {
    let scope = match &grant.scope {
        GrantScope::Workspace => "workspace",
        GrantScope::Lane(lane) => &lane.key,
        GrantScope::Project(project) => &format!("project {}", project.name),
    };
    let revoked = if grant.revoked { "  (revoked)" } else { "" };

    format!(
        "{}  {:<16}  {:<7}  {scope}{revoked}",
        grant.id,
        grant.actor.handle,
        grant.level.name()
    )
}
