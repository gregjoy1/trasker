#![warn(clippy::wildcard_enum_match_arm)]

use serde::{Serialize, de::DeserializeOwned};
use trasker_domain::access::Level;

/// A command or a query of the model. Each one has a route and a command in
/// the command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(missing_docs, reason = "the entry gives the name of each operation")]
pub enum Operation {
    ActorCreate,
    ActorDeactivate,
    ActorList,
    ActorReactivate,
    ActorShow,
    ActorUpdate,
    ArtifactAdd,
    ArtifactArchive,
    ArtifactList,
    ArtifactRestore,
    ArtifactShow,
    CommentAdd,
    CommentEdit,
    CommentList,
    CommentReply,
    EventList,
    GrantGive,
    GrantList,
    GrantRevoke,
    LabelArchive,
    LabelCreate,
    LabelList,
    LabelRestore,
    LabelUpdate,
    LaneArchive,
    LaneCreate,
    LaneList,
    LaneRestore,
    LaneShow,
    LaneUpdate,
    ProjectArchive,
    ProjectCreate,
    ProjectList,
    ProjectRestore,
    ProjectSetStatus,
    ProjectShow,
    ProjectUpdate,
    QuestionAccept,
    QuestionAsk,
    QuestionList,
    QuestionReply,
    QuestionShow,
    QuestionWithdraw,
    RelationAdd,
    RelationList,
    RelationRemove,
    Search,
    StatusArchive,
    StatusCreate,
    StatusReorder,
    StatusRestore,
    StatusUpdate,
    SummaryShow,
    TaskAssign,
    TaskCreate,
    TaskList,
    TaskMoveLane,
    TaskNext,
    TaskRelease,
    TaskSetMetadata,
    TaskSetStatus,
    TaskShow,
    TaskTake,
    TaskUpdate,
    TokenCreate,
    TokenList,
    TokenRevoke,
    WorkspaceShow,
    WorkspaceUpdate,
}

/// The facts about one operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The kind of object, as in the command line.
    pub object: &'static str,
    /// The name, as in the command line.
    pub name: &'static str,
    /// Whether the operation changes something. It selects the HTTP method.
    pub method: Method,
    /// The path of the route. A name in braces, such as `{task}`, is a field of
    /// the request. `docs/design/api.md` says which values it accepts.
    pub path: &'static str,
    /// The level that the caller needs. The steps of the operation give the
    /// scope. `None` is for a query that each valid token can use: it returns
    /// only what the caller can see. A list with a level checks it only for the
    /// lanes that the request names.
    pub level: Option<Level>,
}

/// The HTTP method of an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// A query. Its request is in the path and the query of the path.
    Get,
    /// A command. Its request is in the path and a JSON object in the body.
    Post,
}

/// Connects a request to its operation and its reply. The request type
/// implements it.
pub trait Call: Serialize {
    /// The operation that the request asks for.
    const OPERATION: Operation;

    /// The body of the reply.
    type Response: Serialize + DeserializeOwned;
}

impl Operation {
    /// Every operation. A test of the command line fails if one is missing.
    pub const ALL: [Self; 69] = [
        Self::ActorCreate,
        Self::ActorDeactivate,
        Self::ActorList,
        Self::ActorReactivate,
        Self::ActorShow,
        Self::ActorUpdate,
        Self::ArtifactAdd,
        Self::ArtifactArchive,
        Self::ArtifactList,
        Self::ArtifactRestore,
        Self::ArtifactShow,
        Self::CommentAdd,
        Self::CommentEdit,
        Self::CommentList,
        Self::CommentReply,
        Self::EventList,
        Self::GrantGive,
        Self::GrantList,
        Self::GrantRevoke,
        Self::LabelArchive,
        Self::LabelCreate,
        Self::LabelList,
        Self::LabelRestore,
        Self::LabelUpdate,
        Self::LaneArchive,
        Self::LaneCreate,
        Self::LaneList,
        Self::LaneRestore,
        Self::LaneShow,
        Self::LaneUpdate,
        Self::ProjectArchive,
        Self::ProjectCreate,
        Self::ProjectList,
        Self::ProjectRestore,
        Self::ProjectSetStatus,
        Self::ProjectShow,
        Self::ProjectUpdate,
        Self::QuestionAccept,
        Self::QuestionAsk,
        Self::QuestionList,
        Self::QuestionReply,
        Self::QuestionShow,
        Self::QuestionWithdraw,
        Self::RelationAdd,
        Self::RelationList,
        Self::RelationRemove,
        Self::Search,
        Self::StatusArchive,
        Self::StatusCreate,
        Self::StatusReorder,
        Self::StatusRestore,
        Self::StatusUpdate,
        Self::SummaryShow,
        Self::TaskAssign,
        Self::TaskCreate,
        Self::TaskList,
        Self::TaskMoveLane,
        Self::TaskNext,
        Self::TaskRelease,
        Self::TaskSetMetadata,
        Self::TaskSetStatus,
        Self::TaskShow,
        Self::TaskTake,
        Self::TaskUpdate,
        Self::TokenCreate,
        Self::TokenList,
        Self::TokenRevoke,
        Self::WorkspaceShow,
        Self::WorkspaceUpdate,
    ];

    /// The facts about this operation.
    #[must_use]
    #[expect(
        clippy::too_many_lines,
        reason = "it is a table with one entry for each operation"
    )]
    pub const fn entry(self) -> Entry {
        match self {
            Self::ActorCreate => Entry {
                object: "actor",
                name: "create",
                method: Method::Post,
                path: "/v1/actors/create",
                level: Some(Level::Admin),
            },
            Self::ActorDeactivate => Entry {
                object: "actor",
                name: "deactivate",
                method: Method::Post,
                path: "/v1/actors/{actor}/deactivate",
                level: Some(Level::Admin),
            },
            // Each actor knows the names of the others.
            Self::ActorList => Entry {
                object: "actor",
                name: "list",
                method: Method::Get,
                path: "/v1/actors",
                level: None,
            },
            Self::ActorReactivate => Entry {
                object: "actor",
                name: "reactivate",
                method: Method::Post,
                path: "/v1/actors/{actor}/reactivate",
                level: Some(Level::Admin),
            },
            Self::ActorShow => Entry {
                object: "actor",
                name: "show",
                method: Method::Get,
                path: "/v1/actors/{actor}",
                level: None,
            },
            Self::ActorUpdate => Entry {
                object: "actor",
                name: "update",
                method: Method::Post,
                path: "/v1/actors/{actor}/update",
                level: Some(Level::Admin),
            },
            Self::ArtifactAdd => Entry {
                object: "artifact",
                name: "add",
                method: Method::Post,
                path: "/v1/artifacts/add",
                level: Some(Level::Work),
            },
            Self::ArtifactArchive => Entry {
                object: "artifact",
                name: "archive",
                method: Method::Post,
                path: "/v1/artifacts/{artifact}/archive",
                level: Some(Level::Work),
            },
            Self::ArtifactList => Entry {
                object: "artifact",
                name: "list",
                method: Method::Get,
                path: "/v1/artifacts",
                level: Some(Level::Read),
            },
            Self::ArtifactRestore => Entry {
                object: "artifact",
                name: "restore",
                method: Method::Post,
                path: "/v1/artifacts/{artifact}/restore",
                level: Some(Level::Work),
            },
            Self::ArtifactShow => Entry {
                object: "artifact",
                name: "show",
                method: Method::Get,
                path: "/v1/artifacts/{artifact}",
                level: Some(Level::Read),
            },
            Self::CommentAdd => Entry {
                object: "comment",
                name: "add",
                method: Method::Post,
                path: "/v1/comments/add",
                level: Some(Level::Comment),
            },
            // Only for the author.
            Self::CommentEdit => Entry {
                object: "comment",
                name: "edit",
                method: Method::Post,
                path: "/v1/comments/{comment}/edit",
                level: Some(Level::Comment),
            },
            Self::CommentList => Entry {
                object: "comment",
                name: "list",
                method: Method::Get,
                path: "/v1/comments",
                level: Some(Level::Read),
            },
            Self::CommentReply => Entry {
                object: "comment",
                name: "reply",
                method: Method::Post,
                path: "/v1/comments/{comment}/reply",
                level: Some(Level::Comment),
            },
            Self::EventList => Entry {
                object: "event",
                name: "list",
                method: Method::Get,
                path: "/v1/events",
                level: Some(Level::Read),
            },
            // In the scope of the grant.
            Self::GrantGive => Entry {
                object: "grant",
                name: "give",
                method: Method::Post,
                path: "/v1/grants/give",
                level: Some(Level::Admin),
            },
            // Each actor knows its own grants.
            Self::GrantList => Entry {
                object: "grant",
                name: "list",
                method: Method::Get,
                path: "/v1/grants",
                level: None,
            },
            Self::GrantRevoke => Entry {
                object: "grant",
                name: "revoke",
                method: Method::Post,
                path: "/v1/grants/{grant}/revoke",
                level: Some(Level::Admin),
            },
            Self::LabelArchive => Entry {
                object: "label",
                name: "archive",
                method: Method::Post,
                path: "/v1/labels/{label}/archive",
                level: Some(Level::Admin),
            },
            Self::LabelCreate => Entry {
                object: "label",
                name: "create",
                method: Method::Post,
                path: "/v1/labels/create",
                level: Some(Level::Admin),
            },
            Self::LabelList => Entry {
                object: "label",
                name: "list",
                method: Method::Get,
                path: "/v1/labels",
                level: Some(Level::Read),
            },
            Self::LabelRestore => Entry {
                object: "label",
                name: "restore",
                method: Method::Post,
                path: "/v1/labels/{label}/restore",
                level: Some(Level::Admin),
            },
            Self::LabelUpdate => Entry {
                object: "label",
                name: "update",
                method: Method::Post,
                path: "/v1/labels/{label}/update",
                level: Some(Level::Admin),
            },
            Self::LaneArchive => Entry {
                object: "lane",
                name: "archive",
                method: Method::Post,
                path: "/v1/lanes/{lane}/archive",
                level: Some(Level::Admin),
            },
            Self::LaneCreate => Entry {
                object: "lane",
                name: "create",
                method: Method::Post,
                path: "/v1/lanes/create",
                level: Some(Level::Admin),
            },
            Self::LaneList => Entry {
                object: "lane",
                name: "list",
                method: Method::Get,
                path: "/v1/lanes",
                level: None,
            },
            Self::LaneRestore => Entry {
                object: "lane",
                name: "restore",
                method: Method::Post,
                path: "/v1/lanes/{lane}/restore",
                level: Some(Level::Admin),
            },
            // `read` and `submit` show different parts of a lane, and neither
            // includes the other.
            Self::LaneShow => Entry {
                object: "lane",
                name: "show",
                method: Method::Get,
                path: "/v1/lanes/{lane}",
                level: None,
            },
            Self::LaneUpdate => Entry {
                object: "lane",
                name: "update",
                method: Method::Post,
                path: "/v1/lanes/{lane}/update",
                level: Some(Level::Admin),
            },
            Self::ProjectArchive => Entry {
                object: "project",
                name: "archive",
                method: Method::Post,
                path: "/v1/projects/{project}/archive",
                level: Some(Level::Work),
            },
            Self::ProjectCreate => Entry {
                object: "project",
                name: "create",
                method: Method::Post,
                path: "/v1/projects/create",
                level: Some(Level::Work),
            },
            Self::ProjectList => Entry {
                object: "project",
                name: "list",
                method: Method::Get,
                path: "/v1/projects",
                level: None,
            },
            Self::ProjectRestore => Entry {
                object: "project",
                name: "restore",
                method: Method::Post,
                path: "/v1/projects/{project}/restore",
                level: Some(Level::Work),
            },
            Self::ProjectSetStatus => Entry {
                object: "project",
                name: "set-status",
                method: Method::Post,
                path: "/v1/projects/{project}/set-status",
                level: Some(Level::Work),
            },
            Self::ProjectShow => Entry {
                object: "project",
                name: "show",
                method: Method::Get,
                path: "/v1/projects/{project}",
                level: Some(Level::Read),
            },
            Self::ProjectUpdate => Entry {
                object: "project",
                name: "update",
                method: Method::Post,
                path: "/v1/projects/{project}/update",
                level: Some(Level::Work),
            },
            // Only the asker and the asked actor. No level replaces this.
            Self::QuestionAccept => Entry {
                object: "question",
                name: "accept",
                method: Method::Post,
                path: "/v1/questions/{question}/accept",
                level: Some(Level::Comment),
            },
            Self::QuestionAsk => Entry {
                object: "question",
                name: "ask",
                method: Method::Post,
                path: "/v1/questions/ask",
                level: Some(Level::Comment),
            },
            Self::QuestionList => Entry {
                object: "question",
                name: "list",
                method: Method::Get,
                path: "/v1/questions",
                level: Some(Level::Read),
            },
            Self::QuestionReply => Entry {
                object: "question",
                name: "reply",
                method: Method::Post,
                path: "/v1/questions/{question}/reply",
                level: Some(Level::Comment),
            },
            Self::QuestionShow => Entry {
                object: "question",
                name: "show",
                method: Method::Get,
                path: "/v1/questions/{question}",
                level: Some(Level::Read),
            },
            // `admin` on the lane, if the caller is not the asker.
            Self::QuestionWithdraw => Entry {
                object: "question",
                name: "withdraw",
                method: Method::Post,
                path: "/v1/questions/{question}/withdraw",
                level: Some(Level::Comment),
            },
            // `work` on one of the two tasks, or on the blocked one.
            Self::RelationAdd => Entry {
                object: "relation",
                name: "add",
                method: Method::Post,
                path: "/v1/relations/add",
                level: Some(Level::Work),
            },
            Self::RelationList => Entry {
                object: "relation",
                name: "list",
                method: Method::Get,
                path: "/v1/relations",
                level: Some(Level::Read),
            },
            Self::RelationRemove => Entry {
                object: "relation",
                name: "remove",
                method: Method::Post,
                path: "/v1/relations/remove",
                level: Some(Level::Work),
            },
            Self::Search => Entry {
                object: "search",
                name: "",
                method: Method::Get,
                path: "/v1/search",
                level: None,
            },
            Self::StatusArchive => Entry {
                object: "status",
                name: "archive",
                method: Method::Post,
                path: "/v1/statuses/{status}/archive",
                level: Some(Level::Admin),
            },
            Self::StatusCreate => Entry {
                object: "status",
                name: "create",
                method: Method::Post,
                path: "/v1/statuses/create",
                level: Some(Level::Admin),
            },
            Self::StatusReorder => Entry {
                object: "status",
                name: "reorder",
                method: Method::Post,
                path: "/v1/statuses/reorder",
                level: Some(Level::Admin),
            },
            Self::StatusRestore => Entry {
                object: "status",
                name: "restore",
                method: Method::Post,
                path: "/v1/statuses/{status}/restore",
                level: Some(Level::Admin),
            },
            Self::StatusUpdate => Entry {
                object: "status",
                name: "update",
                method: Method::Post,
                path: "/v1/statuses/{status}/update",
                level: Some(Level::Admin),
            },
            // It shows only what the caller can read. `trasker summary` stands alone,
            // so it has no name.
            Self::SummaryShow => Entry {
                object: "summary",
                name: "",
                method: Method::Get,
                path: "/v1/summary",
                level: None,
            },
            Self::TaskAssign => Entry {
                object: "task",
                name: "assign",
                method: Method::Post,
                path: "/v1/tasks/{task}/assign",
                level: Some(Level::Work),
            },
            Self::TaskCreate => Entry {
                object: "task",
                name: "create",
                method: Method::Post,
                path: "/v1/tasks/create",
                level: Some(Level::Submit),
            },
            Self::TaskList => Entry {
                object: "task",
                name: "list",
                method: Method::Get,
                path: "/v1/tasks",
                level: Some(Level::Read),
            },
            Self::TaskMoveLane => Entry {
                object: "task",
                name: "move-lane",
                method: Method::Post,
                path: "/v1/tasks/{task}/move-lane",
                level: Some(Level::Admin),
            },
            Self::TaskNext => Entry {
                object: "task",
                name: "next",
                method: Method::Post,
                path: "/v1/tasks/next",
                level: Some(Level::Work),
            },
            Self::TaskRelease => Entry {
                object: "task",
                name: "release",
                method: Method::Post,
                path: "/v1/tasks/{task}/release",
                level: Some(Level::Work),
            },
            Self::TaskSetMetadata => Entry {
                object: "task",
                name: "set-metadata",
                method: Method::Post,
                path: "/v1/tasks/{task}/set-metadata",
                level: Some(Level::Work),
            },
            Self::TaskSetStatus => Entry {
                object: "task",
                name: "set-status",
                method: Method::Post,
                path: "/v1/tasks/{task}/set-status",
                level: Some(Level::Work),
            },
            Self::TaskShow => Entry {
                object: "task",
                name: "show",
                method: Method::Get,
                path: "/v1/tasks/{task}",
                level: Some(Level::Read),
            },
            Self::TaskTake => Entry {
                object: "task",
                name: "take",
                method: Method::Post,
                path: "/v1/tasks/{task}/take",
                level: Some(Level::Work),
            },
            Self::TaskUpdate => Entry {
                object: "task",
                name: "update",
                method: Method::Post,
                path: "/v1/tasks/{task}/update",
                level: Some(Level::Work),
            },
            Self::TokenCreate => Entry {
                object: "token",
                name: "create",
                method: Method::Post,
                path: "/v1/tokens/create",
                level: Some(Level::Admin),
            },
            // Each actor can read its own tokens.
            Self::TokenList => Entry {
                object: "token",
                name: "list",
                method: Method::Get,
                path: "/v1/tokens",
                level: None,
            },
            Self::TokenRevoke => Entry {
                object: "token",
                name: "revoke",
                method: Method::Post,
                path: "/v1/tokens/{token}/revoke",
                level: Some(Level::Admin),
            },
            // Each valid token can read the name, also without grants.
            Self::WorkspaceShow => Entry {
                object: "workspace",
                name: "show",
                method: Method::Get,
                path: "/v1/workspace",
                level: None,
            },
            Self::WorkspaceUpdate => Entry {
                object: "workspace",
                name: "update",
                method: Method::Post,
                path: "/v1/workspace/update",
                level: Some(Level::Admin),
            },
        }
    }

    /// Says if a `request_id` can make a repeat of this command safe. The tracker
    /// does not keep the secret of a token, so it could not give the first reply
    /// again. A client must never repeat such a command.
    #[must_use]
    pub const fn accepts_request_id(self) -> bool {
        match self {
            // For a second such command, `trasker` also needs a different text of its
            // errors `NotRepeatable` and `TokenOutcomeUnknown`.
            Self::TokenCreate => false,
            Self::ActorCreate
            | Self::ActorDeactivate
            | Self::ActorList
            | Self::ActorReactivate
            | Self::ActorShow
            | Self::ActorUpdate
            | Self::ArtifactAdd
            | Self::ArtifactArchive
            | Self::ArtifactList
            | Self::ArtifactRestore
            | Self::ArtifactShow
            | Self::CommentAdd
            | Self::CommentEdit
            | Self::CommentList
            | Self::CommentReply
            | Self::EventList
            | Self::GrantGive
            | Self::GrantList
            | Self::GrantRevoke
            | Self::LabelArchive
            | Self::LabelCreate
            | Self::LabelList
            | Self::LabelRestore
            | Self::LabelUpdate
            | Self::LaneArchive
            | Self::LaneCreate
            | Self::LaneList
            | Self::LaneRestore
            | Self::LaneShow
            | Self::LaneUpdate
            | Self::ProjectArchive
            | Self::ProjectCreate
            | Self::ProjectList
            | Self::ProjectRestore
            | Self::ProjectSetStatus
            | Self::ProjectShow
            | Self::ProjectUpdate
            | Self::QuestionAccept
            | Self::QuestionAsk
            | Self::QuestionList
            | Self::QuestionReply
            | Self::QuestionShow
            | Self::QuestionWithdraw
            | Self::RelationAdd
            | Self::RelationList
            | Self::RelationRemove
            | Self::Search
            | Self::StatusArchive
            | Self::StatusCreate
            | Self::StatusReorder
            | Self::StatusRestore
            | Self::StatusUpdate
            | Self::SummaryShow
            | Self::TaskAssign
            | Self::TaskCreate
            | Self::TaskList
            | Self::TaskMoveLane
            | Self::TaskNext
            | Self::TaskRelease
            | Self::TaskSetMetadata
            | Self::TaskSetStatus
            | Self::TaskShow
            | Self::TaskTake
            | Self::TaskUpdate
            | Self::TokenList
            | Self::TokenRevoke
            | Self::WorkspaceShow
            | Self::WorkspaceUpdate => true,
        }
    }
}

impl Method {
    /// The name in an HTTP request.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
        }
    }
}
