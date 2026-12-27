//! The steps that all operations share: open the store, check the token and
//! find the access of the caller.

use std::{collections::BTreeSet, fmt::Display};

use trasker_domain::{
    ActorId, ArtifactId, CommentId, GrantId, LabelId, LaneId, Name, ProjectId, StatusId, Timestamp,
    TokenId,
    access::{
        Access, Actor, Grant, Guarded, Handle, Level, Origin, Readable, Scope, Scopes, Token,
        TokenInvalid,
    },
    collaboration::Comment,
    events::{Cause, ObjectType, SavedRequest, SentRequest},
    flow::{Lane, Status},
    planning::Project,
    work::{Label, SavedTask},
};
use trasker_protocol::{self as protocol, Call, Operation};
use uuid::Uuid;

use crate::{
    ActorReference, Clock, Identifiers, LaneReference, OperationError, ProjectReference, Reference,
    TaskReference,
    access::{SecretHash, find_actor},
    artifact_store::ArtifactStore,
    error::DeniedScope,
    fields::{Fields, FromFields, Problem, ResponseTo},
    reply::Reply,
    store::{Changes, ListedArtifact, Position, Reader, Store, StoreError, Writer},
};

/// What an operation uses from outside.
#[expect(missing_debug_implementations, reason = "the traits do not have it")]
#[derive(Clone, Copy)]
pub struct Context<'a> {
    /// Holds the state and the events.
    pub store: &'a dyn Store,
    /// Gives the time of the command.
    pub clock: &'a dyn Clock,
    /// Gives the identifiers of new objects and events.
    pub ids: &'a dyn Identifiers,
    /// Holds the files of artifacts.
    pub artifacts: &'a dyn ArtifactStore,
}

const NO_REQUEST_ID: &str = "is not permitted here, because the tracker does not keep the secret \
                             for a repeat. Send the command without it";

/// What a request says about its sender. No one checked it yet.
#[derive(Clone, Debug)]
pub struct Sender {
    /// The hash of the secret.
    pub token: SecretHash,
    /// The worker that sends the request. It proves nothing.
    pub session: Option<Name>,
    /// Makes a repeat of the command safe. A query has none.
    pub request: Option<SentRequest>,
}

impl Sender {
    /// Takes the values that each command can have from its fields. Call this
    /// after the fields are complete, because the content of the command is all
    /// that remains. `read` then reports a wrong value.
    pub fn of_command(token: SecretHash, operation: Operation, fields: &mut Fields) -> Self {
        // A new session can repeat the command of an old one, so the session is
        // not a part of the content.
        let session = fields.optional("session", Name::new).flatten();
        let request_id = if operation.accepts_request_id() {
            fields.optional("request_id", Name::new).flatten()
        } else {
            fields
                .optional("request_id", |_| Err(Problem::new(NO_REQUEST_ID)))
                .flatten()
        };

        Self {
            token,
            session,
            request: request_id.map(|id| SentRequest {
                id,
                content: fields.content_hash(operation),
            }),
        }
    }

    /// A query has only a token.
    #[must_use]
    pub fn of_query(token: SecretHash) -> Self {
        Self {
            token,
            session: None,
            request: None,
        }
    }
}

/// The result of an operation, together with the facts that each reply gives.
#[derive(Debug)]
#[must_use]
pub struct Answer<T> {
    /// The reply, or the reason that there is none.
    pub result: Result<T, OperationError>,
    /// Says that the actor has no grants. It is false if the token is not
    /// valid.
    pub has_no_grants: bool,
    /// The state that a query read. A command has none.
    pub position: Option<Position>,
    /// Private, so that only this module can make an answer. Thus no operation
    /// can go around the steps that all commands share.
    is_repeat: bool,
}

/// The identifier of the object in the reply to a command.
type ResultOf<Q> = <ResponseTo<Q> as Reply>::Id;

/// The actor that sent a request, in the transaction of its operation.
pub(crate) struct Caller {
    pub(crate) operation: Operation,
    pub(crate) access: Access,
    /// The origin of the actor.
    pub(crate) origin: Origin,
    token: Token,
    session: Option<Name>,
    /// The `system` actor, which causes the calculated events.
    system: ActorId,
    /// The time of the command.
    pub(crate) now: Timestamp,
}

/// Proves that the access of the caller was checked. Only a permit starts the
/// changes of a command, so a command cannot save without a check.
#[must_use]
pub(crate) struct Permit<'a>(&'a Caller);

/// What the steps of a command found.
#[expect(
    clippy::large_enum_variant,
    reason = "each command makes one, and uses it immediately"
)]
pub(crate) enum Outcome<R: Reply> {
    /// The changes, and the identifier of the object that the reply shows.
    Object(Changes, R::Id),
    /// There was nothing to do, and this is the reply. No object exists that a
    /// repeat could show, so the store does not get the `request_id`. A repeat
    /// runs the steps again, which is safe because this command did nothing.
    Nothing(R),
}

impl Context<'_> {
    /// Runs a command in one write transaction, and saves it.
    ///
    /// The steps only read. They return the changes, and the identifier of the
    /// object that the reply shows. If the caller sent the same command before,
    /// the steps do not run, and the reply shows the object as it is now.
    ///
    /// The reply is read before the commit, so an error always means that
    /// nothing is saved.
    pub(crate) fn command<Q>(
        &self,
        sender: &Sender,
        request: Q,
        steps: impl FnOnce(&dyn Reader, &Caller, Q) -> Result<(Changes, ResultOf<Q>), OperationError>,
    ) -> Answer<ResponseTo<Q>>
    where
        Q: FromFields,
        ResponseTo<Q>: Reply,
    {
        self.command_for(sender, request, steps)
    }

    /// The same for a command whose reply has more than the object `R`. The
    /// operation adds the other part to the answer.
    pub(crate) fn command_for<Q: FromFields, R: Reply>(
        &self,
        sender: &Sender,
        request: Q,
        steps: impl FnOnce(&dyn Reader, &Caller, Q) -> Result<(Changes, R::Id), OperationError>,
    ) -> Answer<R> {
        self.run_command(sender, request, |reader, caller, request| {
            steps(reader, caller, request).map(|(changes, id)| Outcome::Object(changes, id))
        })
    }

    /// The same for a command that can find nothing to do.
    pub(crate) fn command_or_nothing<Q>(
        &self,
        sender: &Sender,
        request: Q,
        steps: impl FnOnce(&dyn Reader, &Caller, Q) -> Result<Outcome<ResponseTo<Q>>, OperationError>,
    ) -> Answer<ResponseTo<Q>>
    where
        Q: FromFields,
        ResponseTo<Q>: Reply,
    {
        self.run_command(sender, request, steps)
    }

    fn run_command<Q: FromFields, R: Reply>(
        &self,
        sender: &Sender,
        request: Q,
        steps: impl FnOnce(&dyn Reader, &Caller, Q) -> Result<Outcome<R>, OperationError>,
    ) -> Answer<R> {
        let opened = self.store.writer().map_err(OperationError::from);
        // After the transaction starts, so a wait does not make the time old.
        let now = self.clock.now();
        let started = opened.and_then(|writer| {
            let caller = Caller::find(Q::Call::OPERATION, &*writer, sender, now)?;

            Ok((writer, caller))
        });
        let (writer, caller) = match started {
            Ok(started) => started,
            Err(error) => return Answer::failed(error),
        };

        let sent = sender.request.as_ref();
        let (result, is_repeat) = match first_result(&*writer, &caller, sent) {
            Ok(Some(id)) => (reply_to_repeat(&*writer, &caller, id), true),
            Ok(None) => {
                let run = |reader: &dyn Reader, caller: &Caller| steps(reader, caller, request);

                (save(writer, &caller, sent, run), false)
            }
            Err(error) => (Err(error), false),
        };

        Answer {
            result,
            has_no_grants: caller.access.is_empty(),
            position: None,
            is_repeat,
        }
    }

    /// Finds the actor that sends a file. The sender has a valid token, and this
    /// checks no level, because the level depends on the parent of the artifact.
    /// An upload is not an operation of its own, so it has the name of the first
    /// one that uses files. The name has no effect here.
    pub(crate) fn actor(&self, sender: &Sender) -> Result<ActorId, OperationError> {
        let reader = self.store.reader()?;
        let now = self.clock.now();

        Ok(Caller::find(Operation::ArtifactAdd, &*reader, sender, now)?.actor())
    }

    /// Runs the steps of a query on one fixed state.
    pub(crate) fn query<Q: FromFields>(
        &self,
        sender: &Sender,
        request: Q,
        steps: impl FnOnce(&dyn Reader, &Caller, Q) -> Result<ResponseTo<Q>, OperationError>,
    ) -> Answer<ResponseTo<Q>> {
        let started = self
            .store
            .reader()
            .map_err(OperationError::from)
            .and_then(|reader| {
                let now = self.clock.now();
                let caller = Caller::find(Q::Call::OPERATION, &*reader, sender, now)?;
                let position = reader.position()?;

                Ok((reader, caller, position))
            });

        match started {
            Ok((reader, caller, position)) => Answer {
                result: steps(&*reader, &caller, request),
                has_no_grants: caller.access.is_empty(),
                position: Some(position),
                is_repeat: false,
            },
            Err(error) => Answer::failed(error),
        }
    }
}

impl<T> Answer<T> {
    fn failed(error: OperationError) -> Self {
        Self {
            result: Err(error),
            has_no_grants: false,
            position: None,
            is_repeat: false,
        }
    }

    /// Makes the reply of a command that succeeded.
    pub(crate) fn and_then<U>(
        self,
        change: impl FnOnce(T) -> Result<U, OperationError>,
    ) -> Answer<U> {
        Answer {
            result: self.result.and_then(change),
            has_no_grants: self.has_no_grants,
            position: self.position,
            is_repeat: self.is_repeat,
        }
    }

    /// Says that the caller sent the same command before, so this one changed
    /// nothing.
    #[must_use]
    pub fn is_repeat(&self) -> bool {
        self.is_repeat
    }
}

/// The result of the same command, if the caller sent it before.
fn first_result(
    reader: &dyn Reader,
    caller: &Caller,
    sent: Option<&SentRequest>,
) -> Result<Option<Uuid>, OperationError> {
    let Some(sent) = sent else {
        return Ok(None);
    };

    match reader.request(caller.actor(), &sent.id)? {
        Some(saved) => Ok(saved.result_for(&sent.content, caller.now)?),
        None => Ok(None),
    }
}

fn reply_to_repeat<R: Reply>(
    reader: &dyn Reader,
    caller: &Caller,
    result: Uuid,
) -> Result<R, OperationError> {
    let id = R::Id::from(result);

    R::read(reader, caller, id)?.ok_or_else(|| hidden::<R>(id))
}

/// The error for an object that exists, and that the caller cannot see.
fn hidden<R: Reply>(id: R::Id) -> OperationError {
    OperationError::NotFound {
        object: R::OBJECT,
        name: id.to_string(),
    }
}

/// Runs the steps of a new command, and saves its changes together with its
/// `request_id`.
fn save<R: Reply>(
    writer: Box<dyn Writer + '_>,
    caller: &Caller,
    sent: Option<&SentRequest>,
    steps: impl FnOnce(&dyn Reader, &Caller) -> Result<Outcome<R>, OperationError>,
) -> Result<R, OperationError> {
    let (mut changes, id) = match steps(&*writer, caller)? {
        Outcome::Object(changes, id) => (changes, id),
        Outcome::Nothing(reply) => return Ok(reply),
    };
    let changes_nothing = changes.is_empty();

    if let Some(sent) = sent {
        changes.remember(SavedRequest {
            actor: caller.actor(),
            sent: sent.clone(),
            result: id.into(),
            saved_at: caller.now,
        });
    }

    let prepared = writer.prepare(changes)?;
    let reply = R::read(&*prepared, caller, id)?.ok_or_else(|| {
        if changes_nothing {
            // The object is an older one, such as the task with an
            // `external_ref`, and the caller cannot see it.
            return hidden::<R>(id);
        }

        StoreError::Damaged(format!("the {} {id} of a command is missing", R::OBJECT)).into()
    })?;

    prepared.commit()?;

    Ok(reply)
}

impl Caller {
    fn find(
        operation: Operation,
        reader: &dyn Reader,
        sender: &Sender,
        now: Timestamp,
    ) -> Result<Self, OperationError> {
        let token = reader.token_by_hash(&sender.token)?.ok_or(TokenInvalid)?;
        let actor = reader
            .actor(token.actor())?
            .ok_or_else(|| StoreError::Damaged("a token has no actor".to_owned()))?;

        token.check(&actor, now)?;

        let system = reader
            .actor_by_handle(&Handle::system())?
            .ok_or_else(|| StoreError::Damaged("the system actor is missing".to_owned()))?;

        Ok(Self {
            operation,
            access: Access::new(reader.grants(actor.id())?),
            origin: actor.origin(),
            token,
            session: sender.session.clone(),
            system: system.id(),
            now,
        })
    }

    /// The actor that sent the request.
    pub(crate) fn actor(&self) -> ActorId {
        self.token.actor()
    }

    /// The session that the request names.
    pub(crate) fn session(&self) -> Option<&Name> {
        self.session.as_ref()
    }

    /// Checks that the caller has the level of the operation in this scope.
    ///
    /// For an object that the request names, use a method such as `lane`. This
    /// one gives `access_denied`, which shows that the object exists.
    pub(crate) fn check(
        &self,
        reader: &dyn Reader,
        scope: Scope,
    ) -> Result<Permit<'_>, OperationError> {
        match self.operation.entry().level {
            Some(level) => self.check_level(reader, level, scope),
            None => Ok(Permit(self)),
        }
    }

    /// The same for a part of a command that needs a different level.
    ///
    /// It also refuses a change in an archived lane, so that no command can
    /// forget this rule.
    pub(crate) fn check_level(
        &self,
        reader: &dyn Reader,
        level: Level,
        scope: Scope,
    ) -> Result<Permit<'_>, OperationError> {
        let permit = self.check_access(reader, level, scope)?;

        if let Scope::Lane(id) = scope {
            let lane = reader
                .lane(id)?
                .ok_or_else(|| StoreError::Damaged(format!("the lane {id} is missing")))?;

            lane.check_use(level)?;
        }

        Ok(permit)
    }

    /// Checks only the level of the operation, and not that the lane is in use.
    fn check_also_archived(
        &self,
        reader: &dyn Reader,
        scope: Scope,
    ) -> Result<Permit<'_>, OperationError> {
        match self.operation.entry().level {
            Some(level) => self.check_access(reader, level, scope),
            None => Ok(Permit(self)),
        }
    }

    fn check_access(
        &self,
        reader: &dyn Reader,
        level: Level,
        scope: Scope,
    ) -> Result<Permit<'_>, OperationError> {
        if self.access.permits(level, scope) {
            return Ok(Permit(self));
        }

        let scope = DeniedScope::load(reader, scope)?;

        Err(OperationError::AccessDenied { level, scope })
    }

    /// Loads the lane that a request names, for a caller with the level of the
    /// operation.
    pub(crate) fn lane(
        &self,
        reader: &dyn Reader,
        lane: &LaneReference,
    ) -> Result<(Lane, Permit<'_>), OperationError> {
        self.permit_object(reader, "lane", lane, find_lane(reader, lane)?)
    }

    /// The same for a command that can also operate on an archived lane. The
    /// steps must check each change that an archived lane refuses.
    pub(crate) fn lane_or_archived(
        &self,
        reader: &dyn Reader,
        lane: &LaneReference,
    ) -> Result<(Lane, Permit<'_>), OperationError> {
        let found = self.visible("lane", lane, find_lane(reader, lane)?)?;
        let permit = self.check_also_archived(reader, found.scope())?;

        Ok((found, permit))
    }

    /// Loads the lane that gets a task from a different one. It needs `submit`,
    /// as for a new task.
    pub(crate) fn new_lane(
        &self,
        reader: &dyn Reader,
        lane: &LaneReference,
    ) -> Result<Lane, OperationError> {
        let found = self.visible("lane", lane, find_lane(reader, lane)?)?;
        let _permit = self.check_level(reader, Level::Submit, found.scope())?;

        Ok(found)
    }

    /// The same as `lane` for the task that a request names.
    pub(crate) fn task(
        &self,
        reader: &dyn Reader,
        task: &TaskReference,
    ) -> Result<(SavedTask, Permit<'_>), OperationError> {
        let loaded = find_task(reader, task)?;

        self.permit_object(reader, "task", task, loaded)
    }

    /// The same for the comment that a request names. Its task decides the
    /// access, and comes with it.
    pub(crate) fn comment(
        &self,
        reader: &dyn Reader,
        id: CommentId,
    ) -> Result<(Comment, SavedTask, Permit<'_>), OperationError> {
        self.comment_as(protocol::Comment::OBJECT, reader, id, |_| true)
    }

    /// The same for the question that a request names. A comment that asks nothing
    /// gets the error of a missing question.
    pub(crate) fn question(
        &self,
        reader: &dyn Reader,
        id: CommentId,
    ) -> Result<(Comment, SavedTask, Permit<'_>), OperationError> {
        self.comment_as(protocol::Question::OBJECT, reader, id, |comment| {
            comment.question().is_some()
        })
    }

    fn comment_as(
        &self,
        object: &'static str,
        reader: &dyn Reader,
        id: CommentId,
        is_object: impl FnOnce(&Comment) -> bool,
    ) -> Result<(Comment, SavedTask, Permit<'_>), OperationError> {
        let listed = reader
            .comment(id)?
            .filter(|listed| is_object(&listed.comment));
        let loaded = match listed {
            Some(listed) => {
                let task = reader
                    .task(listed.comment.task())?
                    .ok_or_else(|| StoreError::Damaged(format!("the comment {id} has no task")))?;

                Some((listed.comment, task))
            }
            None => None,
        };
        let visible = loaded.filter(|(_, task)| task.is_visible(&self.access));
        let (comment, task) = found(object, &id, visible)?;
        let permit = self.check(reader, task.scope())?;

        Ok((comment, task, permit))
    }

    /// The same for the artifact that a request names. Its task or its project
    /// decides the access.
    pub(crate) fn artifact(
        &self,
        reader: &dyn Reader,
        id: ArtifactId,
    ) -> Result<(ListedArtifact, Permit<'_>), OperationError> {
        let loaded = reader.artifact(id)?;

        self.permit_object(reader, protocol::Artifact::OBJECT, &id, loaded)
    }

    /// The same without the level of the operation, for a caller that can read
    /// the artifact.
    pub(crate) fn readable_artifact(
        &self,
        reader: &dyn Reader,
        id: ArtifactId,
    ) -> Result<ListedArtifact, OperationError> {
        let loaded = reader.artifact(id)?;

        self.visible(protocol::Artifact::OBJECT, &id, loaded)
    }

    /// Loads a task that a request names, for a caller that can read it. The
    /// steps must check each other level.
    pub(crate) fn readable_task(
        &self,
        reader: &dyn Reader,
        task: &TaskReference,
    ) -> Result<SavedTask, OperationError> {
        self.visible("task", task, find_task(reader, task)?)
    }

    /// The same for the label that a request names.
    pub(crate) fn label(
        &self,
        reader: &dyn Reader,
        id: LabelId,
    ) -> Result<(Label, Permit<'_>), OperationError> {
        let loaded = reader.label(id)?;

        self.permit_object(reader, "label", &id, loaded)
    }

    /// The same for the status that a request names.
    pub(crate) fn status(
        &self,
        reader: &dyn Reader,
        id: StatusId,
    ) -> Result<(Status, Permit<'_>), OperationError> {
        let loaded = reader.status(id)?;

        self.permit_object(reader, "status", &id, loaded)
    }

    /// The same for the project that a request names.
    pub(crate) fn project(
        &self,
        reader: &dyn Reader,
        project: &ProjectReference,
    ) -> Result<(Project, Permit<'_>), OperationError> {
        let loaded = find_project(reader, project)?;

        self.permit_object(reader, "project", project, loaded)
    }

    /// Loads the project that gets a task. It needs `work` on the project (access
    /// rule 8).
    pub(crate) fn project_for_task(
        &self,
        reader: &dyn Reader,
        project: &ProjectReference,
    ) -> Result<Project, OperationError> {
        let found = self.visible("project", project, find_project(reader, project)?)?;
        let _permit = self.check_level(reader, Level::Work, found.scope())?;

        Ok(found)
    }

    /// Loads a project that a request names, for a caller that can read it.
    pub(crate) fn readable_project(
        &self,
        reader: &dyn Reader,
        project: &ProjectReference,
    ) -> Result<Project, OperationError> {
        self.visible("project", project, find_project(reader, project)?)
    }

    /// Loads the actor that a request names, for a caller with the level of the
    /// operation on the workspace. Each caller can see all actors.
    pub(crate) fn named_actor(
        &self,
        reader: &dyn Reader,
        actor: &ActorReference,
    ) -> Result<(Actor, Permit<'_>), OperationError> {
        let found = find_actor(reader, actor)?;
        let permit = self.check(reader, Scope::Workspace)?;

        Ok((found, permit))
    }

    /// The same for the token that a request names. Only its actor and the
    /// workspace admins can know that it exists.
    pub(crate) fn token(
        &self,
        reader: &dyn Reader,
        id: TokenId,
    ) -> Result<(Token, Permit<'_>), OperationError> {
        let readable = self.readable_tokens();
        let loaded = reader
            .token(id)?
            .filter(|token| readable.has_actor(token.actor()));
        let token = found(protocol::Token::OBJECT, &id, loaded)?;
        let permit = self.check(reader, Scope::Workspace)?;

        Ok((token, permit))
    }

    /// The tokens that the caller can read. The same rule applies to their events.
    pub(crate) fn readable_tokens(&self) -> Readable {
        self.access
            .readable(ObjectType::Token, self.actor(), &Scopes::default())
    }

    /// The same for the grant that a request names. An archived lane permits a
    /// change of its grants, because they control who can read the old data.
    pub(crate) fn grant(
        &self,
        reader: &dyn Reader,
        id: GrantId,
    ) -> Result<(Grant, Permit<'_>), OperationError> {
        let loaded = reader
            .grant(id)?
            .map(|listed| listed.grant)
            .filter(|grant| self.access.shows_grant(self.actor(), grant));
        let grant = found(protocol::Grant::OBJECT, &id, loaded)?;
        let permit = self.check_also_archived(reader, grant.scope())?;

        Ok((grant, permit))
    }

    /// The lanes that the filter of a list names, or `None` without a filter.
    /// Each one needs the level of the operation, because an empty list would look
    /// like a lane without contents.
    pub(crate) fn named_lanes(
        &self,
        reader: &dyn Reader,
        references: &[LaneReference],
    ) -> Result<Option<Vec<LaneId>>, OperationError> {
        if references.is_empty() {
            return Ok(None);
        }

        let lanes: Result<BTreeSet<_>, _> = references
            .iter()
            .map(|reference| {
                let (lane, _permit) = self.lane(reader, reference)?;

                Ok::<_, OperationError>(lane.id())
            })
            .collect();

        Ok(Some(Vec::from_iter(lanes?)))
    }

    /// The lanes whose contents the caller can read.
    pub(crate) fn readable_lanes(&self, reader: &dyn Reader) -> Result<Vec<LaneId>, StoreError> {
        self.lanes_with(reader, Level::Read)
    }

    /// The projects that the caller can read, also the archived ones.
    pub(crate) fn readable_projects(
        &self,
        reader: &dyn Reader,
    ) -> Result<Vec<ProjectId>, StoreError> {
        Ok(reader
            .projects()?
            .iter()
            .filter(|project| project.is_visible(&self.access))
            .map(Project::id)
            .collect())
    }

    /// The lanes in which the caller has this level.
    pub(crate) fn lanes_with(
        &self,
        reader: &dyn Reader,
        level: Level,
    ) -> Result<Vec<LaneId>, StoreError> {
        let lanes = reader.lanes()?;

        Ok(lanes
            .iter()
            .map(Lane::id)
            .filter(|lane| self.access.permits(level, Scope::Lane(*lane)))
            .collect())
    }

    /// The lanes in which the caller can do what needs this level now.
    pub(crate) fn usable_lanes(
        &self,
        reader: &dyn Reader,
        level: Level,
    ) -> Result<Vec<LaneId>, StoreError> {
        let lanes = reader.lanes()?;

        Ok(lanes
            .iter()
            .filter(|lane| lane.check_use(level).is_ok())
            .map(Lane::id)
            .filter(|lane| self.access.permits(level, Scope::Lane(*lane)))
            .collect())
    }

    /// Gives a loaded object to the caller. `object` is its type, and `name` is
    /// the text in the request. A hidden object gets the error of a missing one.
    fn permit_object<T: Guarded>(
        &self,
        reader: &dyn Reader,
        object: &'static str,
        name: &impl Display,
        loaded: Option<T>,
    ) -> Result<(T, Permit<'_>), OperationError> {
        let found = self.visible(object, name, loaded)?;
        let permit = self.check(reader, found.scope())?;

        Ok((found, permit))
    }

    fn visible<T: Guarded>(
        &self,
        object: &'static str,
        name: &impl Display,
        loaded: Option<T>,
    ) -> Result<T, OperationError> {
        let visible = loaded.filter(|loaded| loaded.is_visible(&self.access));

        found(object, name, visible)
    }
}

/// Gives the object, or the error for one that is missing or hidden. The caller
/// of this must remove a hidden object first.
fn found<T>(
    object: &'static str,
    name: &impl Display,
    visible: Option<T>,
) -> Result<T, OperationError> {
    visible.ok_or_else(|| OperationError::NotFound {
        object,
        name: name.to_string(),
    })
}

fn find_lane(reader: &dyn Reader, lane: &LaneReference) -> Result<Option<Lane>, StoreError> {
    match lane {
        Reference::Id(id) => reader.lane(*id),
        Reference::Name(key) => reader.lane_by_key(key),
    }
}

fn find_project(
    reader: &dyn Reader,
    project: &ProjectReference,
) -> Result<Option<Project>, StoreError> {
    match project {
        Reference::Id(id) => reader.project(*id),
        // Only the domain compares names, and a workspace has few projects.
        Reference::Name(name) => Ok(reader
            .projects()?
            .into_iter()
            .find(|project| project.name().is_same_name(name))),
    }
}

/// Loads a task that a request names, also if the caller cannot read it. Use it
/// only if a rule needs the hidden task, and never show that it exists.
pub(crate) fn find_task(
    reader: &dyn Reader,
    task: &TaskReference,
) -> Result<Option<SavedTask>, StoreError> {
    match task {
        Reference::Id(id) => reader.task(*id),
        Reference::Name(key) => reader.task_by_key(key),
    }
}

impl Permit<'_> {
    /// Starts the changes of the command. The caller is their cause.
    pub(crate) fn changes(&self) -> Changes {
        let Caller {
            token,
            session,
            system,
            now,
            ..
        } = self.0;
        let cause = Cause {
            actor: token.actor(),
            session: session.clone(),
            token: Some((token.id(), token.kind())),
            caused_by: None,
            // `Changes::remember` sets it.
            request_id: None,
        };

        Changes::of_caller(cause, *system, *now)
    }
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use trasker_domain::{
        HistoryId, LaneId,
        access::{Handle, Level, WorkspaceName},
        flow::LaneKey,
    };
    use trasker_protocol::{ErrorBody, ErrorClass};

    use super::*;
    use crate::{
        RandomIdentifiers, SystemClock,
        access::{GiveGrant, ScopeReference, Secret, give_grant, initialize},
        artifact_store::LocalArtifactStore,
        flow::{CreateLane, create_lane},
        store::sqlite::{SqliteStore, StoreLock},
    };

    /// A query of the test. `lane create` needs `admin`, so each lower level is
    /// too low.
    struct LoadLane(LaneReference);

    impl FromFields for LoadLane {
        type Call = LoadLaneCall;

        fn from_fields(_: &mut Fields) -> Option<Self> {
            None
        }
    }

    #[derive(Serialize)]
    struct LoadLaneCall;

    impl Call for LoadLaneCall {
        const OPERATION: Operation = Operation::LaneCreate;

        type Response = String;
    }

    fn sender(secret: &Secret) -> Sender {
        Sender::of_query(secret.hash())
    }

    /// Gives the key of the lane.
    fn load_lane(context: Context<'_>, agent: &Sender, key: &str) -> Result<String, ErrorBody> {
        let request = LoadLane(Reference::Name(LaneKey::new(key).unwrap()));

        context
            .query(agent, request, |reader, caller, LoadLane(lane)| {
                let (lane, _permit) = caller.lane(reader, &lane)?;

                Ok(lane.key().to_string())
            })
            .result
            .map_err(|error| error.body())
    }

    fn give_agent(context: Context<'_>, human: &Sender, level: Level, lane: LaneId) {
        let request = GiveGrant {
            actor: Reference::Name(Handle::first_agent()),
            level,
            scope: ScopeReference::Lane(Reference::Id(lane)),
        };

        give_grant(context, human, request).result.unwrap();
    }

    #[test]
    fn a_hidden_lane_looks_missing_and_a_visible_one_can_be_denied() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("store.sqlite3");
        let artifacts = LocalArtifactStore::open(&database).unwrap();
        let lock = StoreLock::acquire(&database).unwrap();
        let store = SqliteStore::create(lock, HistoryId::new(Uuid::now_v7())).unwrap();
        let context = Context {
            store: &store,
            clock: &SystemClock,
            ids: &RandomIdentifiers,
            artifacts: &artifacts,
        };
        let secrets = initialize(
            &store,
            context.clock,
            context.ids,
            WorkspaceName::new("personal").unwrap(),
            Handle::new("greg").unwrap(),
        )
        .unwrap();
        let [human, agent] = [&secrets.human, &secrets.agent].map(sender);
        let load = |key| load_lane(context, &agent, key);

        let missing = load("SHOP").unwrap_err();

        assert_eq!(
            (missing.class, missing.code.as_str()),
            (ErrorClass::NotFound, "not_found")
        );
        assert_eq!(missing.details["object"], "lane");
        assert_eq!(missing.details["name"], "SHOP");
        assert!(
            missing
                .message
                .contains("does not exist, or you cannot read it")
        );

        let [shop, eng] = ["SHOP", "ENG"].map(|key| {
            let request = CreateLane {
                key: LaneKey::new(key).unwrap(),
                name: Name::new("A lane").unwrap(),
                description: None,
                local_agent_works: false,
            };
            let created = create_lane(context, &human, request);

            LaneId::new(created.result.unwrap().id)
        });

        give_agent(context, &human, Level::Admin, eng);
        assert_eq!(load("SHOP").unwrap_err(), missing);
        assert_eq!(load("ENG").unwrap(), "ENG");

        // `submit` shows the lane, so the caller can learn the level it needs.
        for level in [Level::Submit, Level::Read, Level::Work] {
            give_agent(context, &human, level, shop);

            let denied = load("SHOP").unwrap_err();

            assert_eq!(denied.code, "access_denied", "{level:?}");
            assert_eq!(denied.details["level"], "admin");
            assert_eq!(denied.details["scope"]["key"], "SHOP");
            assert!(denied.message.contains("admin on the lane SHOP."));
        }

        give_agent(context, &human, Level::Admin, shop);
        assert_eq!(load("SHOP").unwrap(), "SHOP");
    }
}
