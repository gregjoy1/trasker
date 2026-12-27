//! Gives each operation its route, and translates its request and its reply.
#![warn(clippy::wildcard_enum_match_arm)]

use std::sync::Arc;

use axum::{
    Json, Router,
    body::Body,
    extract::{RawPathParams, RawQuery, State, rejection::RawPathParamsRejection},
    http::{HeaderMap, HeaderName, HeaderValue, Uri},
    response::{IntoResponse, Response},
    routing::{MethodRouter, get, post},
};
use trasker_operations::{
    Answer, Context, RandomIdentifiers, Sender, SystemClock,
    access::{
        create_actor, create_token, deactivate_actor, give_grant, list_actors, list_grants,
        list_tokens, reactivate_actor, revoke_grant, revoke_token, show_actor, show_workspace,
        update_actor, update_workspace,
    },
    artifact_store::ArtifactStore,
    collaboration::{
        accept_reply, add_artifact, add_comment, archive_artifact, ask_question, edit_comment,
        list_artifacts, list_comments, list_questions, reply_to_comment, reply_to_question,
        restore_artifact, show_artifact, show_question, withdraw_question,
    },
    events::list_events,
    fields::{FromFields, ResponseTo},
    flow::{
        archive_lane, archive_status, create_lane, create_status, list_lanes, reorder_statuses,
        restore_lane, restore_status, show_lane, update_lane, update_status,
    },
    planning::{
        archive_project, create_project, list_projects, restore_project, set_project_status,
        show_project, update_project,
    },
    search,
    store::Store,
    summary::show_summary,
    work::{
        add_relation, archive_label, assign_task, create_label, create_task, list_labels,
        list_relations, list_tasks, move_task_lane, next_task, release_task, remove_relation,
        restore_label, set_task_metadata, set_task_status, show_task, take_task, update_label,
        update_task,
    },
};
use trasker_protocol::{Call, GRANTS_HEADER, NO_GRANTS, Operation, POSITION_HEADER, Reply};

use super::{Shared, error::ApiError, request, token::secret_hash};

/// The steps of an operation. `Q` is its checked request, which also names the
/// operation.
type Steps<Q> = fn(Context<'_>, &Sender, Q) -> Answer<ResponseTo<Q>>;

/// The operation of the steps, and the handler that runs them.
type Handler = (Operation, MethodRouter<Arc<Shared>>);

/// The values in the path. There are none if the path is not UTF-8.
pub(super) type PathValues = Result<RawPathParams, RawPathParamsRejection>;

pub(super) fn routes() -> Router<Arc<Shared>> {
    // `create` is also a correct handle, and without this the route of
    // `actor create` would hide the actor.
    let actor_with_name_of_operation = Router::new().route(
        Operation::ActorCreate.entry().path,
        handler(Operation::ActorShow).1,
    );

    Operation::ALL
        .into_iter()
        .fold(actor_with_name_of_operation, |router, operation| {
            // The route of the steps. If `handler` has the wrong steps, two of
            // them have the same route, and the server does not start.
            let (operation, handler) = handler(operation);

            router.route(operation.entry().path, handler)
        })
}

fn handler(operation: Operation) -> Handler {
    match operation {
        Operation::ActorCreate => command(create_actor),
        Operation::ActorDeactivate => command(deactivate_actor),
        Operation::ActorList => query(list_actors),
        Operation::ActorReactivate => command(reactivate_actor),
        Operation::ActorShow => query(show_actor),
        Operation::ActorUpdate => command(update_actor),
        Operation::ArtifactAdd => command(add_artifact),
        Operation::ArtifactArchive => command(archive_artifact),
        Operation::ArtifactList => query(list_artifacts),
        Operation::ArtifactRestore => command(restore_artifact),
        Operation::ArtifactShow => query(show_artifact),
        Operation::CommentAdd => command(add_comment),
        Operation::CommentEdit => command(edit_comment),
        Operation::CommentList => query(list_comments),
        Operation::CommentReply => command(reply_to_comment),
        Operation::EventList => query(list_events),
        Operation::GrantGive => command(give_grant),
        Operation::GrantList => query(list_grants),
        Operation::GrantRevoke => command(revoke_grant),
        Operation::LabelArchive => command(archive_label),
        Operation::LabelCreate => command(create_label),
        Operation::LabelList => query(list_labels),
        Operation::LabelRestore => command(restore_label),
        Operation::LabelUpdate => command(update_label),
        Operation::LaneArchive => command(archive_lane),
        Operation::LaneCreate => command(create_lane),
        Operation::LaneList => query(list_lanes),
        Operation::LaneRestore => command(restore_lane),
        Operation::LaneShow => query(show_lane),
        Operation::LaneUpdate => command(update_lane),
        Operation::ProjectArchive => command(archive_project),
        Operation::ProjectCreate => command(create_project),
        Operation::ProjectList => query(list_projects),
        Operation::ProjectRestore => command(restore_project),
        Operation::ProjectSetStatus => command(set_project_status),
        Operation::ProjectShow => query(show_project),
        Operation::ProjectUpdate => command(update_project),
        Operation::QuestionAccept => command(accept_reply),
        Operation::QuestionAsk => command(ask_question),
        Operation::QuestionList => query(list_questions),
        Operation::QuestionReply => command(reply_to_question),
        Operation::QuestionShow => query(show_question),
        Operation::QuestionWithdraw => command(withdraw_question),
        Operation::RelationAdd => command(add_relation),
        Operation::RelationList => query(list_relations),
        Operation::RelationRemove => command(remove_relation),
        Operation::Search => query(search),
        Operation::StatusArchive => command(archive_status),
        Operation::StatusCreate => command(create_status),
        Operation::StatusReorder => command(reorder_statuses),
        Operation::StatusRestore => command(restore_status),
        Operation::StatusUpdate => command(update_status),
        Operation::SummaryShow => query(show_summary),
        Operation::TaskAssign => command(assign_task),
        Operation::TaskCreate => command(create_task),
        Operation::TaskList => query(list_tasks),
        Operation::TaskNext => command(next_task),
        Operation::TaskRelease => command(release_task),
        Operation::TaskSetMetadata => command(set_task_metadata),
        Operation::TaskMoveLane => command(move_task_lane),
        Operation::TaskSetStatus => command(set_task_status),
        Operation::TaskShow => query(show_task),
        Operation::TaskTake => command(take_task),
        Operation::TaskUpdate => command(update_task),
        Operation::TokenCreate => command(create_token),
        Operation::TokenList => query(list_tokens),
        Operation::TokenRevoke => command(revoke_token),
        Operation::WorkspaceShow => query(show_workspace),
        Operation::WorkspaceUpdate => command(update_workspace),
    }
}

fn command<Q>(steps: Steps<Q>) -> Handler
where
    Q: FromFields<Call: Call<Response: Send>> + Send + 'static,
{
    let handler = post(
        async move |State(shared): State<Arc<Shared>>,
                    uri: Uri,
                    path: PathValues,
                    headers: HeaderMap,
                    body: Body| {
            let token = secret_hash(&headers)?;
            let mut fields = request::from_body(&headers, body).await?;

            request::add_path(&mut fields, Q::Call::OPERATION, &uri, path)?;

            let sender = Sender::of_command(token, Q::Call::OPERATION, &mut fields);
            let request = fields.read()?;

            let answer = shared
                .store()?
                .write(move |store, artifacts| steps(context(store, artifacts), &sender, request))
                .await?;

            Ok::<_, ApiError>(reply(answer))
        },
    );

    (Q::Call::OPERATION, handler)
}

fn query<Q>(steps: Steps<Q>) -> Handler
where
    Q: FromFields<Call: Call<Response: Send>> + Send + 'static,
{
    let handler = get(
        async move |State(shared): State<Arc<Shared>>,
                    uri: Uri,
                    path: PathValues,
                    headers: HeaderMap,
                    RawQuery(query): RawQuery| {
            let token = secret_hash(&headers)?;
            let mut fields = request::from_query(query.as_deref());

            request::add_path(&mut fields, Q::Call::OPERATION, &uri, path)?;

            let request = fields.read()?;
            let sender = Sender::of_query(token);

            let answer = shared
                .store()?
                .read(move |store, artifacts| steps(context(store, artifacts), &sender, request))
                .await?;

            Ok::<_, ApiError>(reply(answer))
        },
    );

    (Q::Call::OPERATION, handler)
}

pub(super) fn context<'a>(store: &'a dyn Store, artifacts: &'a dyn ArtifactStore) -> Context<'a> {
    Context {
        store,
        clock: &SystemClock,
        ids: &RandomIdentifiers,
        artifacts,
    }
}

fn reply<T: serde::Serialize>(answer: Answer<T>) -> Response {
    respond(answer, |object, repeated| {
        Json(Reply { object, repeated }).into_response()
    })
}

/// Adds the headers that each answer has. `write` makes the reply of a success. It
/// also gets whether the command is a repeat.
pub(super) fn respond<T>(answer: Answer<T>, write: impl FnOnce(T, bool) -> Response) -> Response {
    let repeated = answer.is_repeat();
    let mut response = match answer.result {
        Ok(object) => write(object, repeated),
        Err(error) => ApiError::from(error).into_response(),
    };
    let headers = response.headers_mut();

    if answer.has_no_grants {
        headers.insert(
            HeaderName::from_static(GRANTS_HEADER),
            HeaderValue::from_static(NO_GRANTS),
        );
    }

    // A UUID and a number are always correct in a header.
    if let Some(value) = answer
        .position
        .and_then(|position| HeaderValue::try_from(position.to_string()).ok())
    {
        headers.insert(HeaderName::from_static(POSITION_HEADER), value);
    }

    response
}

#[cfg(test)]
mod tests {
    use std::{
        pin::Pin,
        sync::{OnceLock, mpsc},
        task::{Context as TaskContext, Poll, Waker},
    };

    use axum::{body::to_bytes, http::Request};
    use serde_json::{Value, json};
    use tempfile::TempDir;
    use tokio::runtime::{Builder, Runtime};
    use tower::ServiceExt;
    use trasker_domain::{
        HistoryId, LabelId, Name,
        access::{Handle, Scope, WorkspaceName},
        collaboration::FileLimit,
        events::Cause,
        work::{Label, NewLabel},
    };
    use trasker_operations::{
        Identifiers,
        access::{Secret, initialize},
        artifact_store::LocalArtifactStore,
        flow,
        store::{
            Change, Changes, Position,
            sqlite::{SqliteStore, StoreLock},
        },
    };
    use trasker_protocol::{Lane, UPLOAD_PATH};

    use super::*;
    use crate::{
        http::files,
        open_store::{OpenStore, QUEUE_LIMIT},
    };

    /// A route that only the test has.
    const PANIC: &str = "/v1/test/panic";

    type PendingReply = Pin<Box<dyn Future<Output = Response>>>;

    /// The routes and a store, without a process and a socket. Thus the test
    /// decides when the write thread continues.
    struct Service {
        shared: Arc<Shared>,
        human: Secret,
        runtime: Runtime,
        directory: TempDir,
    }

    impl Service {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            let database = directory.path().join("store.sqlite3");
            let artifacts = LocalArtifactStore::open(&database).unwrap();
            let lock = StoreLock::acquire(&database).unwrap();
            let history = HistoryId::new(RandomIdentifiers.next());
            let store = SqliteStore::create(lock, history).unwrap();
            let secrets = initialize(
                &store,
                &SystemClock,
                &RandomIdentifiers,
                WorkspaceName::new("personal").unwrap(),
                Handle::new("greg").unwrap(),
            )
            .unwrap();

            Self {
                shared: Arc::new(Shared {
                    store: OnceLock::from(OpenStore::new(store, artifacts).unwrap()),
                    file_limit: FileLimit::new(100),
                }),
                human: secrets.human,
                runtime: Builder::new_multi_thread().build().unwrap(),
                directory,
            }
        }

        fn store(&self) -> &OpenStore {
            self.shared.store.get().unwrap()
        }

        /// Prepares a command to create a lane. It starts at its first poll.
        fn create_lane(&self, path: &str, key: &str) -> PendingReply {
            let lane = json!({"key": key, "name": "A lane"});

            self.post(path, self.human.expose(), &lane)
        }

        fn post(&self, path: &str, secret: &str, body: &Value) -> PendingReply {
            let routes = routes()
                .merge(files::routes())
                .route(PANIC, command(prepare_and_panic).1)
                .with_state(Arc::clone(&self.shared));
            let request = Request::post(path)
                .header("Authorization", format!("Bearer {secret}"))
                .body(Body::from(body.to_string()))
                .unwrap();

            Box::pin(async { routes.oneshot(request).await.unwrap() })
        }

        /// Waits for the status and the body of a reply.
        fn finish(&self, reply: PendingReply) -> (u16, Value) {
            self.runtime.block_on(async {
                let reply = reply.await;
                let status = reply.status().as_u16();
                let body = to_bytes(reply.into_body(), usize::MAX).await.unwrap();

                (status, serde_json::from_slice(&body).unwrap())
            })
        }

        /// Holds the write thread until the test drops the sender.
        fn hold_write_thread(&self) -> mpsc::Sender<()> {
            let (started, has_started) = mpsc::channel();
            let (release, released) = mpsc::channel::<()>();
            let shared = Arc::clone(&self.shared);

            self.runtime.spawn(async move {
                let store = shared.store.get().unwrap();

                store
                    .write(move |_, _| {
                        started.send(()).unwrap();
                        released.recv().ok();
                    })
                    .await
            });
            has_started.recv().unwrap();

            release
        }

        fn position(&self) -> Position {
            self.runtime
                .block_on(
                    self.store()
                        .read(|store, _| store.reader().unwrap().position().unwrap()),
                )
                .unwrap()
        }
    }

    /// Polls one time. The request is complete, so the command is then in the
    /// queue.
    fn put_in_queue(reply: &mut PendingReply) {
        let mut context = TaskContext::from_waker(Waker::noop());

        assert!(matches!(reply.as_mut().poll(&mut context), Poll::Pending));
    }

    /// The request does not give its size, so the server finds it while it reads.
    #[test]
    fn a_file_without_a_size_stops_at_the_limit_and_goes() {
        let service = Service::new();
        let send = |text: &str| {
            service.finish(service.post(UPLOAD_PATH, service.human.expose(), &json!(text)))
        };
        let uploads = || {
            let directory = service.directory.path().join("artifacts/uploads");

            std::fs::read_dir(directory).unwrap().count()
        };

        // The body is a JSON text, so it has two more bytes.
        let (status, error) = send(&"a".repeat(99));

        assert_eq!(status, 400);
        assert_eq!(error["error"]["code"], "too_large");
        assert_eq!(
            error["error"]["details"],
            json!({"limit": 100, "actual": null})
        );
        assert_eq!(uploads(), 0);

        let (status, upload) = send(&"a".repeat(98));

        assert_eq!((status, &upload["size"]), (200, &json!(100)));
        assert_eq!(uploads(), 1);
    }

    /// The steps of a command with a fault, after the last moment before the
    /// commit.
    fn prepare_and_panic(context: Context<'_>, _: &Sender, _: flow::CreateLane) -> Answer<Lane> {
        let writer = context.store.writer().unwrap();
        let system = writer.actor_by_handle(&Handle::system()).unwrap().unwrap();
        let mut changes = Changes::new(Cause::system(system.id()), context.clock.now());
        let new = NewLabel {
            id: LabelId::new(context.ids.next()),
            scope: Scope::Workspace,
            name: Name::new("urgent").unwrap(),
            color: None,
            description: None,
        };
        let label = Label::create(new, &[]).unwrap();

        changes.add(context.ids, Change::Label(label));

        let _prepared = writer.prepare(changes).unwrap();

        panic!("this panic is a part of the test");
    }

    #[test]
    fn each_operation_has_its_own_steps() {
        for operation in Operation::ALL {
            assert_eq!(handler(operation).0, operation);
        }
    }

    #[test]
    fn a_command_that_panics_changes_nothing_and_the_next_one_operates() {
        let service = Service::new();
        let before = service.position();
        let (status, body) = service.finish(service.create_lane(PANIC, "SHOP"));

        assert_eq!(status, 500);
        assert_eq!(body["error"]["code"], "internal_error");
        assert!(!body.to_string().contains("this panic"));
        assert_eq!(service.position(), before);

        let (status, _) = service.finish(service.create_lane("/v1/lanes/create", "SHOP"));

        assert_eq!(status, 200);
        // One lane with its seven statuses, and no label.
        assert_eq!(service.position().event.get(), before.event.get() + 8);
    }

    #[test]
    fn a_token_that_is_revoked_while_its_command_waits_does_not_operate() {
        let service = Service::new();
        let human = service.human.expose();
        let create = service.post("/v1/tokens/create", human, &json!({"actor": "greg"}));
        let (_, token) = service.finish(create);
        let before = service.position();
        let release = service.hold_write_thread();
        let revoke = format!("/v1/tokens/{}/revoke", token["id"].as_str().unwrap());
        let lane = json!({"key": "SHOP", "name": "A lane"});
        let mut revoked = service.post(&revoke, human, &json!({}));
        let mut waiting =
            service.post("/v1/lanes/create", token["secret"].as_str().unwrap(), &lane);

        put_in_queue(&mut revoked);
        put_in_queue(&mut waiting);
        drop(release);

        assert_eq!(service.finish(revoked).0, 200);

        let (status, body) = service.finish(waiting);

        assert_eq!(status, 401);
        assert_eq!(body["error"]["code"], "token_invalid");
        // Only the end of the token.
        assert_eq!(service.position().event.get(), before.event.get() + 1);
    }

    #[test]
    fn a_full_queue_refuses_the_next_command() {
        let service = Service::new();
        let _release = service.hold_write_thread();
        let _waiting: Vec<_> = (0..QUEUE_LIMIT)
            .map(|_| {
                let mut reply = service.create_lane("/v1/lanes/create", "SHOP");

                put_in_queue(&mut reply);
                reply
            })
            .collect();
        let (status, body) = service.finish(service.create_lane("/v1/lanes/create", "ENG"));

        assert_eq!(status, 503);
        assert_eq!(body["error"]["class"], "unavailable");
        assert_eq!(body["error"]["code"], "server_not_ready");
    }

    #[test]
    fn a_command_whose_client_is_gone_before_its_turn_does_not_run() {
        let service = Service::new();
        let release = service.hold_write_thread();
        let [mut abandoned, mut waiting] =
            ["GONE", "SHOP"].map(|key| service.create_lane("/v1/lanes/create", key));

        put_in_queue(&mut abandoned);
        put_in_queue(&mut waiting);

        let before = service.position();

        drop(abandoned);
        drop(release);

        assert_eq!(service.finish(waiting).0, 200);
        assert_eq!(service.position().event.get(), before.event.get() + 8);
    }
}
