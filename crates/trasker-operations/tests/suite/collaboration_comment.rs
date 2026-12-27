//! The comments of a task.

use serde_json::{Value, json};
use trasker_domain::{
    Timestamp,
    access::{Level, Scope},
};
use trasker_operations::{
    Sender,
    collaboration::{add_comment, edit_comment, list_comments, reply_to_comment},
    events::list_events,
    flow::archive_lane,
    work::{create_task, set_task_status, show_task},
};
use trasker_protocol::{Comment, ErrorClass, Origin, Page};

use crate::{
    common::{
        NOW, TestWorkspace, all_events, full, human, refused, run, stored_changes, types,
        with_version,
    },
    history::assert_events_explain,
};

/// The task `ENG-1`, and an agent that can comment on it.
fn with_task() -> TestWorkspace {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    workspace.give_agent(Level::Comment, workspace.lane_scope("ENG"));
    human(
        &workspace,
        create_task,
        &json!({"lane": "ENG", "title": "Fix login"}),
    );

    workspace
}

fn add(workspace: &TestWorkspace, sender: &Sender, body: &str) -> Comment {
    run(
        workspace,
        sender,
        add_comment,
        &json!({"task": "ENG-1", "body": body}),
    )
    .unwrap()
}

fn reply(workspace: &TestWorkspace, comment: &Comment, body: &str) -> Comment {
    human(
        workspace,
        reply_to_comment,
        &json!({"comment": comment.id, "body": body}),
    )
}

fn list(workspace: &TestWorkspace, request: &Value) -> Page<Comment> {
    human(workspace, list_comments, request)
}

fn explain(workspace: &TestWorkspace) {
    assert_events_explain(&workspace.test.store, &[].into());
}

fn later(seconds: i64) -> Timestamp {
    Timestamp::from_unix_millis(NOW.unix_millis() + seconds * 1_000)
}

#[test]
fn a_reply_to_a_reply_belongs_to_the_same_top_level_comment() {
    let workspace = with_task();
    let top = add(&workspace, &workspace.agent(), "7 days?");
    let first = reply(&workspace, &top, "Or 30.");
    let second = reply(&workspace, &first, "30 it is.");

    assert_eq!(top.parent, None);
    assert_eq!(top.author.handle, "agent");
    assert_eq!(top.task.key, "ENG-1");
    assert_eq!(top.edited_at, None);

    for answer in [&first, &second] {
        assert_eq!(answer.parent.as_ref().map(|parent| parent.id), Some(top.id));
        assert_eq!(answer.task, top.task);
        assert_eq!(answer.author.handle, "greg");
    }

    let comments = list(&workspace, &json!({"task": "ENG-1"}));

    assert_eq!(comments.items, [top, first, second]);
    explain(&workspace);
}

#[test]
fn a_new_comment_has_an_event_with_all_its_values() {
    let workspace = with_task();
    let top = add(&workspace, &workspace.agent(), "7 days?");
    let answer = reply(&workspace, &top, "Yes");
    let events = human(&workspace, list_events, &json!({"type": "comment"})).items;

    assert_eq!(types(&events), ["comment.added", "comment.added"]);
    assert_eq!(events[1].subject.id, answer.id);

    let new = |field: &str| events[1].changes[field].new.clone();

    assert_eq!(new("task"), json!({"id": top.task.id}));
    assert_eq!(new("parent"), json!({"id": top.id}));
    assert_eq!(new("body"), "Yes");
    assert_eq!(new("author"), json!({"id": answer.author.id}));
    assert_eq!(new("origin"), "internal");
    assert_eq!(new("created_at"), answer.created_at);
    assert_eq!(events[0].changes["parent"].new, Value::Null);
}

#[test]
fn the_oldest_comment_is_first_on_all_pages() {
    let mut workspace = with_task();

    // Two comments for each time.
    for number in 0..5 {
        workspace.set_time(later(100 - number / 2));
        add(&workspace, &workspace.human(), &number.to_string());
    }

    let mut request = json!({"task": "ENG-1", "limit": 2});
    let mut pages = Vec::new();

    loop {
        let page = list(&workspace, &request);

        pages.push(
            page.items
                .into_iter()
                .map(|comment| comment.body)
                .collect::<Vec<_>>(),
        );

        match page.next_cursor {
            Some(cursor) => request["after"] = cursor.into(),
            None => break,
        }
    }

    assert_eq!(pages, [vec!["4", "2"], vec!["3", "0"], vec!["1"]]);
}

#[test]
fn only_the_author_edits_a_comment_and_the_event_keeps_the_old_text() {
    let mut workspace = with_task();
    let agent = workspace.agent();
    let comment = add(&workspace, &agent, "7 days");
    let edit = |workspace: &TestWorkspace, sender: &Sender, body: &str| {
        run(
            workspace,
            sender,
            edit_comment,
            &json!({"comment": comment.id, "body": body}),
        )
    };
    let before = all_events(&workspace).len();

    // The human is an admin of the workspace.
    let error = refused(
        edit(&workspace, &workspace.human(), "30 days"),
        "not_author",
    );

    assert_eq!(error.class, ErrorClass::Refused);
    assert!(error.message.contains("comment reply"), "{error:?}");

    // The same text changes nothing.
    assert_eq!(edit(&workspace, &agent, "7 days").unwrap(), comment);
    assert_eq!(all_events(&workspace).len(), before);

    workspace.set_time(later(1));

    let edited = edit(&workspace, &agent, "30 days").unwrap();

    workspace.set_time(later(2));

    let again = edit(&workspace, &agent, "31 days").unwrap();

    assert_eq!(edited.body, "30 days");
    assert_eq!(edited.created_at, comment.created_at);
    assert!(edited.edited_at.is_some());
    assert!(again.edited_at > edited.edited_at);

    let events = human(&workspace, list_events, &json!({"type": "comment.edited"})).items;

    assert_eq!(events.len(), 2);
    assert_eq!(events[0].changes["body"].old, "7 days");
    assert_eq!(events[0].changes["body"].new, "30 days");
    assert_eq!(events[0].changes["edited_at"].old, Value::Null);
    assert_eq!(events[1].changes["edited_at"].old, json!(edited.edited_at));
    assert_eq!(events[1].changes["edited_at"].new, json!(again.edited_at));
    explain(&workspace);
}

#[test]
fn an_edit_needs_the_level_comment_also_from_the_author() {
    let workspace = with_task();
    let comment = add(&workspace, &workspace.agent(), "Text");
    let edit = json!({"comment": comment.id, "body": "New"});

    workspace.revoke_all_of_agent();
    refused(
        run(&workspace, &workspace.agent(), edit_comment, &edit),
        "not_found",
    );
    workspace.give_agent(Level::Read, workspace.lane_scope("ENG"));
    refused(
        run(&workspace, &workspace.agent(), edit_comment, &edit),
        "access_denied",
    );
}

#[test]
fn a_comment_is_external_if_its_author_is_or_if_the_caller_says_so() {
    let workspace = with_task();
    let external = json!({"origin": "external"});
    let (outsider, sender) = workspace.add_actor("importer", "agent", &external);

    workspace.give(outsider, Level::Comment, Scope::Workspace);

    let internal = add(&workspace, &workspace.agent(), "Text");
    let imported = add(&workspace, &sender, "Text");
    let marked = human(
        &workspace,
        add_comment,
        &json!({"task": "ENG-1", "body": "A mail", "origin": "external"}),
    );
    let marked_reply = human(
        &workspace,
        reply_to_comment,
        &json!({"comment": internal.id, "body": "A mail", "origin": "external"}),
    );

    assert_eq!(internal.origin, Origin::Internal);
    // A reply has its own origin.
    assert_eq!(reply(&workspace, &imported, "Yes").origin, Origin::Internal);

    for comment in [imported, marked, marked_reply] {
        assert_eq!(comment.origin, Origin::External);
    }

    let marked = list(&workspace, &json!({"task": "ENG-1"})).items.remove(2);
    let edited = human(
        &workspace,
        edit_comment,
        &json!({"comment": marked.id, "body": "New"}),
    );

    assert_eq!(edited.origin, Origin::External);
    explain(&workspace);
}

#[test]
fn a_comment_does_not_change_the_task_and_only_its_number_is_in_the_task() {
    let mut workspace = with_task();
    let show = |workspace: &TestWorkspace| human(workspace, show_task, &json!({"task": "ENG-1"}));
    let before = show(&workspace);

    assert_eq!(before.comment_count, 0);
    workspace.set_time(later(1));

    let comment = add(&workspace, &workspace.human(), "Secret text");

    reply(&workspace, &comment, "Yes");
    human(
        &workspace,
        edit_comment,
        &json!({"comment": comment.id, "body": "Other text"}),
    );

    let after = show(&workspace);

    assert_eq!(after.comment_count, 2);
    assert!(!json!(after).to_string().contains("text"));

    let mut expected = before;

    expected.comment_count = 2;
    assert_eq!(after, expected);
}

#[test]
fn only_readers_of_the_new_lane_read_the_comments_of_a_moved_task() {
    let workspace = with_task();

    workspace.add_lane("OPS");

    let (new, new_reader) = workspace.add_actor("new-reader", "agent", &json!({}));
    let old_reader = workspace.agent();

    workspace.give(new, Level::Read, workspace.lane_scope("OPS"));

    let comment = add(&workspace, &old_reader, "Before the move");
    let comments = json!({"task": "ENG-1"});
    let events = json!({"type": "comment"});

    refused(
        run(&workspace, &new_reader, list_comments, &comments),
        "not_found",
    );
    workspace.move_task("ENG-1", "OPS");
    human(
        &workspace,
        reply_to_comment,
        &json!({"comment": comment.id, "body": "After it"}),
    );

    let listed = run(&workspace, &new_reader, list_comments, &comments).unwrap();
    let events_of = |sender: &Sender| run(&workspace, sender, list_events, &events).unwrap().items;
    let of_new_reader = events_of(&new_reader);

    assert_eq!(listed.items.len(), 2);
    assert_eq!(listed.items[0].body, "Before the move");
    assert_eq!(listed.items[0].task.key, "OPS-1");
    assert_eq!(of_new_reader.len(), 2);
    assert_eq!(json!(of_new_reader[0].lanes), json!([{"hidden": true}]));
    assert_eq!(
        json!(of_new_reader[1].lanes),
        json!([{"id": listed_lane(&workspace)}])
    );

    refused(
        run(&workspace, &old_reader, list_comments, &comments),
        "not_found",
    );
    refused(
        run(
            &workspace,
            &old_reader,
            edit_comment,
            &json!({"comment": comment.id, "body": "New"}),
        ),
        "not_found",
    );
    assert_eq!(events_of(&old_reader), []);
    explain(&workspace);
}

fn listed_lane(workspace: &TestWorkspace) -> uuid::Uuid {
    human(workspace, show_task, &json!({"task": "OPS-1"}))
        .lane
        .id
}

#[test]
fn an_archived_lane_refuses_a_new_comment_and_still_shows_the_old_ones() {
    let workspace = with_task();
    let comment = add(&workspace, &workspace.human(), "Text");
    let done = with_version(&workspace, "ENG-1", json!({"status_type": "done"}));

    full(human(&workspace, set_task_status, &done));
    // A closed task still accepts comments.
    reply(&workspace, &comment, "Thanks");
    human(&workspace, archive_lane, &json!({"lane": "ENG"}));

    let greg = workspace.human();
    let of_comment = json!({"comment": comment.id, "body": "New"});

    refused(
        run(
            &workspace,
            &greg,
            add_comment,
            &json!({"task": "ENG-1", "body": "New"}),
        ),
        "archived",
    );
    refused(
        run(&workspace, &greg, reply_to_comment, &of_comment),
        "archived",
    );
    refused(
        run(&workspace, &greg, edit_comment, &of_comment),
        "archived",
    );
    assert_eq!(list(&workspace, &json!({"task": "ENG-1"})).items.len(), 2);
}

#[test]
fn the_stored_events_of_a_comment_keep_their_form() {
    let workspace = with_task();
    let comment = add(&workspace, &workspace.human(), "Old");

    human(
        &workspace,
        edit_comment,
        &json!({"comment": comment.id, "body": "New"}),
    );

    let now = NOW.unix_millis();
    let new = |value: Value| json!({"old": null, "new": value});

    assert_eq!(
        serde_json::from_str::<Value>(&stored_changes(&workspace, "comment.added")).unwrap(),
        json!({
            "task": new(json!(comment.task.id)),
            "parent": new(Value::Null),
            "body": new("Old".into()),
            "author": new(json!(comment.author.id)),
            "origin": new("internal".into()),
            "created_at": new(now.into()),
        })
    );
    assert_eq!(
        serde_json::from_str::<Value>(&stored_changes(&workspace, "comment.edited")).unwrap(),
        json!({
            "body": {"old": "Old", "new": "New"},
            "edited_at": new(now.into()),
        })
    );
}
