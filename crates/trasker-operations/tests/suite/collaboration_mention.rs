//! The tasks and the actors that a comment mentions.

use serde_json::{Value, json};
use trasker_domain::access::Level;
use trasker_operations::{
    Sender,
    access::list_actors,
    collaboration::{add_comment, edit_comment, reply_to_comment},
    events::list_events,
    fields::{FromFields, ResponseTo},
    work::{create_task, list_relations, show_task, update_task},
};
use trasker_protocol::{Comment, Event, TaskLink};
use uuid::Uuid;

use crate::{
    common::{Steps, TestWorkspace, all_events, change_store, refused, run_with_request_id as run},
    history::assert_events_explain,
};

fn human<Q: FromFields>(
    workspace: &TestWorkspace,
    steps: Steps<Q>,
    request: &Value,
) -> ResponseTo<Q> {
    run(workspace, &workspace.human(), steps, request).unwrap()
}

/// The lanes `ENG` and `OPS`, each with two tasks. The agent can comment in
/// `ENG` only.
fn with_tasks() -> TestWorkspace {
    let workspace = TestWorkspace::new();

    for lane in ["ENG", "OPS"] {
        workspace.add_lane(lane);

        for title in ["First", "Second"] {
            create(&workspace, lane, title);
        }
    }

    workspace.give_agent(Level::Comment, workspace.lane_scope("ENG"));

    workspace
}

fn create(workspace: &TestWorkspace, lane: &str, title: &str) {
    human(
        workspace,
        create_task,
        &json!({"lane": lane, "title": title}),
    );
}

fn version(workspace: &TestWorkspace) -> i64 {
    human(workspace, show_task, &json!({"task": "ENG-1"})).version
}

fn describe(workspace: &TestWorkspace, description: &Value) {
    let version = version(workspace);
    let request = json!({"task": "ENG-1", "version": version, "description": description});

    human(workspace, update_task, &request);
}

fn add_as(workspace: &TestWorkspace, sender: &Sender, body: &str) -> Comment {
    let request = json!({"task": "ENG-1", "body": body});

    run(workspace, sender, add_comment, &request).unwrap()
}

fn add(workspace: &TestWorkspace, body: &str) -> Comment {
    add_as(workspace, &workspace.human(), body)
}

fn edit(workspace: &TestWorkspace, comment: &Comment, body: &str) -> Comment {
    let request = json!({"comment": comment.id, "body": body});

    human(workspace, edit_comment, &request)
}

fn links(workspace: &TestWorkspace, sender: &Sender, task: &str) -> Vec<String> {
    run(workspace, sender, list_relations, &json!({"task": task}))
        .unwrap()
        .items
        .iter()
        .map(|link: &TaskLink| format!("{} {}", link.link_type.name(), link.task.key))
        .collect()
}

/// The keys of the tasks that `ENG-1` mentions.
fn mentioned(workspace: &TestWorkspace) -> Vec<String> {
    links(workspace, &workspace.human(), "ENG-1")
        .iter()
        .map(|link| link.strip_prefix("mentions ").unwrap().to_owned())
        .collect()
}

fn events(workspace: &TestWorkspace, event_type: &str) -> Vec<Event> {
    human(workspace, list_events, &json!({"type": event_type})).items
}

fn event_types(workspace: &TestWorkspace, event_type: &str) -> Vec<String> {
    events(workspace, event_type)
        .into_iter()
        .map(|event| event.event_type)
        .collect()
}

fn explain(workspace: &TestWorkspace) {
    assert_events_explain(&workspace.test.store, &[].into());
}

#[test]
fn a_comment_and_a_reply_link_the_task_to_the_tasks_that_they_mention() {
    let workspace = with_tasks();
    let before = version(&workspace);
    let top = add(&workspace, "See #ops-1");

    assert_eq!(mentioned(&workspace), ["OPS-1"]);

    human(
        &workspace,
        reply_to_comment,
        &json!({"comment": top.id, "body": "Also #ENG-2 and #ENG-1"}),
    );

    assert_eq!(mentioned(&workspace), ["OPS-1", "ENG-2"]);
    assert_eq!(
        links(&workspace, &workspace.human(), "OPS-1"),
        ["mentioned_by ENG-1"]
    );
    assert_eq!(version(&workspace), before);
}

#[test]
fn a_relation_goes_only_with_the_last_mention_in_any_text() {
    let workspace = with_tasks();

    describe(&workspace, &json!("See #OPS-1"));

    let first = add(&workspace, "I read #OPS-1 too");
    let second = add(&workspace, "And #OPS-1 again");

    describe(&workspace, &json!("Nothing"));
    assert_eq!(mentioned(&workspace), ["OPS-1"]);

    edit(&workspace, &first, "Nothing");
    assert_eq!(mentioned(&workspace), ["OPS-1"]);

    describe(&workspace, &json!("Back to #OPS-1"));
    edit(&workspace, &second, "Nothing");
    assert_eq!(mentioned(&workspace), ["OPS-1"]);
    assert_eq!(event_types(&workspace, "relation"), ["relation.added"]);

    describe(&workspace, &Value::Null);
    assert_eq!(mentioned(&workspace), [""; 0]);
    assert_eq!(
        event_types(&workspace, "relation"),
        ["relation.added", "relation.removed"]
    );
    explain(&workspace);
}

#[test]
fn an_edit_of_a_comment_adds_and_removes_relations() {
    let workspace = with_tasks();
    let comment = add(&workspace, "#OPS-1 and #ENG-2");

    edit(&workspace, &comment, "#OPS-2 and #ENG-2");

    assert_eq!(mentioned(&workspace), ["ENG-2", "OPS-2"]);
    explain(&workspace);
}

/// The author of a text causes the events of its relations. Thus a text must not
/// make the relation of a different one.
#[test]
fn a_new_text_adds_no_relation_for_an_older_text() {
    let workspace = with_tasks();
    let older = add(&workspace, "Too early: #OPS-3");

    create(&workspace, "OPS", "Third");

    let newer = add(&workspace, "See #OPS-1");

    edit(&workspace, &newer, "See #OPS-2");
    describe(&workspace, &json!("New"));
    assert_eq!(mentioned(&workspace), ["OPS-2"]);

    // The older text keeps a relation that a different one made.
    edit(&workspace, &newer, "See #OPS-3");
    edit(&workspace, &newer, "Nothing");
    assert_eq!(mentioned(&workspace), ["OPS-3"]);

    edit(&workspace, &older, "Nothing");
    assert_eq!(mentioned(&workspace), [""; 0]);
    explain(&workspace);
}

#[test]
fn a_comment_and_its_relations_are_saved_together_or_not_at_all() {
    let workspace = with_tasks();
    let before = all_events(&workspace).len();

    change_store(
        &workspace,
        "CREATE TRIGGER fail BEFORE INSERT ON relations BEGIN SELECT raise(ABORT, 'no'); END",
    );
    refused(
        run(
            &workspace,
            &workspace.human(),
            add_comment,
            &json!({"task": "ENG-1", "body": "See #OPS-1"}),
        ),
        "storage_failed",
    );

    assert_eq!(all_events(&workspace).len(), before);
}

/// The rows of the table in `docs/design/text.md`, "Mentions in text".
#[test]
fn a_text_mentions_the_same_tasks_in_a_comment_as_in_a_description() {
    for (text, expected) in [
        ("(#ops-1)", &["OPS-1"][..]),
        ("page#ops-1", &[]),
        ("#OPS-1abc", &[]),
        ("`#OPS-1`", &[]),
        ("#OPS-1.", &["OPS-1"]),
        ("#OPS-1.txt", &[]),
    ] {
        let in_comment = with_tasks();
        let in_description = with_tasks();

        add(&in_comment, text);
        describe(&in_description, &json!(text));

        assert_eq!(mentioned(&in_comment), expected, "{text}");
        assert_eq!(mentioned(&in_description), expected, "{text}");
    }
}

#[test]
fn an_external_comment_mentions_no_task_also_after_an_edit() {
    let workspace = with_tasks();
    let request = json!({"task": "ENG-1", "body": "See #OPS-1", "origin": "external"});
    let comment = human(&workspace, add_comment, &request);

    edit(&workspace, &comment, "Now see #OPS-1");
    describe(&workspace, &json!("See #OPS-1"));
    describe(&workspace, &json!("Nothing"));

    // The external text does not keep the relation of the description.
    assert_eq!(mentioned(&workspace), [""; 0]);
    explain(&workspace);
}

/// The workspaces are equal, so each difference in the replies comes from the
/// hidden task.
#[test]
fn no_reply_tells_the_author_if_a_mentioned_task_exists() {
    let replies = |text: &str| {
        let workspace = with_tasks();
        let agent = workspace.agent();
        let added = add_as(&workspace, &agent, text);
        let has_relation = !mentioned(&workspace).is_empty();
        let request = json!({"comment": added.id, "body": "Nothing"});
        let edited = run(&workspace, &agent, edit_comment, &request).unwrap();
        let events = run(
            &workspace,
            &agent,
            list_events,
            &json!({"type": ["comment", "relation"]}),
        );

        assert_eq!(links(&workspace, &agent, "ENG-1"), [""; 0]);
        refused(
            run(&workspace, &agent, show_task, &json!({"task": "OPS-1"})),
            "not_found",
        );

        let events: Vec<_> = events
            .unwrap()
            .items
            .into_iter()
            .map(|event| event.event_type)
            .collect();
        let added = Comment {
            body: String::new(),
            ..added
        };

        (has_relation, (added, edited, events))
    };
    let (found, with_task) = replies("See #OPS-1");
    let (not_found, without_task) = replies("See #OPS-9");

    assert_eq!((found, not_found), (true, false));
    assert_eq!(with_task, without_task);
}

/// The comment and the handle of each `comment.mentioned`, in order.
fn actor_mentions(workspace: &TestWorkspace) -> Vec<(Uuid, String)> {
    let actors = human(workspace, list_actors, &json!({})).items;

    events(workspace, "comment.mentioned")
        .into_iter()
        .map(|event| {
            let changes = &event.changes["actor"];
            let actor = actors
                .iter()
                .find(|actor| json!({"id": actor.id}) == changes.new)
                .unwrap();

            assert_eq!(changes.old, Value::Null);

            (event.subject.id, actor.handle.clone())
        })
        .collect()
}

#[test]
fn each_mentioned_actor_gets_one_event() {
    let workspace = with_tasks();
    let top = add(&workspace, "@Agent and @greg, and @agent again");
    let request = json!({"comment": top.id, "body": "Yes @greg"});
    let reply = run(&workspace, &workspace.agent(), reply_to_comment, &request).unwrap();

    assert_eq!(
        actor_mentions(&workspace),
        [
            (top.id, "agent".to_owned()),
            (top.id, "greg".to_owned()),
            (reply.id, "greg".to_owned()),
        ]
    );
    assert_eq!(
        event_types(&workspace, "comment"),
        [
            "comment.added",
            "comment.mentioned",
            "comment.mentioned",
            "comment.added",
            "comment.mentioned",
        ]
    );
    explain(&workspace);
}

#[test]
fn an_edit_mentions_only_the_actors_that_the_old_text_did_not() {
    let workspace = with_tasks();
    let comment = add(&workspace, "Ask @greg");
    let steps = [
        ("Ask @greg today", &[][..]),
        ("Ask @greg and @agent", &["agent"]),
        ("Ask @agent", &[]),
        ("Ask @agent", &[]),
        ("Ask @greg", &["greg"]),
    ];

    for (body, expected) in steps {
        let before = actor_mentions(&workspace).len();

        edit(&workspace, &comment, body);

        let after = actor_mentions(&workspace);
        let new: Vec<_> = after[before..].iter().map(|(_, handle)| handle).collect();

        assert_eq!(new, expected, "{body}");
    }

    explain(&workspace);
}

#[test]
fn a_text_mentions_an_actor_by_the_rules_of_the_design() {
    for (text, expected) in [
        ("Ask @greg.", true),
        ("(@Greg)", true),
        ("bob@greg.com", false),
        ("@greg.com", false),
        ("`@greg`", false),
        ("@nobody", false),
    ] {
        let workspace = with_tasks();

        add(&workspace, text);
        assert_eq!(!actor_mentions(&workspace).is_empty(), expected, "{text}");
    }
}

#[test]
fn an_external_comment_mentions_no_actor_also_after_an_edit() {
    let workspace = with_tasks();
    let request = json!({"task": "ENG-1", "body": "Ask @greg", "origin": "external"});
    let comment = human(&workspace, add_comment, &request);

    edit(&workspace, &comment, "Ask @greg and @agent");

    assert_eq!(actor_mentions(&workspace), []);
}

#[test]
fn a_mentioned_actor_gets_no_access() {
    let workspace = with_tasks();
    let (_, reader) = workspace.add_actor("reader", "agent", &json!({}));

    add(&workspace, "Ask @reader");

    assert_eq!(actor_mentions(&workspace).len(), 1);
    refused(
        run(&workspace, &reader, show_task, &json!({"task": "ENG-1"})),
        "not_found",
    );

    let seen = run(
        &workspace,
        &reader,
        list_events,
        &json!({"type": "comment"}),
    );

    assert_eq!(seen.unwrap().items, []);
}

#[test]
fn a_mention_of_a_deactivated_actor_or_of_the_author_also_has_an_event() {
    let workspace = with_tasks();

    workspace.deactivate("agent");

    let comment = add(&workspace, "@agent and @greg");
    let expected = ["agent", "greg"].map(|handle| (comment.id, handle.to_owned()));

    assert_eq!(actor_mentions(&workspace), expected);
}
