/// Makes the types of the objects and of their events from one list. The full
/// names are here, so that a search for the name of an event finds it.
macro_rules! event_types {
    ($($object:ident = $object_name:literal {
        $($event:ident = $event_name:literal,)+
    })+) => {
        /// The type of an object that events change. Its name is also the name
        /// of the group of its events.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[expect(missing_docs, reason = "each name is the type of the object")]
        pub enum ObjectType {
            $($object,)+
        }

        /// The type of an event.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[expect(missing_docs, reason = "each name is the type of the event")]
        pub enum EventType {
            $($($event,)+)+
        }

        impl ObjectType {
            /// Each type of object.
            pub const ALL: &'static [Self] = &[$(Self::$object,)+];

            /// The permanent name, such as `task`.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$object => $object_name,)+
                }
            }
        }

        impl EventType {
            /// Each type of event.
            pub const ALL: &'static [Self] = &[$($(Self::$event,)+)+];

            /// The permanent name, such as `task.created`. Stores and programs
            /// contain it, so it never changes.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $($(Self::$event => $event_name,)+)+
                }
            }

            /// The type of the object that changed.
            #[must_use]
            pub const fn object(self) -> ObjectType {
                match self {
                    $($(Self::$event => ObjectType::$object,)+)+
                }
            }
        }
    };
}

event_types! {
    Workspace = "workspace" {
        WorkspaceInitialized = "workspace.initialized",
        WorkspaceUpdated = "workspace.updated",
    }
    Actor = "actor" {
        ActorCreated = "actor.created",
        ActorUpdated = "actor.updated",
        ActorDeactivated = "actor.deactivated",
        ActorReactivated = "actor.reactivated",
    }
    Grant = "grant" {
        GrantGiven = "grant.given",
        GrantRevoked = "grant.revoked",
    }
    Token = "token" {
        TokenCreated = "token.created",
        TokenRevoked = "token.revoked",
    }
    Label = "label" {
        LabelCreated = "label.created",
        LabelUpdated = "label.updated",
        LabelArchived = "label.archived",
        LabelRestored = "label.restored",
    }
    Lane = "lane" {
        LaneCreated = "lane.created",
        LaneUpdated = "lane.updated",
        LaneArchived = "lane.archived",
        LaneRestored = "lane.restored",
    }
    Status = "status" {
        StatusCreated = "status.created",
        StatusUpdated = "status.updated",
        StatusArchived = "status.archived",
        StatusRestored = "status.restored",
    }
    Project = "project" {
        ProjectCreated = "project.created",
        ProjectUpdated = "project.updated",
        ProjectStatusChanged = "project.status_changed",
        ProjectArchived = "project.archived",
        ProjectRestored = "project.restored",
    }
    Task = "task" {
        TaskCreated = "task.created",
        TaskUpdated = "task.updated",
        TaskParentChanged = "task.parent_changed",
        TaskProjectChanged = "task.project_changed",
        TaskStatusChanged = "task.status_changed",
        TaskLaneChanged = "task.lane_changed",
        TaskLabelsChanged = "task.labels_changed",
        TaskTaken = "task.taken",
        TaskReleased = "task.released",
        TaskAssigned = "task.assigned",
        TaskMetadataChanged = "task.metadata_changed",
        TaskBlocked = "task.blocked",
        TaskUnblocked = "task.unblocked",
        TaskSubTasksClosed = "task.sub_tasks_closed",
    }
    Relation = "relation" {
        RelationAdded = "relation.added",
        RelationRemoved = "relation.removed",
    }
    Comment = "comment" {
        CommentAdded = "comment.added",
        CommentEdited = "comment.edited",
        CommentMentioned = "comment.mentioned",
    }
    // A question is a comment, and these events have its identifier.
    Question = "question" {
        QuestionAsked = "question.asked",
        QuestionReplied = "question.replied",
        QuestionAnswered = "question.answered",
        QuestionWithdrawn = "question.withdrawn",
    }
    Artifact = "artifact" {
        ArtifactAdded = "artifact.added",
        ArtifactArchived = "artifact.archived",
        ArtifactRestored = "artifact.restored",
    }
}

impl ObjectType {
    /// Finds the type with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|object| object.name() == name)
    }
}

impl EventType {
    /// Finds the type with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|event| event.name() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A group follows the names of the events.
    #[test]
    fn the_name_of_an_event_starts_with_the_name_of_its_object() {
        for event in EventType::ALL {
            let (object, _) = event.name().split_once('.').unwrap();

            assert_eq!(object, event.object().name(), "{event:?}");
            assert_eq!(EventType::from_name(event.name()), Some(*event));
        }
    }
}
