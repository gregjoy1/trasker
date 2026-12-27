use std::collections::BTreeMap;

use serde::Serialize;
use trasker_domain::{
    HistoryId, Name, Timestamp,
    access::{Handle, WorkspaceName},
};
use trasker_operations::{
    Context, Credentials, Identifiers,
    access::{Initialized, initialize},
    fields::{Fields, FromFields},
    flow::create_lane,
    store::sqlite::{SqliteStore, StoreLock},
    work::create_task,
};
use trasker_protocol::{CreateLane, CreateTask, StatusType, time_to_text};

use super::{
    SampleError,
    past::{Past, Span},
};

/// A new store, with everything that the real operations need.
pub(crate) struct SampleWorkspace {
    store: SqliteStore,
    past: Past,
    secrets: Initialized,
}

/// Who sends a command.
#[derive(Clone, Copy)]
pub(crate) enum Sender {
    /// The workspace admin.
    Human,
    /// The first agent, with the name of its session.
    Agent(&'static str),
}

impl SampleWorkspace {
    /// Does the same as `trasker-server init`, at a time in the past.
    pub(crate) fn create(
        name: &str,
        lock: StoreLock,
        base: Timestamp,
        started: Span,
    ) -> Result<Self, SampleError> {
        let past = Past::new(base, started);
        let store = SqliteStore::create(lock, HistoryId::new(past.next()))?;
        let secrets = initialize(
            &store,
            &past,
            &past,
            WorkspaceName::new(name)?,
            Handle::new("robin")?,
        )?;

        Ok(Self {
            store,
            past,
            secrets,
        })
    }

    pub(crate) fn into_secrets(self) -> Initialized {
        self.secrets
    }

    /// Moves the clock. The commands after this have the new time.
    pub(crate) fn go_to(&self, before_base: Span) -> Result<(), SampleError> {
        Ok(self.past.go_to(before_base)?)
    }

    /// The text of a time after the base time.
    pub(crate) fn after_base(&self, span: Span) -> Option<String> {
        time_to_text(self.past.after_base(span))
    }

    /// Makes a lane as `trasker init` does, so the first agent works on it.
    pub(crate) fn lane(&self, key: &str, name: &str, description: &str) -> Result<(), SampleError> {
        let request = checked(&CreateLane {
            key: key.to_owned(),
            name: name.to_owned(),
            description: Some(description.to_owned()),
            local_agent_works: true,
        })?;

        create_lane(self.context(), &self.credentials(Sender::Human)?, request).result?;

        Ok(())
    }

    pub(crate) fn task(&self, sender: Sender, task: &CreateTask) -> Result<(), SampleError> {
        create_task(self.context(), &self.credentials(sender)?, checked(task)?).result?;

        Ok(())
    }

    fn context(&self) -> Context<'_> {
        Context {
            store: &self.store,
            clock: &self.past,
            ids: &self.past,
        }
    }

    fn credentials(&self, sender: Sender) -> Result<Credentials, SampleError> {
        let (secret, session) = match sender {
            Sender::Human => (&self.secrets.human, None),
            Sender::Agent(session) => (&self.secrets.agent, Some(Name::new(session)?)),
        };

        Ok(Credentials {
            token: secret.hash(),
            session,
            request: None,
        })
    }
}

/// The request for a task without its optional values.
pub(crate) fn task(lane: &str, status_type: StatusType, title: &str) -> CreateTask {
    CreateTask {
        lane: lane.to_owned(),
        title: title.to_owned(),
        description: None,
        priority: None,
        due_at: None,
        labels: Vec::new(),
        status: None,
        status_type: Some(status_type),
        parent: None,
        relations: BTreeMap::new(),
        origin: None,
        external_ref: None,
        metadata: BTreeMap::new(),
    }
}

/// Reads a request in the same way as the server, so it obeys the same rules.
fn checked<T: FromFields>(request: &impl Serialize) -> Result<T, SampleError> {
    let fields = serde_json::from_value(serde_json::to_value(request)?)?;

    Ok(Fields::new(fields).read()?)
}
