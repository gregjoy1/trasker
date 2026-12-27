use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;
use trasker_domain::{
    HistoryId, Name, Timestamp,
    access::{Handle, WorkspaceName},
};
use trasker_operations::{
    Context, Credentials, Identifiers,
    access::{Initialized, initialize},
    fields::{Fields, FromFields},
    flow::create_lane,
    store::{
        Store,
        sqlite::{SqliteStore, StoreLock},
    },
    work::{
        assign_task, create_label, create_task, set_task_metadata, set_task_status, show_task,
        take_task,
    },
};
use trasker_protocol::{
    AssignTask, CreateLabel, CreateLane, CreateTask, ExpectedHolder, SetTaskMetadata,
    SetTaskStatus, ShowTask, StatusType, TakeTask, TaskOrKey, time_to_text,
};

use super::{
    SampleError,
    past::{Past, Span},
};

const HUMAN: &str = "robin";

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
            Handle::new(HUMAN)?,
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

    /// Makes a label for a lane, or for the workspace.
    pub(crate) fn label(
        &self,
        lane: Option<&str>,
        name: &str,
        description: &str,
    ) -> Result<(), SampleError> {
        let request = checked(&CreateLabel {
            name: name.to_owned(),
            lane: lane.map(str::to_owned),
            color: None,
            description: Some(description.to_owned()),
        })?;

        create_label(self.context(), &self.credentials(Sender::Human)?, request).result?;

        Ok(())
    }

    /// Gives the key of the new task.
    pub(crate) fn task(&self, sender: Sender, task: &CreateTask) -> Result<String, SampleError> {
        let created =
            create_task(self.context(), &self.credentials(sender)?, checked(task)?).result?;

        Ok(match created {
            TaskOrKey::Task(task) => task.key,
            TaskOrKey::Key { key } => key,
        })
    }

    pub(crate) fn take(&self, sender: Sender, task: &str) -> Result<(), SampleError> {
        let request = checked(&TakeTask {
            task: task.to_owned(),
        })?;

        take_task(self.context(), &self.credentials(sender)?, request).result?;

        Ok(())
    }

    /// The human reserves a task that has no assignee for the first agent.
    pub(crate) fn reserve_for_agent(&self, task: &str) -> Result<(), SampleError> {
        let request = checked(&AssignTask {
            task: task.to_owned(),
            assignee: "agent".to_owned(),
            expected: ExpectedHolder {
                expected_assignee: None,
                expected_assignee_session: None,
                expected_taken_at: None,
            },
        })?;

        assign_task(self.context(), &self.credentials(Sender::Human)?, request).result?;

        Ok(())
    }

    pub(crate) fn move_to(
        &self,
        sender: Sender,
        task: &str,
        status_type: StatusType,
    ) -> Result<(), SampleError> {
        self.set_status(sender, task, status_type, false)
    }

    /// Moves a task and ends the hold of the sender.
    pub(crate) fn hand_over(
        &self,
        sender: Sender,
        task: &str,
        status_type: StatusType,
    ) -> Result<(), SampleError> {
        self.set_status(sender, task, status_type, true)
    }

    fn set_status(
        &self,
        sender: Sender,
        task: &str,
        status_type: StatusType,
        release: bool,
    ) -> Result<(), SampleError> {
        let credentials = self.credentials(sender)?;
        let request = checked(&ShowTask {
            task: task.to_owned(),
        })?;
        let read = show_task(self.context(), &credentials, request).result?;
        let request = checked(&SetTaskStatus {
            task: task.to_owned(),
            version: read.version,
            status: None,
            status_type: Some(status_type),
            cancel_sub_tasks: false,
            release,
            expected: release.then_some(ExpectedHolder {
                expected_assignee: read.assignee.map(|actor| actor.handle),
                expected_assignee_session: read.assignee_session,
                expected_taken_at: read.taken_at,
            }),
        })?;

        set_task_status(self.context(), &credentials, request).result?;

        Ok(())
    }

    pub(crate) fn set_metadata(
        &self,
        sender: Sender,
        task: &str,
        key: &str,
        value: impl Into<Value>,
    ) -> Result<(), SampleError> {
        let request = checked(&SetTaskMetadata {
            task: task.to_owned(),
            version: None,
            metadata: [(key.to_owned(), value.into())].into(),
            expected: BTreeMap::new(),
        })?;

        set_task_metadata(self.context(), &self.credentials(sender)?, request).result?;

        Ok(())
    }

    /// The number of the last event.
    pub(crate) fn last_event(&self) -> Result<i64, SampleError> {
        Ok(self.store.reader()?.position()?.event.get())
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
