use thiserror::Error;

use super::{ArtifactFile, Comment};
use crate::{
    ActorId, ArtifactId, Changed, CommentId, LaneId, Name, ProjectId, ShortText, TaskId, Timestamp,
    access::Origin,
    events::{ArtifactAdded, ArtifactArchiving, EventData},
    planning::Project,
    work::{Task, Title},
};

/// A link to something in a different system. The tracker never opens it, and
/// does not check its form.
pub type Uri = ShortText<4_000>;

/// A stored file or a link that work uses or produces. Its content never changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artifact(StoredArtifact);

/// The values of an artifact, for code that loads one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Artifact` describe the values")]
pub struct StoredArtifact {
    pub id: ArtifactId,
    pub parent: ArtifactParent,
    pub title: Title,
    pub content: ArtifactContent,
    pub usage: ArtifactUsage,
    pub kind: Option<Name>,
    pub origin: Origin,
    pub replaces: Option<ArtifactId>,
    pub created_by: ActorId,
    pub created_at: Timestamp,
    pub is_archived: bool,
}

/// The values of an artifact that does not exist yet.
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the methods of `Artifact` describe the values")]
pub struct NewArtifact<'a> {
    pub id: ArtifactId,
    pub parent: NewArtifactParent<'a>,
    pub title: Title,
    pub content: ArtifactContent,
    pub usage: ArtifactUsage,
    pub kind: Option<Name>,
    pub origin: Origin,
    /// The older artifact that this one replaces.
    pub replaces: Option<&'a Artifact>,
    pub created_by: ActorId,
    pub created_at: Timestamp,
}

/// The object that gets a new artifact.
#[derive(Clone, Copy, Debug)]
pub enum NewArtifactParent<'a> {
    /// A task.
    Task(&'a Task),
    /// A comment, with its task.
    Comment(&'a Comment, &'a Task),
    /// A project.
    Project(&'a Project),
}

/// The object that an artifact belongs to. It never changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtifactParent {
    /// A task.
    Task(TaskId),
    /// A comment, which never moves to a different task.
    Comment {
        /// The comment.
        comment: CommentId,
        /// The task of the comment.
        task: TaskId,
    },
    /// A project.
    Project(ProjectId),
}

/// What an artifact consists of: exactly one of the two.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtifactContent {
    /// Something in a different system.
    Link(Uri),
    /// A file in the artifact store.
    File(ArtifactFile),
}

/// What the work does with an artifact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtifactUsage {
    /// The work uses it.
    Input,
    /// The work produces it.
    Output,
}

/// A new artifact cannot replace the older one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum ReplaceArtifactError {
    /// The two belong to different work, so they can have different readers.
    #[error("must be an artifact of the same task, of one of its comments, or of the same project")]
    DifferentWork,
    /// New data cannot use an archived object.
    #[error("the artifact {0} is archived")]
    Archived(ArtifactId),
}

impl NewArtifactParent<'_> {
    fn stored(self) -> ArtifactParent {
        match self {
            Self::Task(task) => ArtifactParent::Task(task.id()),
            Self::Comment(comment, task) => ArtifactParent::Comment {
                comment: comment.id(),
                task: task.id(),
            },
            Self::Project(project) => ArtifactParent::Project(project.id()),
        }
    }

    fn lane(self) -> Option<LaneId> {
        match self {
            Self::Task(task) | Self::Comment(_, task) => Some(task.lane()),
            Self::Project(_) => None,
        }
    }
}

impl ArtifactParent {
    /// The task, also for an artifact of one of its comments.
    #[must_use]
    pub fn task(self) -> Option<TaskId> {
        match self {
            Self::Task(task) | Self::Comment { task, .. } => Some(task),
            Self::Project(_) => None,
        }
    }

    /// The comment, if the artifact belongs to one.
    #[must_use]
    pub fn comment(self) -> Option<CommentId> {
        match self {
            Self::Comment { comment, .. } => Some(comment),
            Self::Task(_) | Self::Project(_) => None,
        }
    }

    /// The project, if the artifact belongs to one.
    #[must_use]
    pub fn project(self) -> Option<ProjectId> {
        match self {
            Self::Project(project) => Some(project),
            Self::Task(_) | Self::Comment { .. } => None,
        }
    }

    /// Says if the same actors can always read the artifacts of both.
    fn is_same_work(self, other: Self) -> bool {
        (self.task(), self.project()) == (other.task(), other.project())
    }
}

impl Artifact {
    /// Adds an artifact to a task, a comment or a project. The older artifact
    /// that it replaces does not change.
    ///
    /// # Errors
    ///
    /// Refuses to replace an archived artifact, or one of different work.
    pub fn add(new: NewArtifact<'_>) -> Result<Changed<Self>, ReplaceArtifactError> {
        let NewArtifact {
            id,
            parent,
            title,
            content,
            usage,
            kind,
            origin,
            replaces,
            created_by,
            created_at,
        } = new;
        let lane = parent.lane();
        let parent = parent.stored();

        if let Some(older) = replaces {
            if !parent.is_same_work(older.parent()) {
                return Err(ReplaceArtifactError::DifferentWork);
            }

            if older.is_archived() {
                return Err(ReplaceArtifactError::Archived(older.id()));
            }
        }

        let artifact = Self(StoredArtifact {
            id,
            parent,
            title,
            content,
            usage,
            kind,
            origin,
            replaces: replaces.map(Self::id),
            created_by,
            created_at,
            is_archived: false,
        });
        let event = EventData::ArtifactAdded(ArtifactAdded {
            artifact: artifact.clone(),
            lane,
        });

        Ok(Changed::new(artifact, event))
    }

    /// Hides the artifact in lists. Each reader can still find it. `lane` is
    /// the lane of its task now.
    #[must_use]
    pub fn archive(&self, lane: Option<LaneId>) -> Changed<Self> {
        self.with_archived(true, lane, EventData::ArtifactArchived)
    }

    /// Shows the artifact in lists again.
    #[must_use]
    pub fn restore(&self, lane: Option<LaneId>) -> Changed<Self> {
        self.with_archived(false, lane, EventData::ArtifactRestored)
    }

    fn with_archived(
        &self,
        is_archived: bool,
        lane: Option<LaneId>,
        event: impl FnOnce(ArtifactArchiving) -> EventData,
    ) -> Changed<Self> {
        if self.is_archived() == is_archived {
            return Changed::existing(self.clone(), []);
        }

        let artifact = Self(StoredArtifact {
            is_archived,
            ..self.0.clone()
        });
        let change = ArtifactArchiving {
            artifact: self.id(),
            lane,
        };

        Changed::existing(artifact, [event(change)])
    }

    /// Builds an artifact that a store already contains.
    #[must_use]
    pub fn from_stored(stored: StoredArtifact) -> Self {
        Self(stored)
    }

    /// The permanent identifier.
    #[must_use]
    pub fn id(&self) -> ArtifactId {
        self.0.id
    }

    /// The object that it belongs to.
    #[must_use]
    pub fn parent(&self) -> ArtifactParent {
        self.0.parent
    }

    /// What it is, in one line.
    #[must_use]
    pub fn title(&self) -> &Title {
        &self.0.title
    }

    /// The link or the file.
    #[must_use]
    pub fn content(&self) -> &ArtifactContent {
        &self.0.content
    }

    /// The link, if the artifact is not a file.
    #[must_use]
    pub fn uri(&self) -> Option<&Uri> {
        match &self.0.content {
            ArtifactContent::Link(uri) => Some(uri),
            ArtifactContent::File(_) => None,
        }
    }

    /// The file, if the artifact is not a link.
    #[must_use]
    pub fn file(&self) -> Option<&ArtifactFile> {
        match &self.0.content {
            ArtifactContent::Link(_) => None,
            ArtifactContent::File(file) => Some(file),
        }
    }

    /// What the work does with it.
    #[must_use]
    pub fn usage(&self) -> ArtifactUsage {
        self.0.usage
    }

    /// The type of the content, in words of the caller, such as `pull_request`.
    #[must_use]
    pub fn kind(&self) -> Option<&Name> {
        self.0.kind.as_ref()
    }

    /// Whether the content came from outside. It never changes.
    #[must_use]
    pub fn origin(&self) -> Origin {
        self.0.origin
    }

    /// The older artifact that this one replaces.
    #[must_use]
    pub fn replaces(&self) -> Option<ArtifactId> {
        self.0.replaces
    }

    /// The actor that added it.
    #[must_use]
    pub fn created_by(&self) -> ActorId {
        self.0.created_by
    }

    /// When the actor added it.
    #[must_use]
    pub fn created_at(&self) -> Timestamp {
        self.0.created_at
    }

    /// Says if new data cannot use it.
    #[must_use]
    pub fn is_archived(&self) -> bool {
        self.0.is_archived
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::planning::NewProject;

    const LANE: LaneId = LaneId::new(Uuid::from_u128(1));

    fn project(id: u128) -> Project {
        let new = NewProject {
            id: ProjectId::new(Uuid::from_u128(id)),
            name: Name::new("Launch").unwrap(),
            description: None,
            target_at: None,
        };

        Project::create(new, &[]).unwrap().object().clone()
    }

    fn add(
        id: u128,
        parent: &Project,
        replaces: Option<&Artifact>,
    ) -> Result<Changed<Artifact>, ReplaceArtifactError> {
        Artifact::add(NewArtifact {
            id: ArtifactId::new(Uuid::from_u128(id)),
            parent: NewArtifactParent::Project(parent),
            title: Title::new("Report").unwrap(),
            content: ArtifactContent::Link(Uri::new("https://example.com/1").unwrap()),
            usage: ArtifactUsage::Output,
            kind: None,
            origin: Origin::Internal,
            replaces,
            created_by: ActorId::new(Uuid::from_u128(2)),
            created_at: Timestamp::from_unix_millis(3),
        })
    }

    /// The task decides who reads the artifacts of its comments.
    #[test]
    fn the_artifacts_of_a_task_and_of_its_comments_are_of_the_same_work() {
        let [first, second] = [1, 2].map(Uuid::from_u128);
        let of_comment = |comment, task| ArtifactParent::Comment {
            comment: CommentId::new(comment),
            task: TaskId::new(task),
        };
        let task = ArtifactParent::Task(TaskId::new(first));

        for (other, expected) in [
            (task, true),
            (of_comment(first, first), true),
            (of_comment(second, first), true),
            (of_comment(first, second), false),
            (ArtifactParent::Task(TaskId::new(second)), false),
            // The identifiers are equal here.
            (ArtifactParent::Project(ProjectId::new(first)), false),
        ] {
            assert_eq!(task.is_same_work(other), expected, "{other:?}");
            assert_eq!(other.is_same_work(task), expected, "{other:?}");
        }
    }

    #[test]
    fn an_artifact_replaces_one_of_the_same_project_that_is_not_archived() {
        let [launch, other] = [1, 2].map(project);
        let old = add(3, &launch, None).unwrap().object().clone();
        let new = add(4, &launch, Some(&old)).unwrap();

        assert_eq!(new.object().replaces(), Some(old.id()));
        assert_eq!(
            add(4, &other, Some(&old)),
            Err(ReplaceArtifactError::DifferentWork)
        );

        let archived = old.archive(None).object().clone();

        assert_eq!(
            add(4, &launch, Some(&archived)),
            Err(ReplaceArtifactError::Archived(old.id()))
        );
    }

    #[test]
    fn only_a_change_of_the_state_has_an_event() {
        let artifact = add(3, &project(1), None).unwrap().object().clone();
        let change = ArtifactArchiving {
            artifact: artifact.id(),
            lane: Some(LANE),
        };
        let archived = artifact.archive(Some(LANE));

        assert_eq!(archived.events(), [EventData::ArtifactArchived(change)]);

        let archived = archived.object();

        assert!(archived.is_archived());
        assert_eq!(archived.archive(Some(LANE)).events(), []);
        assert_eq!(artifact.restore(Some(LANE)).events(), []);
        assert_eq!(
            archived.restore(Some(LANE)).events(),
            [EventData::ArtifactRestored(change)]
        );
        assert_eq!(*archived.restore(Some(LANE)).object(), artifact);
    }
}
