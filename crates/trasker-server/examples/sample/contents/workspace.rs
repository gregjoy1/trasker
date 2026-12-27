use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;
use trasker_domain::{
    HistoryId, Name, Timestamp,
    access::{Handle, WorkspaceName},
};
use trasker_operations::{
    Context, Identifiers, Sender,
    access::{SecretHash, create_actor, create_token, give_grant, initialize},
    artifact_store::LocalArtifactStore,
    fields::{Fields, FromFields},
    flow::{
        archive_status, create_lane, create_status, reorder_statuses, show_lane, update_status,
    },
    store::{
        Store,
        sqlite::{SqliteStore, StoreLock},
    },
    work::{
        assign_task, create_label, create_task, move_task_lane, set_task_metadata, set_task_status,
        show_task, take_task,
    },
};
use trasker_protocol::{
    ArchiveStatus, AssignTask, CreateActor, CreateLabel, CreateLane, CreateStatus, CreateTask,
    CreateToken, Edit, ExpectedHolder, GiveGrant, Lane, Level, MoveTaskLane, ReorderStatuses,
    SetTaskMetadata, SetTaskStatus, ShowLane, ShowTask, StatusType, TakeTask, Task, TaskOrKey,
    UpdateStatus, time_to_text,
};

use super::{
    SampleError, Secrets,
    past::{Past, Span},
};

/// The handle of the workspace admin.
pub(crate) const HUMAN: &str = "robin";

/// A new store, with everything that the real operations need.
pub(crate) struct SampleWorkspace {
    store: SqliteStore,
    artifacts: LocalArtifactStore,
    past: Past,
    secrets: Secrets,
}

/// Who sends a command.
#[derive(Clone, Copy)]
pub(crate) enum SampleActor {
    /// The workspace admin.
    Human,
    /// The first agent, with the name of its session.
    Agent(&'static str),
    /// An actor that the sample added, with the hash of its secret.
    Added(SecretHash),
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
        let artifacts = LocalArtifactStore::open(lock.store())?;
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
            artifacts,
            past,
            secrets: Secrets {
                human: secrets.human,
                agent: secrets.agent,
                added: Vec::new(),
            },
        })
    }

    pub(crate) fn into_secrets(self) -> Secrets {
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

        create_lane(self.context(), &self.sender(SampleActor::Human)?, request).result?;

        Ok(())
    }

    /// Makes an actor with a token and one grant.
    pub(crate) fn actor(
        &mut self,
        handle: &'static str,
        actor: &CreateActor,
        level: Level,
        lane: &str,
    ) -> Result<SampleActor, SampleError> {
        let human = self.sender(SampleActor::Human)?;
        let token = checked(&CreateToken {
            actor: handle.to_owned(),
            name: None,
            kind: None,
            expires_at: None,
        })?;
        let grant = checked(&GiveGrant {
            actor: handle.to_owned(),
            level,
            lane: Some(lane.to_owned()),
            project: None,
            whole_workspace: false,
        })?;

        create_actor(self.context(), &human, checked(actor)?).result?;
        give_grant(self.context(), &human, grant).result?;

        let created = create_token(self.context(), &human, token).result?;
        let hash = SecretHash::of(created.secret.expose());

        self.secrets.added.push((handle, created.secret));

        Ok(SampleActor::Added(hash))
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

        create_label(self.context(), &self.sender(SampleActor::Human)?, request).result?;

        Ok(())
    }

    /// Makes a status, which is the last one of its lane.
    pub(crate) fn status(&self, status: &CreateStatus) -> Result<(), SampleError> {
        let human = self.sender(SampleActor::Human)?;

        create_status(self.context(), &human, checked(status)?).result?;

        Ok(())
    }

    pub(crate) fn rename_status(
        &self,
        lane: &str,
        name: &str,
        new_name: &str,
    ) -> Result<(), SampleError> {
        let request = checked(&UpdateStatus {
            status: self.status_id(lane, name)?,
            name: Some(new_name.to_owned()),
            color: Edit::Keep,
            description: Edit::Keep,
        })?;

        update_status(self.context(), &self.sender(SampleActor::Human)?, request).result?;

        Ok(())
    }

    pub(crate) fn archive_status(&self, lane: &str, name: &str) -> Result<(), SampleError> {
        let request = checked(&ArchiveStatus {
            status: self.status_id(lane, name)?,
        })?;

        archive_status(self.context(), &self.sender(SampleActor::Human)?, request).result?;

        Ok(())
    }

    /// `names` has each status of the lane that is not archived.
    pub(crate) fn order_statuses(&self, lane: &str, names: &[&str]) -> Result<(), SampleError> {
        let request = checked(&ReorderStatuses {
            lane: lane.to_owned(),
            statuses: names.iter().map(|name| (*name).to_owned()).collect(),
        })?;

        reorder_statuses(self.context(), &self.sender(SampleActor::Human)?, request).result?;

        Ok(())
    }

    /// The change of a status needs its identifier.
    fn status_id(&self, lane: &str, name: &str) -> Result<String, SampleError> {
        let request = checked(&ShowLane {
            lane: lane.to_owned(),
        })?;
        let Lane { statuses, .. } =
            show_lane(self.context(), &self.sender(SampleActor::Human)?, request).result?;

        statuses
            .iter()
            .find(|status| status.name == name)
            .map(|status| status.id.to_string())
            .ok_or_else(|| SampleError::NoStatus(name.to_owned()))
    }

    /// Gives the key of the new task.
    pub(crate) fn task(
        &self,
        actor: SampleActor,
        task: &CreateTask,
    ) -> Result<String, SampleError> {
        let created = create_task(self.context(), &self.sender(actor)?, checked(task)?).result?;

        Ok(match created {
            TaskOrKey::Task(task) => task.key,
            TaskOrKey::Key { key } => key,
        })
    }

    pub(crate) fn take(&self, actor: SampleActor, task: &str) -> Result<(), SampleError> {
        let request = checked(&TakeTask {
            task: task.to_owned(),
        })?;

        take_task(self.context(), &self.sender(actor)?, request).result?;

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

        assign_task(self.context(), &self.sender(SampleActor::Human)?, request).result?;

        Ok(())
    }

    pub(crate) fn move_to(
        &self,
        actor: SampleActor,
        task: &str,
        status_type: StatusType,
    ) -> Result<(), SampleError> {
        self.set_status(actor, task, status_type, false)
    }

    /// Moves a task to a different lane. It gets a new key.
    pub(crate) fn move_lane(
        &self,
        actor: SampleActor,
        task: &str,
        lane: &str,
    ) -> Result<(), SampleError> {
        let sender = self.sender(actor)?;
        let request = checked(&MoveTaskLane {
            task: task.to_owned(),
            version: self.show(&sender, task)?.version,
            lane: lane.to_owned(),
            status: None,
            status_type: None,
            cancel_sub_tasks: false,
        })?;

        move_task_lane(self.context(), &sender, request).result?;

        Ok(())
    }

    /// Moves a task and ends the hold of the actor.
    pub(crate) fn hand_over(
        &self,
        actor: SampleActor,
        task: &str,
        status_type: StatusType,
    ) -> Result<(), SampleError> {
        self.set_status(actor, task, status_type, true)
    }

    fn set_status(
        &self,
        actor: SampleActor,
        task: &str,
        status_type: StatusType,
        release: bool,
    ) -> Result<(), SampleError> {
        let sender = self.sender(actor)?;
        let read = self.show(&sender, task)?;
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

        set_task_status(self.context(), &sender, request).result?;

        Ok(())
    }

    fn show(&self, sender: &Sender, task: &str) -> Result<Task, SampleError> {
        let request = checked(&ShowTask {
            task: task.to_owned(),
        })?;

        Ok(show_task(self.context(), sender, request).result?)
    }

    pub(crate) fn set_metadata(
        &self,
        actor: SampleActor,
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

        set_task_metadata(self.context(), &self.sender(actor)?, request).result?;

        Ok(())
    }

    /// The number of the last event.
    pub(crate) fn last_event(&self) -> Result<i64, SampleError> {
        Ok(self.store.reader()?.position()?.event.get())
    }

    pub(super) fn context(&self) -> Context<'_> {
        Context {
            store: &self.store,
            clock: &self.past,
            ids: &self.past,
            artifacts: &self.artifacts,
        }
    }

    pub(super) fn sender(&self, actor: SampleActor) -> Result<Sender, SampleError> {
        let (token, session) = match actor {
            SampleActor::Human => (self.secrets.human.hash(), None),
            SampleActor::Agent(session) => (self.secrets.agent.hash(), Some(Name::new(session)?)),
            SampleActor::Added(token) => (token, None),
        };

        Ok(Sender {
            token,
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
        project: None,
        relations: BTreeMap::new(),
        origin: None,
        external_ref: None,
        metadata: BTreeMap::new(),
        artifacts: Vec::new(),
    }
}

/// Reads a request in the same way as the server, so it obeys the same rules.
pub(super) fn checked<T: FromFields>(request: &impl Serialize) -> Result<T, SampleError> {
    let fields = serde_json::from_value(serde_json::to_value(request)?)?;

    Ok(Fields::new(fields).read()?)
}
