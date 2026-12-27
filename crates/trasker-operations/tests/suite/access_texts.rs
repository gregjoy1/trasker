//! Who sees the text and the identifier of a comment, a question, an artifact or
//! a project: in each reply, in each event, after a move and after a revoke.

use std::collections::{BTreeMap, BTreeSet};

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use trasker_domain::access::{Level, Scope};
use trasker_operations::Sender;
use trasker_protocol::Operation;

use crate::{
    access_hidden::{everything, human, id, new_artifact},
    collaboration_file::{download, upload},
    common::TestWorkspace,
    send::send,
};

/// The types of the objects that belong to a task.
const ON_TASK: [&str; 3] = ["comment", "question", "artifact"];

/// A lane and a project with an object of each type. Each object has one word that
/// no other object has. The word starts with `prefix`.
struct Objects {
    prefix: &'static str,
    lane: &'static str,
    project: &'static str,
    /// The word of each object, by its identifier.
    words: BTreeMap<String, String>,
    /// The identifiers, by the last part of the word.
    ids: BTreeMap<&'static str, String>,
}

impl Objects {
    /// The first task of the lane.
    fn task(&self) -> String {
        format!("{}-1", self.lane)
    }

    fn word(&self, name: &str) -> String {
        format!("{}{name}", self.prefix)
    }

    fn add(
        &mut self,
        workspace: &TestWorkspace,
        sender: &Sender,
        name: &'static str,
        operation: Operation,
        request: &Value,
    ) -> Value {
        let created = send(workspace, sender, operation, request).unwrap();

        self.remember(name, id(&created));

        created
    }

    fn remember(&mut self, name: &'static str, id: String) {
        self.words.insert(id.clone(), self.word(name));
        self.ids.insert(name, id);
    }

    /// The agent must have `work`, because a part of the objects is from it.
    fn add_all(
        workspace: &TestWorkspace,
        prefix: &'static str,
        lane: &'static str,
        project: &'static str,
    ) -> Self {
        let mut objects = Self {
            prefix,
            lane,
            project,
            words: BTreeMap::new(),
            ids: BTreeMap::new(),
        };
        let word = |name: &str| format!("{prefix}{name}");
        let text = |name: &str| format!("The {prefix}{name} for @agent");
        let [greg, agent] = [workspace.human(), workspace.agent()];
        let mut add = |sender: &Sender, name, operation, request| {
            id(&objects.add(workspace, sender, name, operation, &request))
        };

        add(
            &greg,
            "lane",
            Operation::LaneCreate,
            json!({"key": lane, "name": word("lane")}),
        );
        add(
            &greg,
            "project",
            Operation::ProjectCreate,
            json!({"name": project, "description": text("project")}),
        );
        add(
            &greg,
            "task",
            Operation::TaskCreate,
            json!({"lane": lane, "title": word("task"), "description": text("task"),
                   "metadata": {"ci.run": word("task")}}),
        );

        let task = format!("{lane}-1");
        let comment = add(
            &greg,
            "comment",
            Operation::CommentAdd,
            json!({"task": task, "body": text("comment")}),
        );

        add(
            &agent,
            "reply",
            Operation::CommentReply,
            json!({"comment": comment, "body": text("reply")}),
        );

        let question = add(
            &greg,
            "question",
            Operation::QuestionAsk,
            json!({"task": task, "asked_actor": "agent", "body": text("question")}),
        );

        for (name, parent) in [
            ("link", json!({"task": task})),
            ("material", json!({"project": project})),
        ] {
            let mut new = new_artifact(parent, &format!("https://{}.example", word(name)));

            new["title"] = word(name).into();
            add(&greg, name, Operation::ArtifactAdd, new);
        }

        let sent = upload(workspace, &word("file"));

        add(
            &agent,
            "file",
            Operation::ArtifactAdd,
            json!({"comment": comment, "title": word("file"), "usage": "output",
                   "upload": sent.id, "content_hash": sent.content_hash,
                   "file_name": word("file"), "media_type": "text/plain"}),
        );

        // The two sides write, so the question points to two replies.
        for name in ["proposal", "answer"] {
            let request = json!({"question": question, "body": text(name)});
            let replied = human(workspace, Operation::QuestionReply, &request);
            let last = replied["replies"].as_array().unwrap().last().unwrap();

            objects.remember(name, id(last));
        }

        objects
    }

    /// Changes each text, and keeps its word. The mention at the end waits for the
    /// agent, which does nothing after it.
    fn change_all(&mut self, workspace: &TestWorkspace) {
        let by = |sender: &Sender, operation, request: Value| {
            send(workspace, sender, operation, &request).unwrap();
        };
        let [greg, agent] = [workspace.human(), workspace.agent()];
        let text = |name| format!("Again: {}", self.word(name));

        for (sender, name) in [
            (&greg, "comment"),
            (&agent, "reply"),
            (&greg, "question"),
            (&greg, "proposal"),
        ] {
            let request = json!({"comment": self.ids[name], "body": text(name)});

            by(sender, Operation::CommentEdit, request);
        }

        by(
            &greg,
            Operation::ProjectUpdate,
            json!({"project": self.ids["project"], "description": text("project")}),
        );

        for name in ["link", "file", "material"] {
            for operation in [Operation::ArtifactArchive, Operation::ArtifactRestore] {
                by(&greg, operation, json!({"artifact": self.ids[name]}));
            }
        }

        let last = json!({"task": self.task(), "body": format!("{} @agent", self.word("mention"))});

        self.add(workspace, &greg, "mention", Operation::CommentAdd, &last);
    }

    fn accept(&self, workspace: &TestWorkspace) {
        let request = json!({"question": self.ids["question"], "reply": self.ids["answer"]});

        human(workspace, Operation::QuestionAccept, &request);
    }
}

/// `ENG` and `Launch` have words with `amber`, and `HR` and `Dismissals` words with
/// `quartz`. The agent wrote in both, and lost all its access.
fn with_two_groups() -> (TestWorkspace, [Objects; 2]) {
    let workspace = TestWorkspace::new();

    workspace.give_agent(Level::Work, Scope::Workspace);

    let mut groups = [("amber", "ENG", "Launch"), ("quartz", "HR", "Dismissals")]
        .map(|(prefix, lane, project)| Objects::add_all(&workspace, prefix, lane, project));

    for objects in &mut groups {
        objects.change_all(&workspace);
    }

    workspace.revoke_all_of_agent();

    (workspace, groups)
}

/// The words of the test in a text.
fn words_in(text: &str) -> BTreeSet<String> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| word.starts_with("amber") || word.starts_with("quartz"))
        .map(str::to_owned)
        .collect()
}

/// The reply as text, with the contents of its cursor.
fn readable(reply: &Value) -> String {
    let cursor = reply["next_cursor"].as_str().unwrap_or_default();
    let cursor = String::from_utf8(BASE64_URL_SAFE_NO_PAD.decode(cursor).unwrap()).unwrap();

    format!("{reply} {cursor}")
}

fn assert_shows_nothing_of(hidden: &Objects, reply: &str) {
    assert!(!reply.contains(hidden.prefix), "{reply}");
    assert!(!reply.contains(hidden.project), "{reply}");

    for id in hidden.ids.values() {
        assert!(!reply.contains(id), "{id}: {reply}");
    }
}

/// The objects of the two groups also have links to each other.
#[test]
fn no_reply_shows_a_text_or_an_identifier_of_a_hidden_object() {
    let (workspace, [visible, hidden]) = with_two_groups();

    for (task, project) in [("ENG-1", "Dismissals"), ("HR-1", "Launch")] {
        let version = &human(&workspace, Operation::TaskShow, &json!({"task": task}))["version"];

        human(
            &workspace,
            Operation::TaskUpdate,
            &json!({"task": task, "version": version, "project": project}),
        );
    }

    // `views` reads this task and this actor too.
    workspace.add_actor("builder", "agent", &json!({}));
    human(
        &workspace,
        Operation::TaskCreate,
        &json!({"lane": "ENG", "title": "Two", "blocked_by": ["HR-1"]}),
    );
    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));
    workspace.give_agent(Level::Work, workspace.project_scope("Launch"));

    let agent = workspace.agent();
    let replies = everything(&workspace, &agent);
    let mut shown = String::new();

    for (operation, reply) in replies {
        let reply = readable(&reply);

        assert_shows_nothing_of(&hidden, &format!("{operation:?} {reply}"));
        shown += &reply;
    }

    // Otherwise the test proves nothing.
    for (id, word) in &visible.words {
        assert!(shown.contains(id) && shown.contains(word), "{word}");
    }

    let task = send(
        &workspace,
        &agent,
        Operation::TaskShow,
        &json!({"task": "ENG-1"}),
    )
    .unwrap();

    assert_eq!(task["project"], Value::Null);
    assert_eq!([&task["comment_count"], &task["artifact_count"]], [6, 2]);

    // Such a name gives an empty list and no error, so it must be the same as for a
    // name that no object has.
    let found = |operation, request: Value| send(&workspace, &agent, operation, &request).unwrap();

    for hidden in hidden.words.values().map(String::as_str) {
        assert_eq!(
            found(Operation::Search, json!({"text": hidden})),
            found(Operation::Search, json!({"text": "missing"}))
        );
    }

    for archived in [false, true] {
        let list = |name| json!({"name": name, "archived": archived});

        assert_eq!(
            found(Operation::ProjectList, list("Dismissals")),
            found(Operation::ProjectList, list("Missing"))
        );
    }
}

/// The agent was asked and mentioned before, and it wrote a part of the objects.
#[test]
fn an_actor_with_only_submit_sees_no_comment_question_artifact_or_project() {
    let (workspace, [objects, _]) = with_two_groups();
    let agent = workspace.agent();
    let lane = workspace.lane_scope("ENG");
    let project = workspace.project_scope("Launch");

    for scopes in [vec![lane, project], vec![Scope::Workspace]] {
        workspace.revoke_all_of_agent();

        for scope in scopes {
            workspace.give_agent(Level::Submit, scope);
        }

        let found = |operation, request: &Value| send(&workspace, &agent, operation, request);
        let empty = json!({"items": [], "next_cursor": null});

        for (operation, request) in lists_without_a_name(&objects) {
            assert_eq!(
                found(operation, &request).unwrap(),
                empty,
                "{operation:?} {request}"
            );
        }

        for (operation, request) in reads_of(&objects) {
            let error = found(operation, &request).unwrap_err();

            assert_eq!(error.code, "not_found", "{operation:?} {request}");
        }

        let file = objects.ids["file"].parse().unwrap();

        assert_eq!(
            download(&workspace, &agent, file).unwrap_err().code,
            "not_found"
        );

        let summary = found(Operation::SummaryShow, &json!({})).unwrap();

        for group in ["questions", "reserved_tasks", "reviews", "mentions"] {
            assert_eq!(
                summary["attention"][group]["items"],
                json!([]),
                "{group}: {summary}"
            );
        }

        assert_eq!(words_in(&summary.to_string()), BTreeSet::new());
    }
}

/// The lists that need no object in the request, and that have only comments,
/// questions, artifacts, projects or tasks.
fn lists_without_a_name(objects: &Objects) -> Vec<(Operation, Value)> {
    let mut lists = vec![
        (Operation::ProjectList, json!({})),
        (Operation::ProjectList, json!({"archived": true})),
        (Operation::ProjectList, json!({"name": objects.project})),
        (Operation::QuestionList, json!({})),
        (Operation::QuestionList, json!({"my_turn": true})),
        (Operation::TaskList, json!({"closed": true})),
    ];

    lists.extend(
        ["project", "comment", "question", "artifact", "task"]
            .map(|object| (Operation::EventList, json!({"type": object}))),
    );
    lists.extend(
        objects
            .words
            .values()
            .map(|word| (Operation::Search, json!({"text": word}))),
    );

    lists
}

/// The queries that name one of the objects.
fn reads_of(objects: &Objects) -> Vec<(Operation, Value)> {
    let task = objects.task();
    let ids = &objects.ids;
    let mut reads = vec![
        (Operation::TaskShow, json!({"task": task})),
        (Operation::CommentList, json!({"task": task})),
        (Operation::RelationList, json!({"task": task})),
        (Operation::QuestionList, json!({"task": task})),
        (
            Operation::QuestionShow,
            json!({"question": ids["question"]}),
        ),
        (Operation::ArtifactList, json!({"task": task})),
        (Operation::ArtifactList, json!({"comment": ids["comment"]})),
        (Operation::ArtifactList, json!({"project": objects.project})),
        (Operation::ProjectShow, json!({"project": ids["project"]})),
        (Operation::TaskList, json!({"project": objects.project})),
    ];

    reads.extend(
        ["link", "file", "material"]
            .map(|name| (Operation::ArtifactShow, json!({"artifact": ids[name]}))),
    );
    // Also the task, the comments, the question and the project.
    reads.extend(
        ids.values()
            .map(|id| (Operation::EventList, json!({"subject": id}))),
    );

    reads
}

/// The second page has a cursor that the agent got while it had the access.
#[test]
fn after_a_revoke_the_next_page_command_and_download_show_nothing() {
    let (workspace, [objects, other]) = with_two_groups();
    let agent = workspace.agent();
    let task = objects.task();
    let file = objects.ids["file"].parse().unwrap();
    let ask = json!({"task": task, "asked_actor": "agent", "body": "The amberquestion"});

    for scope in [
        workspace.lane_scope("ENG"),
        workspace.project_scope("Launch"),
        workspace.project_scope("Dismissals"),
    ] {
        workspace.give_agent(Level::Work, scope);
    }

    human(&workspace, Operation::QuestionAsk, &ask);

    for parent in [
        json!({"project": "Launch"}),
        json!({"comment": objects.ids["comment"]}),
    ] {
        human(
            &workspace,
            Operation::ArtifactAdd,
            &new_artifact(parent, "https://example.com"),
        );
    }

    human(
        &workspace,
        Operation::TaskCreate,
        &json!({"lane": "ENG", "title": "Two", "relates_to": ["ENG-1"], "parent": "ENG-1"}),
    );

    let of_named_object = [
        (Operation::CommentList, json!({"task": task})),
        (Operation::QuestionList, json!({"task": task})),
        (Operation::RelationList, json!({"task": task})),
        (Operation::ArtifactList, json!({"task": task})),
        (
            Operation::ArtifactList,
            json!({"comment": objects.ids["comment"]}),
        ),
        (Operation::ArtifactList, json!({"project": "Launch"})),
        (
            Operation::EventList,
            json!({"subject": objects.ids["question"]}),
        ),
    ];
    let of_all = [
        (Operation::QuestionList, json!({})),
        (Operation::ProjectList, json!({})),
        (Operation::TaskList, json!({})),
        (Operation::Search, json!({"text": "agent"})),
        (Operation::EventList, json!({"type": "comment"})),
        (Operation::EventList, json!({"type": "question"})),
        (Operation::EventList, json!({"type": "artifact"})),
        (Operation::EventList, json!({"type": "project"})),
    ];
    let second_page = |(operation, mut request): (Operation, Value)| {
        request["limit"] = 1.into();

        let first = send(&workspace, &agent, operation, &request).unwrap();

        request["after"] = first["next_cursor"].clone();

        let second = send(&workspace, &agent, operation, &request).unwrap();

        assert_ne!(second["items"], json!([]), "{operation:?} {request}");

        (operation, request)
    };
    let of_named_object = of_named_object.map(second_page);
    let of_all = of_all.map(second_page);

    assert!(download(&workspace, &agent, file).is_ok());
    workspace.revoke_all_of_agent();

    for (operation, request) in of_all {
        assert_eq!(
            send(&workspace, &agent, operation, &request).unwrap(),
            json!({"items": [], "next_cursor": null}),
            "{operation:?} {request}"
        );
    }

    let commands = commands_on(&objects);

    for (operation, request) in of_named_object
        .into_iter()
        .chain(reads_of(&objects))
        .chain(commands)
    {
        let error = send(&workspace, &agent, operation, &request).unwrap_err();

        assert_eq!(error.code, "not_found", "{operation:?} {request}");
        assert_eq!(words_in(&json!(error.message).to_string()), BTreeSet::new());
    }

    assert_eq!(
        download(&workspace, &agent, file).unwrap_err().code,
        "not_found"
    );

    // The agent wrote and was asked in both groups. Only the events of its grants
    // still name a lane and a project, by their identifiers.
    let summary = send(&workspace, &agent, Operation::SummaryShow, &json!({})).unwrap();

    for mut objects in [objects, other] {
        for scope in ["lane", "project"] {
            objects.ids.remove(scope);
        }

        assert_shows_nothing_of(&objects, &summary.to_string());
    }
}

/// The commands for comments, questions, artifacts and projects.
fn commands_on(objects: &Objects) -> Vec<(Operation, Value)> {
    let task = objects.task();
    let ids = &objects.ids;
    let mut commands = vec![
        (Operation::CommentAdd, json!({"task": task, "body": "New"})),
        (
            Operation::CommentReply,
            json!({"comment": ids["comment"], "body": "New"}),
        ),
        // The agent is the author.
        (
            Operation::CommentEdit,
            json!({"comment": ids["reply"], "body": "New"}),
        ),
        (
            Operation::QuestionAsk,
            json!({"task": task, "asked_actor": "greg", "body": "New"}),
        ),
        (
            Operation::QuestionReply,
            json!({"question": ids["question"], "body": "New"}),
        ),
        (
            Operation::QuestionAccept,
            json!({"question": ids["question"], "reply": ids["answer"]}),
        ),
        (
            Operation::QuestionWithdraw,
            json!({"question": ids["question"]}),
        ),
        (
            Operation::ProjectUpdate,
            json!({"project": ids["project"], "description": "New"}),
        ),
        (
            Operation::ProjectSetStatus,
            json!({"project": ids["project"], "status": "done"}),
        ),
        (
            Operation::ProjectArchive,
            json!({"project": ids["project"]}),
        ),
        (
            Operation::ProjectRestore,
            json!({"project": ids["project"]}),
        ),
    ];

    commands.extend(
        [
            json!({"task": task}),
            json!({"comment": ids["comment"]}),
            json!({"project": ids["project"]}),
        ]
        .map(|parent| {
            let new = new_artifact(parent, "https://example.com");

            (Operation::ArtifactAdd, new)
        }),
    );

    for name in ["file", "material"] {
        for operation in [Operation::ArtifactArchive, Operation::ArtifactRestore] {
            commands.push((operation, json!({"artifact": ids[name]})));
        }
    }

    commands
}

/// The events of a reply also name its question, and those of an artifact its
/// parent. Thus the words of these must be absent.
#[test]
fn an_event_has_no_text_of_a_different_object() {
    let (workspace, groups) = with_two_groups();
    let mut with_text = BTreeSet::new();

    for objects in &groups {
        objects.accept(&workspace);
    }

    let withdrawn = json!({"task": "ENG-1", "asked_actor": "agent", "body": "The amberend"});
    let mut words: BTreeMap<_, _> = groups
        .iter()
        .flat_map(|objects| objects.words.clone())
        .collect();

    workspace.give_agent(Level::Work, Scope::Workspace);

    let withdrawn = id(&human(&workspace, Operation::QuestionAsk, &withdrawn));

    human(
        &workspace,
        Operation::QuestionWithdraw,
        &json!({"question": withdrawn}),
    );
    words.insert(withdrawn, "amberend".to_owned());

    let request = json!({"limit": 200});
    let events = human(&workspace, Operation::EventList, &request);

    assert_eq!(events["next_cursor"], Value::Null);

    let events = events["items"].as_array().unwrap();
    let types: BTreeSet<_> = events
        .iter()
        .map(|event| event["type"].as_str().unwrap())
        .filter(|name| ON_TASK.contains(&name.split_once('.').unwrap().0))
        .collect();

    // Each type of event of these objects.
    assert_eq!(
        Vec::from_iter(types),
        [
            "artifact.added",
            "artifact.archived",
            "artifact.restored",
            "comment.added",
            "comment.edited",
            "comment.mentioned",
            "question.answered",
            "question.asked",
            "question.replied",
            "question.withdrawn",
        ]
    );

    for event in events {
        let subject = id(&event["subject"]);

        for word in words_in(&event.to_string()) {
            assert_eq!(words.get(&subject), Some(&word), "{event}");
            with_text.insert(subject.clone());
        }
    }

    // Each object shows its own text in an event.
    assert_eq!(with_text, words.into_keys().collect());
}

/// The task has a comment, a question and artifacts from each lane.
#[test]
fn the_history_of_a_moved_task_has_all_its_objects_and_hides_the_old_lanes() {
    let workspace = TestWorkspace::new();

    workspace.give_agent(Level::Work, Scope::Workspace);

    let mut objects = Objects::add_all(&workspace, "amber", "ENG", "Launch");

    objects.change_all(&workspace);

    for lane in ["HR", "OPS"] {
        workspace.add_lane(lane);
    }

    workspace.move_task("ENG-1", "HR");

    let ask = json!({"task": "HR-1", "asked_actor": "agent", "body": "And now?"});
    let second = id(&human(&workspace, Operation::QuestionAsk, &ask));
    let reply = json!({"question": second, "body": "Yes"});

    human(&workspace, Operation::QuestionReply, &reply);
    human(
        &workspace,
        Operation::ArtifactAdd,
        &new_artifact(json!({"comment": second}), "https://example.com"),
    );
    workspace.move_task("HR-1", "OPS");

    let history = json!({"type": ["task", "comment", "question", "artifact"], "limit": 200});
    let list = |sender: &Sender| {
        let mut page = send(&workspace, sender, Operation::EventList, &history).unwrap();

        page["items"].as_array_mut().unwrap().split_off(0)
    };
    let mut expected = list(&workspace.human());
    let old_lanes = ["ENG", "HR"].map(|lane| {
        let shown = human(&workspace, Operation::LaneShow, &json!({"lane": lane}));

        id(&shown)
    });

    // The artifact of the project is not a part of the task.
    expected.retain(|event| event["subject"]["id"] != *objects.ids["material"]);

    let reader_of = |handle: &str, lanes: &[&str]| {
        let (actor, reader) = workspace.add_actor(handle, "agent", &json!({}));

        for lane in lanes {
            workspace.give(actor, Level::Read, workspace.lane_scope(lane));
        }

        reader
    };

    assert_eq!(
        list(&reader_of("old-reader", &["ENG", "HR"])),
        Vec::<Value>::new()
    );

    let reader = reader_of("new-reader", &["OPS"]);
    let found = list(&reader);
    let facts = |events: &[Value]| -> Vec<_> {
        events
            .iter()
            .map(|event| {
                let mut event = event.clone();

                // The only parts that have a lane or its key.
                event["lanes"] = Value::Null;
                event["changes"]["lane"] = Value::Null;
                event["changes"]["key"] = Value::Null;

                event
            })
            .collect()
    };

    assert_eq!(facts(&found), facts(&expected));

    let lists = [
        (Operation::EventList, history.clone()),
        (Operation::CommentList, json!({"task": "OPS-1"})),
        (Operation::QuestionList, json!({"task": "OPS-1"})),
        (Operation::QuestionShow, json!({"question": second})),
        (Operation::ArtifactList, json!({"task": "OPS-1"})),
        (Operation::TaskShow, json!({"task": "OPS-1"})),
        (Operation::Search, json!({"text": "amberreply"})),
        (Operation::SummaryShow, json!({})),
    ];

    for (operation, request) in lists {
        let reply = send(&workspace, &reader, operation, &request).unwrap();
        let reply = reply.to_string();

        for old in ["ENG-1", "HR-1", &old_lanes[0], &old_lanes[1]] {
            assert!(!reply.contains(old), "{operation:?} {old}: {reply}");
        }
    }
}
