use clap::{Args, Subcommand};
use trasker_protocol::{
    Actor, ActorState, Choice, CreateActor, DeactivateActor, ExternalOrigin, ListActors,
    NewActorKind, Origin, Page, ReactivateActor, ShowActor, UpdateActor,
};

use super::{PageArguments, call, choices, list};
use crate::{
    arguments::CommonArguments, error::ClientError, output::Output, selection::Selection,
    text_argument::TextArguments,
};

#[derive(Debug, Subcommand)]
pub(crate) enum ActorCommand {
    /// Add a human, an agent or an importer. The handle is permanent. It needs
    /// `admin` on the workspace
    Create(CreateArguments),
    /// List all actors, by handle
    List(PageArguments),
    /// Show one actor
    Show(ActorArguments),
    /// Change the display name of an actor. It needs `admin` on the workspace
    Update(UpdateArguments),
    /// Stop all tokens of an actor, and release the tasks that are assigned to
    /// it. Its history and grants stay. It needs `admin` on the workspace
    Deactivate(ActorArguments),
    /// Permit a deactivated actor to operate again. It needs `admin` on the
    /// workspace
    Reactivate(ActorArguments),
}

/// Selects one actor.
#[derive(Debug, Args)]
pub(crate) struct ActorArguments {
    /// The handle of the actor, or its identifier
    actor: String,
}

#[derive(Debug, Args)]
pub(crate) struct CreateArguments {
    /// The short name, such as `greg`: 1 to 32 lowercase letters, digits and
    /// single hyphens. It is permanent: it can never change, and no other actor
    /// can ever have it
    handle: String,

    /// What the actor is. A human gets `work` on the workspace, and an agent
    /// gets no grants
    #[arg(long, value_parser = choices::<NewActorKind>())]
    kind: NewActorKind,

    /// The name for display, which can change. Without it, the handle. `-` reads
    /// standard input
    #[arg(long, value_name = "NAME")]
    display_name: Option<String>,

    /// Mark everything that the actor creates as external. Use it for an
    /// importer
    #[arg(long, value_name = "ORIGIN", value_parser = choices::<ExternalOrigin>())]
    origin: Option<ExternalOrigin>,
}

#[derive(Debug, Args)]
pub(crate) struct UpdateArguments {
    #[command(flatten)]
    actor: ActorArguments,

    /// The new name for display. `-` reads standard input
    #[arg(long, value_name = "NAME")]
    display_name: String,
}

pub(super) fn run(
    command: ActorCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    match command {
        ActorCommand::Create(arguments) => {
            call(common, output, &create(arguments)?, full)?;
            output.notice(
                "handle_permanent",
                "The handle is permanent. Only the display name can change.",
            );

            Ok(())
        }
        ActorCommand::List(page) => {
            let selection = Selection::find(common)?;

            list(&selection, output, page, |page| ListActors { page }, rows)
        }
        ActorCommand::Show(ActorArguments { actor }) => {
            call(common, output, &ShowActor { actor }, full)
        }
        ActorCommand::Update(arguments) => call(common, output, &update(arguments)?, full),
        ActorCommand::Deactivate(ActorArguments { actor }) => {
            call(common, output, &DeactivateActor { actor }, full)
        }
        ActorCommand::Reactivate(ActorArguments { actor }) => {
            call(common, output, &ReactivateActor { actor }, full)
        }
    }
}

fn create(arguments: CreateArguments) -> Result<CreateActor, ClientError> {
    let CreateArguments {
        handle,
        kind,
        display_name,
        origin,
    } = arguments;
    let mut texts = TextArguments::default();

    Ok(CreateActor {
        handle,
        kind,
        display_name: display_name.map(|text| texts.one_line(text)).transpose()?,
        origin,
    })
}

fn update(arguments: UpdateArguments) -> Result<UpdateActor, ClientError> {
    let UpdateArguments {
        actor: ActorArguments { actor },
        display_name,
    } = arguments;

    Ok(UpdateActor {
        actor,
        display_name: Some(TextArguments::default().one_line(display_name)?),
    })
}

fn full(actor: &Actor) -> String {
    let mut lines = vec![row(actor)];

    lines.extend(
        actor
            .origin
            .map(|origin| format!("  Origin: {}", origin.name())),
    );
    lines.extend(
        actor
            .state
            .map(|state| format!("  State: {}", state.name())),
    );

    lines.join("\n")
}

/// There is always a row, because each workspace has its first actors. But a page
/// after a cursor can be empty.
fn rows(page: &Page<Actor>) -> String {
    if page.items.is_empty() {
        return "No actors.".to_owned();
    }

    page.items
        .iter()
        .map(|actor| {
            let external = if actor.origin == Some(Origin::External) {
                "  (external)"
            } else {
                ""
            };

            let deactivated = if actor.state == Some(ActorState::Deactivated) {
                "  (deactivated)"
            } else {
                ""
            };

            format!("{}{external}{deactivated}", row(actor))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn row(actor: &Actor) -> String {
    let Actor {
        handle,
        display_name,
        kind,
        ..
    } = actor;

    format!("{handle:<16}  {:<6}  {display_name}", kind.name())
}
