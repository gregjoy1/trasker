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
use trasker_domain::Name;
use trasker_operations::{
    Answer, Context, Credentials, RandomIdentifiers, SystemClock,
    fields::FromFields,
    flow::{create_lane, list_lanes},
    store::Store,
    work::{create_task, list_tasks, show_task},
};
use trasker_protocol::{
    Call, CreateLane, CreateTask, GRANTS_HEADER, ListLanes, ListTasks, NO_GRANTS, Operation,
    POSITION_HEADER, ShowTask,
};

use super::{Shared, error::ApiError, request, token::secret_hash};

/// The steps of an operation. `Q` is its checked request, and `C` its entry in
/// the list.
type Steps<C, Q> = fn(Context<'_>, &Credentials, Q) -> Answer<<C as Call>::Response>;

/// The values in the path. There are none if the path is not UTF-8.
pub(super) type PathValues = Result<RawPathParams, RawPathParamsRejection>;

pub(super) fn routes() -> Router<Arc<Shared>> {
    Operation::ALL
        .into_iter()
        .fold(Router::new(), |router, operation| {
            router.route(operation.entry().path, handler(operation))
        })
}

fn handler(operation: Operation) -> MethodRouter<Arc<Shared>> {
    match operation {
        Operation::LaneCreate => command::<CreateLane, _>(create_lane),
        Operation::LaneList => query::<ListLanes, _>(list_lanes),
        Operation::TaskCreate => command::<CreateTask, _>(create_task),
        Operation::TaskList => query::<ListTasks, _>(list_tasks),
        Operation::TaskShow => query::<ShowTask, _>(show_task),
    }
}

fn command<C, Q>(steps: Steps<C, Q>) -> MethodRouter<Arc<Shared>>
where
    C: Call<Response: Send> + 'static,
    Q: FromFields + Send + 'static,
{
    post(
        async move |State(shared): State<Arc<Shared>>,
                    uri: Uri,
                    path: PathValues,
                    headers: HeaderMap,
                    body: Body| {
            let token = secret_hash(&headers)?;
            let mut fields = request::from_body(&headers, body).await?;

            request::add_path(&mut fields, &uri, path)?;

            // The caller of `read` gets a wrong session with the other mistakes.
            let session = fields.optional("session", Name::new).flatten();
            let request = fields.read()?;
            let credentials = Credentials { token, session };

            let answer = shared
                .store()?
                .write(move |store| steps(context(store), &credentials, request))
                .await?;

            Ok::<_, ApiError>(reply(answer))
        },
    )
}

fn query<C, Q>(steps: Steps<C, Q>) -> MethodRouter<Arc<Shared>>
where
    C: Call<Response: Send> + 'static,
    Q: FromFields + Send + 'static,
{
    get(
        async move |State(shared): State<Arc<Shared>>,
                    uri: Uri,
                    path: PathValues,
                    headers: HeaderMap,
                    RawQuery(query): RawQuery| {
            let token = secret_hash(&headers)?;
            let mut fields = request::from_query(query.as_deref());

            request::add_path(&mut fields, &uri, path)?;

            let request = fields.read()?;
            let credentials = Credentials {
                token,
                session: None,
            };

            let answer = shared
                .store()?
                .read(move |store| steps(context(store), &credentials, request))
                .await?;

            Ok::<_, ApiError>(reply(answer))
        },
    )
}

fn context(store: &dyn Store) -> Context<'_> {
    Context {
        store,
        clock: &SystemClock,
        ids: &RandomIdentifiers,
    }
}

fn reply<T: serde::Serialize>(answer: Answer<T>) -> Response {
    let mut response = match answer.result {
        Ok(object) => Json(object).into_response(),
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
    if let Some(value) = answer.position.and_then(|position| {
        HeaderValue::try_from(format!("{}:{}", position.history, position.event.get())).ok()
    }) {
        headers.insert(HeaderName::from_static(POSITION_HEADER), value);
    }

    response
}
