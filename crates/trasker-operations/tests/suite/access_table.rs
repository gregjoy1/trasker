//! The table "Who can read and create other objects" of `docs/design/access.md`.
//! It has one test for each row whose object exists.

use serde_json::{Value, json};
use trasker_domain::access::{Level, Scope};
use trasker_operations::Sender;
use trasker_protocol::{ErrorBody, Operation};

use crate::{
    collaboration_file::{HTML, add_file, download},
    common::{TestWorkspace, all_events},
    send::send,
};

const LEVELS: [(&str, Level); 5] = [
    ("submit", Level::Submit),
    ("read", Level::Read),
    ("comment", Level::Comment),
    ("work", Level::Work),
    ("admin", Level::Admin),
];

/// The actors of a test. The first one has no grants. Then come five with one
/// level each on the lanes or on the project of the test, from `submit` to
/// `admin`, and five with the same levels on the workspace.
///
/// A text such as `. xoooo xoooo` has what each of them gets, in this order:
///
/// | Sign | Meaning |
/// | --- | --- |
/// | `o` | The object, or the effect of the command |
/// | `x` | `access_denied`: the actor knows the object |
/// | `.` | `not_found`, or a list without the object |
struct Readers {
    workspace: TestWorkspace,
    actors: Vec<(String, Sender)>,
}

impl Readers {
    /// The actors with a level on a lane have it on these lanes.
    fn with_access_to(lanes: &[&str]) -> Self {
        Self::with_scopes("lane", |workspace| {
            lanes
                .iter()
                .map(|lane| workspace.lane_scope(lane))
                .collect()
        })
    }

    /// The same for the project `Launch`.
    fn with_access_to_project() -> Self {
        Self::with_scopes("project", |workspace| {
            vec![workspace.project_scope("Launch")]
        })
    }

    /// Makes `ENG` and `OPS`, each with a task and a label, and the projects
    /// `Launch` and `Other`. The actors `<kind>-<level>` have the level in each of
    /// the scopes.
    fn with_scopes(kind: &str, scopes: impl Fn(&TestWorkspace) -> Vec<Scope>) -> Self {
        let workspace = TestWorkspace::new();
        let mut actors = Vec::new();
        let mut add = |handle: String, grants: &[(Level, Scope)]| {
            let (id, sender) = workspace.add_actor(&handle, "agent", &json!({}));

            for (level, scope) in grants {
                workspace.give(id, *level, *scope);
            }

            actors.push((handle, sender));
        };

        for lane in ["ENG", "OPS"] {
            workspace.add_lane(lane);
        }

        for name in ["Launch", "Other"] {
            let request = json!({"name": name});

            send(
                &workspace,
                &workspace.human(),
                Operation::ProjectCreate,
                &request,
            )
            .unwrap();
        }

        let scopes = scopes(&workspace);

        add("none".to_owned(), &[]);

        for (name, level) in LEVELS {
            let grants: Vec<_> = scopes.iter().map(|scope| (level, *scope)).collect();

            add(format!("{kind}-{name}"), &grants);
        }

        for (name, level) in LEVELS {
            add(format!("all-{name}"), &[(level, Scope::Workspace)]);
        }

        let readers = Self { workspace, actors };

        for lane in ["ENG", "OPS"] {
            readers.human(
                Operation::TaskCreate,
                &json!({"lane": lane, "title": "One"}),
            );
            readers.human(
                Operation::LabelCreate,
                &json!({"lane": lane, "name": format!("of {lane}")}),
            );
        }

        readers
    }

    /// Runs an operation as the workspace admin `greg`, which must succeed.
    fn human(&self, operation: Operation, request: &Value) -> Value {
        send(&self.workspace, &self.workspace.human(), operation, request).unwrap()
    }

    fn id(&self, operation: Operation, request: &Value) -> Value {
        self.human(operation, request)["id"].clone()
    }

    /// Runs an operation as one of the actors.
    fn actor(
        &self,
        handle: &str,
        operation: Operation,
        request: &Value,
    ) -> Result<Value, ErrorBody> {
        let mut actors = self.actors.iter();
        let (_, sender) = actors.find(|(name, _)| name == handle).unwrap();

        send(&self.workspace, sender, operation, request)
    }

    /// The task that a command changes. Each actor gets a new one, so that the
    /// change of one actor does not stop the next.
    fn new_task(&self) -> Value {
        self.human(
            Operation::TaskCreate,
            &json!({"lane": "ENG", "title": "New"}),
        )
    }

    fn signs(&self, sign: impl Fn(&str, &Sender) -> char) -> String {
        let mut signs: String = self
            .actors
            .iter()
            .map(|(handle, sender)| sign(handle, sender))
            .collect();

        // The groups of the actors.
        signs.insert(6, ' ');
        signs.insert(1, ' ');

        signs
    }

    /// Sends the request that `request` makes for the handle of each actor. A
    /// refused command must save nothing.
    fn assert_each(&self, operation: Operation, expected: &str, request: impl Fn(&str) -> Value) {
        let found = self.signs(|handle, sender| {
            let request = request(handle);
            let events = all_events(&self.workspace).len();
            let result = send(&self.workspace, sender, operation, &request);

            if result.is_err() {
                assert_eq!(all_events(&self.workspace).len(), events);
            }

            sign(result.map(|_| true))
        });

        assert_eq!(found, expected, "{operation:?}");
    }

    /// Says which actors find an object in a list. `id` gives it for the handle
    /// of the actor.
    fn assert_lists(
        &self,
        operation: Operation,
        request: &Value,
        expected: &str,
        id: impl Fn(&str) -> Value,
    ) {
        let found = self.signs(|handle, sender| {
            let id = id(handle);
            let page = send(&self.workspace, sender, operation, request);

            assert!(id.is_string());
            sign(page.map(|page| {
                assert_eq!(page["next_cursor"], Value::Null, "all rows are on one page");

                page["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    // An event has an identifier of its own.
                    .any(|item| *item.pointer("/subject/id").unwrap_or(&item["id"]) == id)
            }))
        });

        assert_eq!(found, expected, "{operation:?} {request}");
    }

    /// The same for the events of an object: in the list of all events of its
    /// type, and as the `subject` of the filter.
    fn assert_events(&self, object: &str, expected: &str, id: impl Fn(&str) -> Value) {
        let request = json!({"type": object, "limit": 200});

        self.assert_lists(Operation::EventList, &request, expected, &id);
        self.assert_each(
            Operation::EventList,
            expected,
            |handle| json!({"subject": id(handle), "type": object}),
        );
    }

    /// Says which actors see a value in the reply for one object.
    fn assert_shows(&self, operation: Operation, request: &Value, value: &str, expected: &str) {
        let found = self.signs(|_, sender| {
            let shown = send(&self.workspace, sender, operation, request);

            sign(shown.map(|shown| !shown[value].is_null()))
        });

        assert_eq!(found, expected, "{operation:?} {value}");
    }
}

fn sign(result: Result<bool, ErrorBody>) -> char {
    match result {
        Ok(true) => 'o',
        Ok(false) => '.',
        Err(error) => match error.code.as_str() {
            "access_denied" => 'x',
            "not_found" => '.',
            _ => unreachable!("{error:?}"),
        },
    }
}

#[test]
fn each_actor_reads_the_names_of_an_actor_and_only_a_workspace_admin_changes_them() {
    let readers = Readers::with_access_to(&["ENG"]);
    let greg = json!({"actor": "greg"});
    let id = readers.id(Operation::ActorShow, &greg);
    let all = json!({"limit": 200});

    for name in ["handle", "display_name", "kind"] {
        readers.assert_shows(Operation::ActorShow, &greg, name, "o ooooo ooooo");
    }

    readers.assert_lists(Operation::ActorList, &all, "o ooooo ooooo", |_| id.clone());

    readers.assert_each(
        Operation::ActorCreate,
        "x xxxxx xxxxo",
        |_| json!({"handle": "anna", "kind": "human"}),
    );
    readers.assert_each(
        Operation::ActorUpdate,
        "x xxxxx xxxxo",
        |_| json!({"actor": "greg", "display_name": "Gregory"}),
    );
}

#[test]
fn only_the_actor_and_the_workspace_admins_read_its_other_data_and_its_events() {
    let readers = Readers::with_access_to(&["ENG"]);
    let greg = json!({"actor": "greg"});
    let id = readers.id(Operation::ActorShow, &greg);
    let own = |handle: &str| readers.id(Operation::ActorShow, &json!({"actor": handle}));

    for value in ["origin", "state"] {
        readers.assert_shows(Operation::ActorShow, &greg, value, ". ..... ....o");
    }

    readers.assert_events("actor", ". ..... ....o", |_| id.clone());
    readers.assert_events("actor", "o ooooo ooooo", own);
    // Each actor knows the handle.
    readers.assert_each(
        Operation::EventList,
        "x xxxxx xxxxo",
        |_| json!({"subject": "greg"}),
    );

    for operation in [Operation::ActorDeactivate, Operation::ActorReactivate] {
        readers.assert_each(operation, "x xxxxx xxxxo", |_| json!({"actor": "agent"}));
    }
}

#[test]
fn each_actor_reads_the_workspace_and_its_labels_and_only_its_admin_changes_them() {
    let readers = Readers::with_access_to(&["ENG"]);
    let workspace = readers.id(Operation::WorkspaceShow, &json!({}));
    let label = readers.id(Operation::LabelCreate, &json!({"name": "of all"}));

    readers.assert_shows(
        Operation::WorkspaceShow,
        &json!({}),
        "name",
        "o ooooo ooooo",
    );
    readers.assert_events("workspace", "o ooooo ooooo", |_| workspace.clone());
    readers.assert_lists(Operation::LabelList, &json!({}), "o ooooo ooooo", |_| {
        label.clone()
    });
    readers.assert_events("label", "o ooooo ooooo", |_| label.clone());

    for (operation, request) in [
        (Operation::WorkspaceUpdate, json!({"name": "work"})),
        (Operation::LabelCreate, json!({"name": "new"})),
        (
            Operation::LabelUpdate,
            json!({"label": label, "name": "changed"}),
        ),
        (Operation::LabelArchive, json!({"label": label})),
        (Operation::LabelRestore, json!({"label": label})),
    ] {
        readers.assert_each(operation, "x xxxxx xxxxo", |_| request.clone());
    }
}

#[test]
fn a_lane_with_its_statuses_and_labels_needs_read_and_a_change_needs_admin() {
    let readers = Readers::with_access_to(&["ENG"]);
    let eng = json!({"lane": "ENG"});
    let lane = readers.human(
        Operation::LaneUpdate,
        &json!({"lane": "ENG", "description": "Code"}),
    );
    let status = &lane["statuses"][0]["id"];
    let labels = readers.human(Operation::LabelList, &json!({"name": "of ENG"}));
    let label = &labels["items"][0]["id"];

    for part in ["name", "key", "statuses"] {
        readers.assert_shows(Operation::LaneShow, &eng, part, ". ooooo ooooo");
    }

    for value in ["description", "default_status", "archived"] {
        readers.assert_shows(Operation::LaneShow, &eng, value, ". .oooo .oooo");
    }

    readers.assert_lists(Operation::LaneList, &json!({}), ". ooooo ooooo", |_| {
        lane["id"].clone()
    });
    readers.assert_events("lane", ". .oooo .oooo", |_| lane["id"].clone());
    readers.assert_events("status", ". .oooo .oooo", |_| status.clone());
    readers.assert_lists(Operation::LabelList, &json!({}), ". .oooo .oooo", |_| {
        label.clone()
    });
    readers.assert_events("label", ". .oooo .oooo", |_| label.clone());

    // Its key in a filter needs `read`, and `submit` shows the key.
    for operation in [Operation::EventList, Operation::LabelList] {
        readers.assert_each(operation, ". xoooo xoooo", |_| eng.clone());
    }

    for (operation, request) in [
        (Operation::LaneUpdate, json!({"lane": "ENG", "name": "New"})),
        (
            Operation::StatusUpdate,
            json!({"status": status, "name": "New"}),
        ),
        (Operation::StatusArchive, json!({"status": status})),
        (Operation::StatusRestore, json!({"status": status})),
    ] {
        readers.assert_each(operation, ". xxxxo xxxxo", |_| request.clone());
    }

    readers.assert_each(
        Operation::StatusCreate,
        ". xxxxo xxxxo",
        |handle| json!({"lane": "ENG", "name": handle, "type": "active"}),
    );
    readers.assert_each(
        Operation::LabelCreate,
        ". xxxxo xxxxo",
        |handle| json!({"lane": "ENG", "name": handle}),
    );

    // `submit` does not show the labels.
    for operation in [
        Operation::LabelUpdate,
        Operation::LabelArchive,
        Operation::LabelRestore,
    ] {
        readers.assert_each(operation, ". .xxxo .xxxo", |_| json!({"label": label}));
    }

    let lane = readers.human(Operation::LaneShow, &eng);
    let order: Vec<_> = lane["statuses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|status| status["id"].clone())
        .collect();

    readers.assert_each(
        Operation::StatusReorder,
        ". xxxxo xxxxo",
        |_| json!({"lane": "ENG", "statuses": order}),
    );

    // An archive needs a lane without open tasks.
    readers.human(Operation::TaskMoveLane, &{
        let task = readers.human(Operation::TaskShow, &json!({"task": "ENG-1"}));

        json!({"task": "ENG-1", "version": task["version"], "lane": "OPS"})
    });

    for operation in [Operation::LaneArchive, Operation::LaneRestore] {
        readers.assert_each(operation, ". xxxxo xxxxo", |_| eng.clone());
    }

    readers.assert_each(
        Operation::LaneCreate,
        "x xxxxx xxxxo",
        |_| json!({"key": "NEW", "name": "New"}),
    );
}

#[test]
fn a_project_needs_read_a_change_needs_work_and_no_lane_gives_access() {
    let id = |readers: &Readers, name: &str| {
        let page = readers.human(Operation::ProjectList, &json!({"name": name}));

        page["items"][0]["id"].clone()
    };

    for (readers, read, change) in [
        (
            Readers::with_access_to_project(),
            ". .oooo .oooo",
            ". .xxoo .xxoo",
        ),
        (
            Readers::with_access_to(&["ENG", "OPS"]),
            ". ..... .oooo",
            ". ..... .xxoo",
        ),
    ] {
        let launch = id(&readers, "Launch");
        let other = id(&readers, "Other");

        for (project, name, read) in [
            (&launch, "Launch", read),
            (&other, "Other", ". ..... .oooo"),
        ] {
            readers.assert_each(
                Operation::ProjectShow,
                read,
                |_| json!({"project": project}),
            );
            readers.assert_lists(Operation::ProjectList, &json!({}), read, |_| {
                project.clone()
            });
            readers.assert_events("project", read, |_| project.clone());

            readers.assert_lists(Operation::Search, &json!({"text": name}), read, |_| {
                project.clone()
            });
        }

        for (operation, values) in [
            (Operation::ProjectUpdate, json!({"description": "New"})),
            (Operation::ProjectSetStatus, json!({"status": "active"})),
            (Operation::ProjectArchive, json!({})),
            (Operation::ProjectRestore, json!({})),
        ] {
            let mut request = values;

            request["project"] = launch.clone();
            readers.assert_each(operation, change, |_| request.clone());
        }

        readers.assert_each(
            Operation::ProjectCreate,
            "x xxxxx xxxoo",
            |handle| json!({"name": handle}),
        );
    }
}

/// The project is not a way around the lanes of its tasks.
#[test]
fn a_grant_on_a_project_gives_no_access_to_a_lane_or_a_task() {
    let readers = Readers::with_access_to_project();
    let task = readers.id(Operation::TaskShow, &json!({"task": "ENG-1"}));

    // All that follows is about a task of the project.
    put_in_launch(&readers);

    let lane = readers.id(Operation::LaneShow, &json!({"lane": "ENG"}));

    readers.assert_each(
        Operation::TaskShow,
        ". ..... .oooo",
        |_| json!({"task": "ENG-1"}),
    );
    readers.assert_lists(Operation::TaskList, &json!({}), ". ..... .oooo", |_| {
        task.clone()
    });
    readers.assert_events("task", ". ..... .oooo", |_| task.clone());
    readers.assert_lists(Operation::LaneList, &json!({}), ". ..... ooooo", |_| {
        lane.clone()
    });
    readers.assert_each(
        Operation::TaskCreate,
        ". ..... oxxoo",
        |_| json!({"lane": "ENG", "title": "New"}),
    );
}

/// Puts `ENG-1` in the project `Launch`.
fn put_in_launch(readers: &Readers) {
    let task = readers.human(Operation::TaskShow, &json!({"task": "ENG-1"}));

    readers.human(
        Operation::TaskUpdate,
        &with_version(&task, &json!({"project": "Launch"})),
    );
}

/// The scopes of the lanes and the projects with these names.
fn scopes(workspace: &TestWorkspace, lanes: &[&str], projects: &[&str]) -> Vec<Scope> {
    let lanes = lanes.iter().map(|lane| workspace.lane_scope(lane));
    let projects = projects.iter().map(|name| workspace.project_scope(name));

    lanes.chain(projects).collect()
}

#[test]
fn the_project_of_a_task_needs_read_on_the_project_and_on_the_lane() {
    for (lanes, projects, expected) in [
        (&["ENG"][..], &[][..], ". ..... .oooo"),
        (&[], &["Launch"], ". ..... .oooo"),
        (&["ENG"], &["Launch"], ". .oooo .oooo"),
    ] {
        let readers = Readers::with_scopes("own", |workspace| scopes(workspace, lanes, projects));
        let task = json!({"task": "ENG-1"});
        let id = readers.id(Operation::TaskShow, &task);
        let changes = json!({"type": "task.project_changed"});

        put_in_launch(&readers);
        readers.assert_shows(Operation::TaskShow, &task, "project", expected);
        readers.assert_lists(Operation::EventList, &changes, expected, |_| id.clone());
    }
}

#[test]
fn a_task_comes_into_a_project_only_with_work_on_both() {
    for (lanes, projects, expected) in [
        (&["ENG"][..], &[][..], ". .xx.. .xxoo"),
        (&[], &["Launch"], ". ..... .xxoo"),
        (&["ENG"], &["Launch"], ". .xxoo .xxoo"),
    ] {
        let readers = Readers::with_scopes("own", |workspace| scopes(workspace, lanes, projects));

        readers.assert_each(
            Operation::TaskCreate,
            expected,
            |_| json!({"lane": "ENG", "title": "New", "project": "Launch"}),
        );
        readers.assert_each(Operation::TaskUpdate, expected, |_| {
            with_version(&readers.new_task(), &json!({"project": "Launch"}))
        });
    }
}

/// No command names a mention. Each writer of a text can cause one, also without
/// the right to see it.
#[test]
fn a_mention_and_its_events_need_read_on_the_lanes_of_both_tasks() {
    for (lanes, expected) in [
        (&["ENG"][..], ". ..... .oooo"),
        (&["OPS"], ". ..... .oooo"),
        (&["ENG", "OPS"], ". .oooo .oooo"),
    ] {
        let readers = Readers::with_access_to(lanes);

        for (text, expected) in [("Text", ". ..... ....."), ("See #OPS-1", expected)] {
            readers.assert_each(Operation::TaskUpdate, writers_of_eng(lanes), |_| {
                let task = readers.human(Operation::TaskShow, &json!({"task": "ENG-1"}));

                json!({"task": "ENG-1", "version": task["version"], "description": text})
            });

            for (task, name) in [("ENG-1", "mentions"), ("OPS-1", "mentioned_by")] {
                assert_eq!(links(&readers, task, name), expected, "{lanes:?} {task}");
            }
        }

        let event = readers.human(Operation::EventList, &json!({"type": "relation"}));
        let relation = &event["items"][0]["subject"]["id"];

        readers.assert_events("relation", expected, |_| relation.clone());
    }
}

/// Who can change a task of `ENG`, if these are the lanes of the actors.
fn writers_of_eng(lanes: &[&str]) -> &'static str {
    if lanes.contains(&"ENG") {
        ". .xxoo .xxoo"
    } else {
        ". ..... .xxoo"
    }
}

/// Says which actors see a link in the list of the direct links of a task.
fn links(readers: &Readers, task: &str, name: &str) -> String {
    readers.signs(|_, sender| {
        let request = json!({"task": task});
        let page = send(
            &readers.workspace,
            sender,
            Operation::RelationList,
            &request,
        );

        sign(page.map(|page| {
            let links = page["items"].as_array().unwrap();

            links.iter().any(|link| link["type"] == name)
        }))
    })
}

/// The other relations are in the list of a readable task, also if the other
/// task is hidden. Their events name both tasks.
#[test]
fn a_relation_needs_read_on_one_task_and_its_events_on_both() {
    for (lanes, listed, with_events) in [
        (&["ENG"][..], ". .oooo .oooo", ". ..... .oooo"),
        (&["ENG", "OPS"], ". .oooo .oooo", ". .oooo .oooo"),
    ] {
        let readers = Readers::with_access_to(lanes);
        let relation = json!({"task": "ENG-1", "type": "relates_to", "other": "OPS-1"});

        readers.human(Operation::RelationAdd, &relation);
        assert_eq!(links(&readers, "ENG-1", "relates_to"), listed);

        let event = readers.human(Operation::EventList, &json!({"type": "relation"}));
        let relation = &event["items"][0]["subject"]["id"];

        readers.assert_events("relation", with_events, |_| relation.clone());
    }

    let readers = Readers::with_access_to(&["ENG", "OPS"]);
    let relation = json!({"task": "ENG-1", "type": "relates_to", "other": "OPS-1"});

    for operation in [Operation::RelationAdd, Operation::RelationRemove] {
        readers.assert_each(operation, ". .xxoo .xxoo", |_| relation.clone());
    }
}

/// `ENG-1` in the project `Launch`, for the actors of its lane and for those of the
/// project. The second value says which of the two groups can read the task.
fn readers_of_lane_and_project() -> [(Readers, bool); 2] {
    let readers = [
        (Readers::with_access_to(&["ENG"]), true),
        (Readers::with_access_to_project(), false),
    ];

    for (readers, _) in &readers {
        put_in_launch(readers);
    }

    readers
}

/// The signs if only the actors with a level on the workspace have access.
fn only_workspace(signs: &str) -> String {
    let (_, of_workspace) = signs.rsplit_once(' ').unwrap();

    format!(". ..... {of_workspace}")
}

/// A comment and its events belong to the lane of the task, and not to its project.
#[test]
fn a_comment_needs_read_and_a_new_one_needs_comment() {
    for (readers, reads_lane) in readers_of_lane_and_project() {
        let signs = |signs: &str| {
            if reads_lane {
                signs.to_owned()
            } else {
                only_workspace(signs)
            }
        };
        let read = &signs(". .oooo .oooo");
        let write = &signs(". .xooo .xooo");
        let new = json!({"task": "ENG-1", "body": "Text"});
        let id = readers.id(Operation::CommentAdd, &new);
        let of_task = json!({"task": "ENG-1", "limit": 200});

        readers.assert_each(Operation::CommentList, read, |_| of_task.clone());
        readers.assert_lists(Operation::CommentList, &of_task, read, |_| id.clone());
        readers.assert_lists(Operation::Search, &json!({"text": "text"}), read, |_| {
            id.clone()
        });
        readers.assert_events("comment", read, |_| id.clone());
        readers.assert_each(Operation::CommentAdd, write, |_| new.clone());
        readers.assert_each(
            Operation::CommentReply,
            write,
            |_| json!({"comment": id, "body": "Text"}),
        );
        // Only the author can edit, so each actor that can write has its own.
        readers.assert_each(Operation::CommentEdit, write, |handle| {
            let own = readers.actor(handle, Operation::CommentAdd, &new);
            let comment = own.map_or_else(|_| id.clone(), |own| own["id"].clone());

            json!({"comment": comment, "body": "Changed"})
        });
    }
}

/// A question has the access of a comment. Its events are a group of their own.
#[test]
fn a_question_needs_read_and_a_new_one_needs_comment() {
    for (readers, reads_lane) in readers_of_lane_and_project() {
        let signs = |signs: &str| {
            if reads_lane {
                signs.to_owned()
            } else {
                only_workspace(signs)
            }
        };
        let read = &signs(". .oooo .oooo");
        let write = &signs(". .xooo .xooo");
        let new = json!({"task": "ENG-1", "asked_actor": "greg", "body": "Why?"});
        let asked = readers.actor("all-admin", Operation::QuestionAsk, &new);
        let id = &asked.unwrap()["id"];

        readers.assert_each(Operation::QuestionShow, read, |_| json!({"question": id}));
        // Only the two sides have it in the list.
        readers.assert_lists(Operation::QuestionList, &json!({}), ". ..... ....o", |_| {
            id.clone()
        });
        readers.assert_each(Operation::QuestionList, read, |_| json!({"task": "ENG-1"}));
        readers.assert_lists(Operation::Search, &json!({"text": "why"}), read, |_| {
            id.clone()
        });
        readers.assert_events("question", read, |_| id.clone());
        readers.assert_each(Operation::QuestionAsk, write, |_| new.clone());
        readers.assert_each(Operation::QuestionAsk, &signs(". .xxoo .xxoo"), |_| {
            let mut with_artifact = new.clone();

            with_artifact["artifacts"] =
                json!([{"title": "Report", "uri": "https://example.com", "usage": "input"}]);

            with_artifact
        });
        readers.assert_each(
            Operation::QuestionReply,
            write,
            |_| json!({"question": id, "body": "Text"}),
        );

        // Only the two sides can accept, so ask each actor that can reply.
        readers.assert_each(Operation::QuestionAccept, write, |handle| {
            let new = json!({"task": "ENG-1", "asked_actor": handle, "body": "Why?"});
            let human = readers.workspace.human();
            let asked = send(&readers.workspace, &human, Operation::QuestionAsk, &new);
            let Ok(question) = asked else {
                return json!({"question": id, "reply": id});
            };
            let reply = json!({"question": question["id"], "body": "Text"});
            let replied = readers.human(Operation::QuestionReply, &reply);

            json!({"question": question["id"], "reply": replied["replies"][0]["id"]})
        });

        // `greg` asks, and only an admin withdraws the question of a different actor.
        let new = json!({"task": "ENG-1", "asked_actor": "all-admin", "body": "Why?"});

        readers.assert_each(
            Operation::QuestionWithdraw,
            &signs(". .xxxo .xxxo"),
            |_| json!({"question": readers.id(Operation::QuestionAsk, &new)}),
        );
    }
}

/// An artifact and its events belong to the lane of the task or to the project.
#[test]
fn an_artifact_needs_read_and_a_change_needs_work_on_its_lane_or_project() {
    const NONE: &str = ". ..... .oooo";
    const NO_CHANGE: &str = ". ..... .xxoo";
    const READ: &str = ". .oooo .oooo";
    const CHANGE: &str = ". .xxoo .xxoo";

    for (readers, of_lane, of_project) in [
        (
            Readers::with_access_to(&["ENG"]),
            (READ, CHANGE),
            (NONE, NO_CHANGE),
        ),
        (
            Readers::with_access_to_project(),
            (NONE, NO_CHANGE),
            (READ, CHANGE),
        ),
    ] {
        let comment = readers.id(
            Operation::CommentAdd,
            &json!({"task": "ENG-1", "body": "Text"}),
        );

        for (parent, (read, change)) in [
            (json!({"task": "ENG-1"}), of_lane),
            (json!({"comment": comment}), of_lane),
            (json!({"project": "Launch"}), of_project),
        ] {
            let mut new = parent.clone();

            new["title"] = "Report".into();
            new["uri"] = "https://example.com".into();
            new["usage"] = "output".into();

            let id = readers.id(Operation::ArtifactAdd, &new);
            let artifact = json!({"artifact": id});

            readers.assert_each(Operation::ArtifactShow, read, |_| artifact.clone());
            readers.assert_lists(Operation::ArtifactList, &parent, read, |_| id.clone());
            readers.assert_lists(Operation::Search, &json!({"text": "report"}), read, |_| {
                id.clone()
            });
            readers.assert_events("artifact", read, |_| id.clone());

            for (operation, request) in [
                (Operation::ArtifactAdd, &new),
                (Operation::ArtifactArchive, &artifact),
                (Operation::ArtifactRestore, &artifact),
            ] {
                readers.assert_each(operation, change, |_| request.clone());
            }
        }
    }
}

#[test]
fn a_file_needs_read_on_the_lane_or_the_project_of_its_artifact() {
    const NONE: &str = ". ..... .oooo";
    const READ: &str = ". .oooo .oooo";

    for (readers, of_lane, of_project) in [
        (Readers::with_access_to(&["ENG"]), READ, NONE),
        (Readers::with_access_to_project(), NONE, READ),
    ] {
        let workspace = &readers.workspace;
        let comment = readers.id(
            Operation::CommentAdd,
            &json!({"task": "ENG-1", "body": "Text"}),
        );

        workspace.give_agent(Level::Work, Scope::Workspace);

        for (parent, expected) in [
            (json!({"task": "ENG-1"}), of_lane),
            (json!({"comment": comment}), of_lane),
            (json!({"project": "Launch"}), of_project),
        ] {
            let artifact = add_file(workspace, &parent);
            let found = readers.signs(|_, sender| {
                sign(download(workspace, sender, artifact).map(|contents| contents == HTML))
            });

            assert_eq!(found, expected, "{parent}");
        }
    }
}

#[test]
fn a_task_and_its_events_need_read_and_a_change_needs_its_level() {
    // The actors need `submit` in the lane to which they move a task.
    let readers = Readers::with_access_to(&["ENG", "OPS"]);
    let id = readers.id(Operation::TaskShow, &json!({"task": "ENG-1"}));

    for operation in [Operation::TaskShow, Operation::RelationList] {
        readers.assert_each(operation, ". .oooo .oooo", |_| json!({"task": "ENG-1"}));
    }

    readers.assert_lists(Operation::TaskList, &json!({}), ". .oooo .oooo", |_| {
        id.clone()
    });
    readers.assert_events("task", ". .oooo .oooo", |_| id.clone());
    readers.assert_each(
        Operation::TaskCreate,
        ". oxxoo oxxoo",
        |_| json!({"lane": "ENG", "title": "New"}),
    );

    for (operation, values) in [
        (Operation::TaskUpdate, json!({"title": "Changed"})),
        (Operation::TaskSetStatus, json!({"status_type": "active"})),
        (
            Operation::TaskSetMetadata,
            json!({"metadata": {"ci.run": 1}}),
        ),
    ] {
        readers.assert_each(operation, ". .xxoo .xxoo", |_| {
            with_version(&readers.new_task(), &values)
        });
    }

    // These name the holder, and not the version.
    for (operation, values) in [
        (Operation::TaskTake, json!({})),
        (
            Operation::TaskAssign,
            json!({"assignee": "greg", "expected_assignee": null}),
        ),
        (Operation::TaskRelease, json!({"expected_assignee": null})),
    ] {
        readers.assert_each(operation, ". .xxoo .xxoo", |_| {
            let mut request = values.clone();

            request["task"] = readers.new_task()["key"].clone();

            request
        });
    }

    readers.assert_each(Operation::TaskMoveLane, ". .xxxo .xxxo", |_| {
        with_version(&readers.new_task(), &json!({"lane": "OPS"}))
    });
}

/// Adds the task and its version to the values of a request.
fn with_version(task: &Value, values: &Value) -> Value {
    let mut request = values.clone();

    request["task"] = task["key"].clone();
    request["version"] = task["version"].clone();

    request
}

#[test]
fn the_actor_of_a_grant_and_the_admins_of_its_scope_read_it_and_the_admins_give_it() {
    let readers = Readers::with_access_to(&["ENG"]);
    let all = json!({"limit": 200});
    let on = |lane: Option<&str>| json!({"actor": "agent", "level": "read", "lane": lane, "whole_workspace": lane.is_none()});
    let own = |handle: &str| {
        let grants = readers.human(Operation::GrantList, &all);
        let mut grants = grants["items"].as_array().unwrap().iter();
        let own = grants.find(|grant| grant["actor"]["handle"] == handle);

        own.unwrap()["id"].clone()
    };

    // The first actor has none.
    readers.human(
        Operation::GrantGive,
        &json!({"actor": "none", "level": "read", "lane": "OPS"}),
    );
    readers.assert_lists(Operation::GrantList, &all, "o ooooo ooooo", own);
    readers.assert_events("grant", "o ooooo ooooo", own);

    for (lane, read, give, revoke) in [
        (
            Some("ENG"),
            ". ....o ....o",
            ". xxxxo xxxxo",
            ". ....o ....o",
        ),
        (None, ". ..... ....o", "x xxxxx xxxxo", ". ..... ....o"),
    ] {
        let grant = readers.id(Operation::GrantGive, &on(lane));

        readers.assert_lists(Operation::GrantList, &all, read, |_| grant.clone());
        readers.assert_events("grant", read, |_| grant.clone());
        readers.assert_each(Operation::GrantGive, give, |_| on(lane));
        readers.assert_each(Operation::GrantRevoke, revoke, |_| json!({"grant": grant}));
    }
}

#[test]
fn an_admin_of_a_project_gives_reads_and_revokes_its_grants() {
    let readers = Readers::with_access_to_project();
    let all = json!({"limit": 200});
    let own = |handle: &str| {
        let grants = readers.human(Operation::GrantList, &all);
        let mut grants = grants["items"].as_array().unwrap().iter();
        // The first actor has none, so it looks for the grant of a different one.
        let handle = handle.replace("none", "project-submit");
        let own = grants.find(|grant| grant["actor"]["handle"] == handle);

        own.unwrap()["id"].clone()
    };

    readers.assert_lists(Operation::GrantList, &all, ". ooooo ooooo", own);

    for (project, read, give) in [
        ("Launch", ". ....o ....o", ". .xxxo .xxxo"),
        ("Other", ". ..... ....o", ". ..... .xxxo"),
    ] {
        let request = json!({"actor": "agent", "level": "read", "project": project});
        let grant = readers.id(Operation::GrantGive, &request);

        readers.assert_lists(Operation::GrantList, &all, read, |_| grant.clone());
        readers.assert_events("grant", read, |_| grant.clone());
        readers.assert_each(Operation::GrantGive, give, |_| request.clone());
        readers.assert_each(Operation::GrantRevoke, read, |_| json!({"grant": grant}));
    }
}

#[test]
fn the_actor_of_a_token_and_the_workspace_admins_read_it_and_the_admins_make_it() {
    let readers = Readers::with_access_to(&["ENG"]);
    let all = json!({"limit": 200});
    let new = |handle: &str| {
        let created = readers.human(Operation::TokenCreate, &json!({"actor": handle}));

        created["id"].clone()
    };
    let of_greg = new("greg");

    readers.assert_lists(Operation::TokenList, &all, ". ..... ....o", |_| {
        of_greg.clone()
    });
    readers.assert_events("token", ". ..... ....o", |_| of_greg.clone());
    readers.assert_events("token", "o ooooo ooooo", new);

    readers.assert_each(
        Operation::TokenCreate,
        "x xxxxx xxxxo",
        |_| json!({"actor": "agent"}),
    );
    readers.assert_each(
        Operation::TokenRevoke,
        ". ..... ....o",
        |_| json!({"token": of_greg}),
    );
    // An actor sees its own token, but cannot stop it.
    readers.assert_each(
        Operation::TokenRevoke,
        "x xxxxx xxxxo",
        |handle| json!({"token": new(handle)}),
    );
}
