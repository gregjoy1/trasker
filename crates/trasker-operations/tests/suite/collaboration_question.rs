//! The questions on a task.

use std::{sync::Barrier, thread};

use serde_json::{Value, json};
use trasker_domain::{
    Name, Timestamp,
    access::{Handle, Level, Scope},
};
use trasker_operations::{
    Context, RandomIdentifiers, Sender, SystemClock,
    collaboration::{
        ReplyToQuestion, accept_reply, add_comment, ask_question, edit_comment, list_comments,
        list_questions, reply_to_comment, reply_to_question, show_question, withdraw_question,
    },
    events::list_events,
    summary::show_summary,
    work::{create_task, next_task, set_task_status, show_task, take_task},
};
use trasker_protocol::{
    ErrorBody, ErrorClass, Origin, Page, Question, QuestionRow, QuestionState, TaskOrKey,
};

use crate::{
    common::{
        NOW, TestWorkspace, all_events, full, human, read, refused, run, run_with_request_id,
        stored_changes, types, with_version,
    },
    history::assert_events_explain,
};

/// The task `ENG-1`, and an agent that can work on it.
fn with_task() -> TestWorkspace {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));
    add_task(&workspace);

    workspace
}

fn add_task(workspace: &TestWorkspace) {
    human(
        workspace,
        create_task,
        &json!({"lane": "ENG", "title": "Fix login"}),
    );
}

fn ask_on(workspace: &TestWorkspace, sender: &Sender, task: &str, to: &str) -> Question {
    run(
        workspace,
        sender,
        ask_question,
        &json!({"task": task, "asked_actor": to, "body": "7 or 30 days?"}),
    )
    .unwrap()
}

/// The agent asks `greg`.
fn ask(workspace: &TestWorkspace) -> Question {
    ask_on(workspace, &workspace.agent(), "ENG-1", "greg")
}

fn reply(workspace: &TestWorkspace, sender: &Sender, question: &Question, body: &str) -> Question {
    run(
        workspace,
        sender,
        reply_to_question,
        &json!({"question": question.row.id, "body": body}),
    )
    .unwrap()
}

fn list(workspace: &TestWorkspace, sender: &Sender, request: &Value) -> Page<QuestionRow> {
    run(workspace, sender, list_questions, request).unwrap()
}

fn ids(questions: &[QuestionRow]) -> Vec<uuid::Uuid> {
    questions.iter().map(|question| question.id).collect()
}

fn in_session(sender: &Sender, session: Option<&str>) -> Sender {
    Sender {
        session: session.map(|name| Name::new(name).unwrap()),
        ..sender.clone()
    }
}

/// A third actor that can comment on all tasks.
fn add_third(workspace: &TestWorkspace) -> Sender {
    let (id, sender) = workspace.add_actor("anna", "human", &json!({}));

    workspace.give(id, Level::Comment, Scope::Workspace);

    sender
}

fn close(workspace: &TestWorkspace, task: &str) {
    let done = with_version(workspace, task, json!({"status_type": "done"}));

    full(human(workspace, set_task_status, &done));
}

fn explain(workspace: &TestWorkspace) {
    assert_events_explain(&workspace.test.store, &[].into());
}

fn later(seconds: i64) -> Timestamp {
    Timestamp::from_unix_millis(NOW.unix_millis() + seconds * 1_000)
}

#[test]
fn a_question_is_a_top_level_comment_to_one_actor_from_one_session() {
    let workspace = with_task();
    let agent = in_session(&workspace.agent(), Some("build-1"));
    let question = ask_on(&workspace, &agent, "ENG-1", "greg");
    let row = &question.row;

    assert_eq!(row.task.key, "ENG-1");
    assert_eq!(row.state, QuestionState::Open);
    assert_eq!(row.body, "7 or 30 days?");
    assert_eq!(row.author.handle, "agent");
    assert_eq!(row.asked_actor.handle, "greg");
    assert_eq!(row.session.as_deref(), Some("build-1"));
    assert_eq!(row.last_reply, None);
    assert_eq!(row.origin, Origin::Internal);
    assert_eq!(question.replies, []);

    let replied = reply(&workspace, &workspace.human(), &question, "30");

    assert_eq!(replied.replies.len(), 1);
    assert_eq!(replied.replies[0].body, "30");

    let shown = human(
        &workspace,
        show_question,
        &json!({"question": question.row.id}),
    );

    assert_eq!(shown.replies, replied.replies);

    let comments = human(&workspace, list_comments, &json!({"task": "ENG-1"})).items;

    assert_eq!(comments.len(), 2);
    assert_eq!(comments[0].id, question.row.id);
    assert_eq!(comments[0].parent, None);
    assert_eq!(
        comments[0].question.as_ref().unwrap().asked_actor.handle,
        "greg"
    );
    assert_eq!(comments[1].parent.as_ref().unwrap().id, question.row.id);
    assert_eq!(comments[1].question, None);
    explain(&workspace);
}

#[test]
fn the_asked_actor_must_be_able_to_reply() {
    let workspace = with_task();
    let (reader, _) = workspace.add_actor("reader", "agent", &json!({}));
    let (_, _) = workspace.add_actor("gone", "human", &json!({}));
    let ask = |to: &str| {
        run(
            &workspace,
            &workspace.agent(),
            ask_question,
            &json!({"task": "ENG-1", "asked_actor": to, "body": "Why?"}),
        )
    };

    workspace.give(reader, Level::Read, workspace.lane_scope("ENG"));
    workspace.deactivate("gone");

    let events = all_events(&workspace).len();

    for actor in ["reader", "gone", "system"] {
        let error = refused(ask(actor), "actor_lacks_access");

        assert_eq!(error.class, ErrorClass::Refused);
        assert_eq!(error.details["actor"]["handle"], actor);
        assert_eq!(error.details["level"], "comment");
        assert_eq!(error.details["lane"], "ENG");
        assert!(error.message.contains("the level comment"), "{error:?}");
    }

    assert_eq!(
        refused(ask("agent"), "question_to_self").class,
        ErrorClass::Refused
    );
    assert_eq!(
        refused(ask("nobody"), "not_found").details["object"],
        "actor"
    );
    assert_eq!(all_events(&workspace).len(), events);

    workspace.give(reader, Level::Comment, workspace.lane_scope("ENG"));
    ask("reader").unwrap();
}

#[test]
fn a_question_stays_open_after_the_asked_actor_is_deactivated() {
    let workspace = with_task();
    let anna = add_third(&workspace);
    let agent = workspace.agent();
    let question = ask_on(&workspace, &agent, "ENG-1", "anna");
    let events = all_events(&workspace).len();

    workspace.deactivate("anna");

    // Only the event of the actor.
    assert_eq!(all_events(&workspace).len(), events + 1);
    assert_eq!(
        list(&workspace, &agent, &json!({})).items,
        std::slice::from_ref(&question.row)
    );
    refused(
        run(
            &workspace,
            &anna,
            reply_to_question,
            &json!({"question": question.row.id, "body": "30"}),
        ),
        "token_invalid",
    );
    // A different actor can still reply.
    let replied = reply(&workspace, &workspace.human(), &question, "30");

    assert_eq!(replied.replies.len(), 1);
    explain(&workspace);
}

#[test]
fn it_is_the_turn_of_each_side_if_a_different_actor_wrote_last() {
    let workspace = with_task();
    let [agent, greg, anna] = [workspace.agent(), workspace.human(), add_third(&workspace)];
    let question = ask(&workspace);
    let turns = || {
        [&agent, &greg, &anna].map(|sender| {
            let shown = json!({"question": question.row.id});
            let shown = run(&workspace, sender, show_question, &shown).unwrap();
            let listed = list(&workspace, sender, &json!({"my_turn": true}));

            // The query and the rule agree.
            assert_eq!(!listed.items.is_empty(), shown.row.is_my_turn);

            // The summary has its own query.
            let summary = run(&workspace, sender, show_summary, &json!({})).unwrap();

            assert_eq!(
                !summary.attention.questions.items.is_empty(),
                shown.row.is_my_turn
            );

            shown.row.is_my_turn
        })
    };

    assert_eq!(turns(), [false, true, false]);

    for (sender, handle, expected) in [
        (&greg, "greg", [true, false, false]),
        (&agent, "agent", [false, true, false]),
        (&anna, "anna", [true, true, false]),
        (&agent, "agent", [false, true, false]),
    ] {
        let replied = reply(&workspace, sender, &question, "Text");
        let last = replied.row.last_reply.unwrap();

        assert_eq!(last.author.handle, handle);
        assert_eq!(last.id, replied.replies.last().unwrap().id);
        assert_eq!(turns(), expected, "{handle} wrote last");
    }

    explain(&workspace);
}

#[test]
fn a_reply_with_the_command_for_comments_also_replies_to_the_question() {
    let workspace = with_task();
    let question = ask(&workspace);
    let first = human(
        &workspace,
        reply_to_comment,
        &json!({"comment": question.row.id, "body": "30"}),
    );
    // A reply to a reply belongs to the same question.
    let second = run(
        &workspace,
        &workspace.agent(),
        reply_to_comment,
        &json!({"comment": first.id, "body": "Sure?"}),
    )
    .unwrap();
    let shown = human(
        &workspace,
        show_question,
        &json!({"question": question.row.id}),
    );

    assert_eq!(shown.replies, [first, second.clone()]);
    assert_eq!(shown.row.last_reply.unwrap().id, second.id);
    explain(&workspace);
}

#[test]
fn an_edit_of_a_question_changes_no_turn() {
    let workspace = with_task();
    let question = ask(&workspace);
    let agent = workspace.agent();

    reply(&workspace, &workspace.human(), &question, "30");
    run(
        &workspace,
        &agent,
        edit_comment,
        &json!({"comment": question.row.id, "body": "7 or 31 days?"}),
    )
    .unwrap();

    let listed = list(&workspace, &agent, &json!({})).items.remove(0);

    assert_eq!(listed.body, "7 or 31 days?");
    assert!(listed.edited_at.is_some());
    assert!(listed.is_my_turn);
    explain(&workspace);
}

#[test]
fn a_comment_that_asks_nothing_is_not_a_question() {
    let workspace = with_task();
    let comment = human(
        &workspace,
        add_comment,
        &json!({"task": "ENG-1", "body": "Text"}),
    );
    let question = ask(&workspace);
    let replied = reply(&workspace, &workspace.human(), &question, "30");

    for id in [comment.id, replied.replies[0].id] {
        let shown = json!({"question": id});
        let error = refused(
            run(&workspace, &workspace.human(), show_question, &shown),
            "not_found",
        );

        assert_eq!(error.details["object"], "question");
        refused(
            run(
                &workspace,
                &workspace.human(),
                reply_to_question,
                &json!({"question": id, "body": "Text"}),
            ),
            "not_found",
        );
    }
}

#[test]
fn the_list_has_the_open_questions_to_and_from_the_caller_on_open_tasks() {
    let mut workspace = with_task();
    let anna = add_third(&workspace);
    let [agent, greg] = [workspace.agent(), workspace.human()];

    for _ in 0..2 {
        add_task(&workspace);
    }

    // The order of the times is not the order of the identifiers.
    workspace.set_time(later(30));

    let newest = ask_on(&workspace, &agent, "ENG-1", "greg").row.id;

    workspace.set_time(later(10));

    let oldest = ask_on(&workspace, &greg, "ENG-2", "agent").row.id;

    workspace.set_time(later(20));

    let to_anna = ask_on(&workspace, &agent, "ENG-1", "anna").row.id;
    let on_closed = ask_on(&workspace, &agent, "ENG-3", "greg").row.id;

    close(&workspace, "ENG-3");

    let listed = |sender: &Sender, request: Value| ids(&list(&workspace, sender, &request).items);

    assert_eq!(listed(&agent, json!({})), [oldest, to_anna, newest]);
    assert_eq!(listed(&greg, json!({})), [oldest, newest]);
    assert_eq!(listed(&anna, json!({})), [to_anna]);
    assert_eq!(listed(&agent, json!({"task": "ENG-1"})), [to_anna, newest]);
    assert_eq!(listed(&agent, json!({"my_turn": true})), [oldest]);
    assert_eq!(list(&workspace, &greg, &json!({"task": "ENG-3"})).items, []);

    // The question stays open, so it is in the list again with its task.
    let open = with_version(&workspace, "ENG-3", json!({"status_type": "todo"}));

    full(human(&workspace, set_task_status, &open));
    assert_eq!(listed(&greg, json!({"task": "ENG-3"})), [on_closed]);

    let first = list(&workspace, &agent, &json!({"limit": 2}));
    let after = first.next_cursor.unwrap();
    let second = list(&workspace, &agent, &json!({"limit": 2, "after": after}));

    assert_eq!(ids(&first.items), [oldest, to_anna]);
    assert_eq!(ids(&second.items), [on_closed, newest]);
    assert_eq!(second.next_cursor, None);
    // A cursor belongs to one list.
    refused(
        run(
            &workspace,
            &agent,
            list_questions,
            &json!({"my_turn": true, "after": after}),
        ),
        "cursor_mismatch",
    );
}

#[test]
fn a_session_finds_only_the_questions_that_it_asked() {
    let workspace = with_task();
    let agent = workspace.agent();
    let [first, second, without] =
        [Some("build-1"), Some("build-2"), None].map(|name| in_session(&agent, name));
    let of_first = ask_on(&workspace, &first, "ENG-1", "greg").row.id;

    ask_on(&workspace, &second, "ENG-1", "greg");
    ask_on(&workspace, &without, "ENG-1", "greg");
    // A different actor can have a session with the same name.
    let greg = in_session(&workspace.human(), Some("build-1"));

    ask_on(&workspace, &greg, "ENG-1", "agent");

    let mine = list(&workspace, &agent, &json!({"session": "build-1"}));

    assert_eq!(ids(&mine.items), [of_first]);
    assert_eq!(list(&workspace, &agent, &json!({})).items.len(), 4);
}

#[test]
fn a_question_on_a_moved_task_needs_the_new_lane() {
    let workspace = with_task();
    let question = ask(&workspace);
    let agent = workspace.agent();
    let events = json!({"type": "question"});

    workspace.add_lane("OPS");
    workspace.move_task("ENG-1", "OPS");

    assert_eq!(list(&workspace, &agent, &json!({})).items, []);
    refused(
        run(
            &workspace,
            &agent,
            show_question,
            &json!({"question": question.row.id}),
        ),
        "not_found",
    );
    assert_eq!(
        run(&workspace, &agent, list_events, &events).unwrap().items,
        []
    );

    let of_greg = list(&workspace, &workspace.human(), &json!({})).items;

    assert_eq!(of_greg[0].task.key, "OPS-1");
}

#[test]
fn an_open_question_does_not_stop_next_and_the_full_task_shows_it() {
    let workspace = with_task();
    let anna = add_third(&workspace);
    let question = ask(&workspace);
    let agent = workspace.agent();
    let TaskOrKey::Task(taken) = run(&workspace, &agent, next_task, &json!({}))
        .unwrap()
        .task
        .unwrap()
    else {
        unreachable!("the agent can read the task")
    };

    assert_eq!(taken.key, "ENG-1");
    assert_eq!(taken.open_questions, std::slice::from_ref(&question.row));

    // The task shows the questions of all actors.
    let shown = run(&workspace, &anna, show_task, &json!({"task": "ENG-1"})).unwrap();

    assert_eq!(ids(&shown.open_questions), [question.row.id]);
    assert!(!shown.open_questions[0].is_my_turn);
    assert_eq!(shown.comment_count, 1);

    add_task(&workspace);

    let second = ask_on(&workspace, &agent, "ENG-2", "greg");
    let taken = human(&workspace, take_task, &json!({"task": "ENG-2"}));
    let taken = full(taken);

    assert_eq!(ids(&taken.open_questions), [second.row.id]);
    assert!(taken.open_questions[0].is_my_turn);
}

#[test]
fn a_question_and_its_reply_change_no_version_and_can_be_external() {
    let workspace = with_task();
    let show = || human(&workspace, show_task, &json!({"task": "ENG-1"}));
    let before = show();
    let question = human(
        &workspace,
        ask_question,
        &json!({"task": "ENG-1", "asked_actor": "agent", "body": "A mail", "origin": "external"}),
    );
    let replied = human(
        &workspace,
        reply_to_question,
        &json!({"question": question.row.id, "body": "A mail", "origin": "external"}),
    );
    let after = show();

    assert_eq!(question.row.origin, Origin::External);
    assert_eq!(replied.replies[0].origin, Origin::External);
    assert_eq!(after.version, before.version);
    assert_eq!(after.updated_at, before.updated_at);
    assert_eq!(after.comment_count, 2);
}

#[test]
fn the_question_is_the_subject_of_its_events() {
    let workspace = with_task();
    let agent = in_session(&workspace.agent(), Some("build-1"));
    let question = ask_on(&workspace, &agent, "ENG-1", "greg");
    let greg = workspace.human();
    let first = reply(&workspace, &greg, &question, "30").replies[0].clone();
    let second = reply(&workspace, &agent, &question, "Sure?").replies[1].clone();
    let events = human(
        &workspace,
        list_events,
        &json!({"type": ["comment", "question"]}),
    )
    .items;

    assert_eq!(
        types(&events),
        [
            "question.asked",
            "comment.added",
            "question.replied",
            "comment.added",
            "question.replied"
        ]
    );

    let subjects: Vec<_> = events.iter().map(|event| event.subject.id).collect();
    let id = question.row.id;

    assert_eq!(subjects, [id, first.id, id, second.id, id]);

    let new = |field: &str| events[0].changes[field].new.clone();

    assert_eq!(new("task"), json!({"id": question.row.task.id}));
    assert_eq!(new("parent"), Value::Null);
    assert_eq!(new("body"), "7 or 30 days?");
    assert_eq!(new("author"), json!({"id": question.row.author.id}));
    assert_eq!(new("origin"), "internal");
    assert_eq!(new("created_at"), question.row.created_at);
    assert_eq!(
        new("asked_actor"),
        json!({"id": question.row.asked_actor.id})
    );
    assert_eq!(new("session"), "build-1");
    assert_eq!(new("state"), "open");

    let last_reply = |event: usize| json!(events[event].changes["last_reply"]);

    assert_eq!(last_reply(2), json!({"old": null, "new": {"id": first.id}}));
    assert_eq!(
        last_reply(4),
        json!({"old": {"id": first.id}, "new": {"id": second.id}})
    );
}

#[test]
fn the_stored_events_of_a_question_keep_their_form() {
    let workspace = with_task();
    let question = ask(&workspace);
    let replied = reply(&workspace, &workspace.human(), &question, "30");
    let new = |value: Value| json!({"old": null, "new": value});
    let stored = |event_type: &str| {
        serde_json::from_str::<Value>(&stored_changes(&workspace, event_type)).unwrap()
    };

    assert_eq!(
        stored("question.asked"),
        json!({
            "task": new(json!(question.row.task.id)),
            "parent": new(Value::Null),
            "body": new("7 or 30 days?".into()),
            "author": new(json!(question.row.author.id)),
            "origin": new("internal".into()),
            "created_at": new(NOW.unix_millis().into()),
            "asked_actor": new(json!(question.row.asked_actor.id)),
            "session": new("worker 1".into()),
            "state": new("open".into()),
        })
    );
    assert_eq!(
        stored("question.replied"),
        json!({"last_reply": new(json!(replied.replies[0].id))})
    );
}

#[test]
fn a_question_and_its_reply_mention_tasks_and_actors() {
    let workspace = with_task();
    let greg = workspace.human();

    for _ in 0..2 {
        add_task(&workspace);
    }

    // The replay finds the end of a command from its `request_id`.
    let question = run_with_request_id(
        &workspace,
        &greg,
        ask_question,
        &json!({"task": "ENG-1", "asked_actor": "agent", "body": "As in #ENG-2 @greg"}),
    )
    .unwrap();

    run_with_request_id(
        &workspace,
        &greg,
        reply_to_question,
        &json!({"question": question.row.id, "body": "Or #ENG-3 @agent"}),
    )
    .unwrap();

    let events = human(
        &workspace,
        list_events,
        &json!({"type": ["comment", "question", "relation"]}),
    )
    .items;

    assert_eq!(
        types(&events),
        [
            "question.asked",
            "comment.mentioned",
            "relation.added",
            "comment.added",
            "comment.mentioned",
            "relation.added",
            "question.replied"
        ]
    );
    assert_eq!(events[1].subject.id, question.row.id);
    explain(&workspace);
}

fn reply_by_key(
    workspace: &TestWorkspace,
    sender: &Sender,
    task: &str,
) -> Result<Question, ErrorBody> {
    let request = json!({"question": task, "body": "30"});

    run(workspace, sender, reply_to_question, &request)
}

#[test]
fn a_task_key_names_the_only_open_question_to_or_from_the_caller() {
    let workspace = with_task();
    let anna = add_third(&workspace);
    let [agent, greg] = [workspace.agent(), workspace.human()];
    let ambiguous = |sender: &Sender| {
        let error = refused(
            reply_by_key(&workspace, sender, "ENG-1"),
            "question_ambiguous",
        );

        assert_eq!(error.class, ErrorClass::Invalid);
        assert_eq!(error.details["task"], "ENG-1");

        error.details["questions"].clone()
    };

    assert_eq!(ambiguous(&greg), json!([]));

    let first = ask(&workspace);

    for sender in [&greg, &agent] {
        let replied = reply_by_key(&workspace, sender, "ENG-1").unwrap();

        assert_eq!(replied.row.id, first.row.id);
    }

    // The question of others is not the one of the caller.
    assert_eq!(ambiguous(&anna), json!([]));

    let second = ask_on(&workspace, &agent, "ENG-1", "anna");

    assert_eq!(
        reply_by_key(&workspace, &anna, "ENG-1").unwrap().row.id,
        second.row.id
    );

    let events = all_events(&workspace).len();
    let both = ambiguous(&agent);

    assert_eq!(both[0]["id"], json!(first.row.id));
    assert_eq!(both[0]["asked_actor"]["handle"], "greg");
    assert_eq!(both[0]["body"], "7 or 30 days?");
    assert_eq!(both[1]["id"], json!(second.row.id));
    assert_eq!(all_events(&workspace).len(), events);

    close(&workspace, "ENG-1");
    assert_eq!(ambiguous(&greg), json!([]));
    refused(reply_by_key(&workspace, &greg, "ENG-9"), "not_found");
}

fn accept(
    workspace: &TestWorkspace,
    sender: &Sender,
    question: &Question,
    reply: usize,
    replace: bool,
) -> Result<Question, ErrorBody> {
    let request = json!({
        "question": question.row.id,
        "reply": question.replies[reply].id,
        "replace": replace,
    });

    run_with_request_id(workspace, sender, accept_reply, &request)
}

/// A question of the agent to `greg` with three replies: of `greg`, of the agent
/// and of `anna`.
fn with_replies(workspace: &TestWorkspace) -> (Question, Sender) {
    let anna = add_third(workspace);
    let question = ask(workspace);

    reply(workspace, &workspace.human(), &question, "30");
    reply(workspace, &workspace.agent(), &question, "Sure?");

    (reply(workspace, &anna, &question, "7"), anna)
}

fn answer(question: &Question) -> Option<uuid::Uuid> {
    question.row.answer.map(|answer| answer.id)
}

/// The changes of the newest event, which must have this type.
fn newest_changes(workspace: &TestWorkspace, event_type: &str, question: &Question) -> Value {
    let events = json!({"newest_first": true, "limit": 1});
    let event = human(workspace, list_events, &events).items.remove(0);

    assert_eq!(event.event_type, event_type);
    assert_eq!(event.subject.id, question.row.id);

    json!(event.changes)
}

#[test]
fn the_asker_and_the_asked_actor_can_accept_a_reply() {
    let workspace = with_task();
    let (question, _) = with_replies(&workspace);

    // Each reply can be the answer, also one of a third actor.
    for (sender, number) in [(workspace.agent(), 0), (workspace.human(), 2)] {
        let new = ask(&workspace);
        let new = (0..3).fold(new, |new, _| {
            reply(&workspace, &workspace.human(), &new, "Text")
        });
        let answered = accept(&workspace, &sender, &new, number, false).unwrap();

        assert_eq!(answered.row.state, QuestionState::Answered);
        assert_eq!(answer(&answered), Some(new.replies[number].id));
        assert!(!answered.row.is_my_turn);
        assert_eq!(
            newest_changes(&workspace, "question.answered", &new),
            json!({
                "answer": {"old": null, "new": {"id": new.replies[number].id}},
                "state": {"old": "open", "new": "answered"},
            })
        );
    }

    // Only the open question is still in the list and in the task.
    let shown = human(&workspace, show_task, &json!({"task": "ENG-1"}));

    assert_eq!(ids(&shown.open_questions), [question.row.id]);
    assert_eq!(
        ids(&list(&workspace, &workspace.agent(), &json!({})).items),
        [question.row.id]
    );
    explain(&workspace);
}

#[test]
fn no_other_actor_can_accept_a_reply_also_not_an_admin() {
    let workspace = with_task();
    let anna = add_third(&workspace);
    let id = workspace.actor(&Handle::new("anna").unwrap());
    let question = reply(&workspace, &workspace.human(), &ask(&workspace), "30");

    workspace.give(id, Level::Admin, Scope::Workspace);

    let events = all_events(&workspace);
    let error = refused(
        accept(&workspace, &anna, &question, 0, false),
        "question_of_others",
    );

    assert_eq!(error.class, ErrorClass::Refused);
    assert_eq!(error.details["question"], json!(question.row.id));
    refused(
        run(
            &workspace,
            &anna,
            reply_to_question,
            &json!({"question": question.row.id, "body": "7", "accept": true}),
        ),
        "question_of_others",
    );
    assert_eq!(all_events(&workspace), events);
}

#[test]
fn a_reply_can_accept_itself_in_one_command() {
    let workspace = with_task();
    let question = ask(&workspace);
    let answered = run_with_request_id(
        &workspace,
        &workspace.human(),
        reply_to_question,
        &json!({"question": "ENG-1", "body": "30 @agent", "accept": true}),
    )
    .unwrap();

    assert_eq!(answered.row.id, question.row.id);
    assert_eq!(answered.row.state, QuestionState::Answered);
    assert_eq!(answer(&answered), Some(answered.replies[0].id));

    let events = human(
        &workspace,
        list_events,
        &json!({"type": ["comment", "question"]}),
    )
    .items;

    assert_eq!(
        types(&events)[1..],
        [
            "comment.added",
            "comment.mentioned",
            "question.replied",
            "question.answered"
        ]
    );
    assert!(events[1].request_id.is_some());
    assert!(
        events[1..]
            .iter()
            .all(|event| event.request_id == events[1].request_id)
    );
    explain(&workspace);
}

#[test]
fn a_reply_that_cannot_become_the_answer_is_not_saved() {
    let workspace = with_task();
    let greg = workspace.human();
    let question = reply(&workspace, &greg, &ask(&workspace), "30");

    accept(&workspace, &greg, &question, 0, false).unwrap();

    let events = all_events(&workspace);
    let again = |values: Value| {
        let mut request = json!({"question": question.row.id, "body": "31", "accept": true});

        request
            .as_object_mut()
            .unwrap()
            .extend(values.as_object().unwrap().clone());

        run_with_request_id(&workspace, &greg, reply_to_question, &request)
    };

    refused(again(json!({})), "question_closed");
    assert_eq!(all_events(&workspace), events);

    let replaced = again(json!({"replace": true})).unwrap();

    assert_eq!(answer(&replaced), Some(replaced.replies[1].id));
    explain(&workspace);
}

#[test]
fn a_reply_replaces_an_answer_only_if_it_becomes_the_answer() {
    let request = json!({"question": "ENG-1", "body": "30", "replace": true});

    assert_eq!(
        read::<ReplyToQuestion>(&request).unwrap_err().fields(),
        ["replace"].into()
    );
}

#[test]
fn a_different_answer_needs_replace_and_the_event_has_both() {
    let workspace = with_task();
    let (question, _) = with_replies(&workspace);
    let [agent, greg] = [workspace.agent(), workspace.human()];
    let [first, second] = [question.replies[0].id, question.replies[1].id];

    accept(&workspace, &agent, &question, 0, false).unwrap();

    let events = all_events(&workspace);

    // Also for the same reply.
    for reply in [0, 1] {
        let error = refused(
            accept(&workspace, &greg, &question, reply, false),
            "question_closed",
        );

        assert_eq!(error.class, ErrorClass::Refused);
        assert_eq!(error.details["question"], json!(question.row.id));
        assert_eq!(error.details["state"], "answered");
        assert_eq!(error.details["answer"], json!({"id": first}));
        assert!(error.message.contains("--replace"), "{error:?}");
    }

    let same = accept(&workspace, &greg, &question, 0, true).unwrap();

    assert_eq!(answer(&same), Some(first));
    assert_eq!(all_events(&workspace), events);

    let replaced = accept(&workspace, &greg, &question, 1, true).unwrap();

    assert_eq!(replaced.row.state, QuestionState::Answered);
    assert_eq!(answer(&replaced), Some(second));
    assert_eq!(
        newest_changes(&workspace, "question.answered", &question),
        json!({"answer": {"old": {"id": first}, "new": {"id": second}}})
    );

    // An answered question still accepts replies, and it is the turn of no one.
    let replied = reply(&workspace, &agent, &question, "Thanks");

    assert_eq!(replied.row.state, QuestionState::Answered);
    assert_eq!(answer(&replied), Some(second));
    assert_eq!(list(&workspace, &greg, &json!({})).items, []);
    explain(&workspace);
}

#[test]
fn only_a_reply_to_the_question_can_be_its_answer() {
    let workspace = with_task();
    let greg = workspace.human();
    let anna = add_third(&workspace);
    let other = reply(&workspace, &greg, &ask(&workspace), "30");
    let question = ask(&workspace);
    let missing = uuid::Uuid::from_u128(1);

    for id in [question.row.id, other.replies[0].id, missing] {
        let request = json!({"question": question.row.id, "reply": id});

        // An actor that cannot accept also learns nothing about the comment.
        for sender in [&greg, &anna] {
            let error = refused(run(&workspace, sender, accept_reply, &request), "not_found");

            assert_eq!(error.details["object"], "reply");
            assert_eq!(error.details["name"], json!(id));
        }
    }
}

/// Only an answer that is still accepted must keep its text.
#[test]
fn the_accepted_answer_cannot_be_edited_until_a_different_one_replaces_it() {
    let workspace = with_task();
    let (question, _) = with_replies(&workspace);
    let greg = workspace.human();
    let edit = |sender: &Sender, comment: uuid::Uuid, body: &str| {
        run(
            &workspace,
            sender,
            edit_comment,
            &json!({"comment": comment, "body": body}),
        )
    };
    let first = question.replies[0].id;

    accept(&workspace, &greg, &question, 0, false).unwrap();

    let events = all_events(&workspace);

    for body in ["31", "30"] {
        let error = refused(edit(&greg, first, body), "answer_accepted");

        assert_eq!(error.class, ErrorClass::Refused);
        assert_eq!(error.details["comment"], json!(first));
        assert_eq!(error.details["question"], json!(question.row.id));
    }

    refused(edit(&workspace.agent(), first, "31"), "not_author");
    assert_eq!(all_events(&workspace), events);
    // The other replies and the question are not the answer.
    edit(&workspace.agent(), question.replies[1].id, "Really?").unwrap();
    edit(&workspace.agent(), question.row.id, "7 or 31 days?").unwrap();

    accept(&workspace, &greg, &question, 1, true).unwrap();
    assert_eq!(edit(&greg, first, "31").unwrap().body, "31");
    refused(
        edit(&workspace.agent(), question.replies[1].id, "No"),
        "answer_accepted",
    );
    explain(&workspace);
}

#[test]
fn two_parallel_accepts_give_one_answer_and_one_refusal() {
    let workspace = with_task();
    let (question, _) = with_replies(&workspace);
    let store = &workspace.test.store;
    let artifacts = &workspace.test.artifacts;
    let start = Barrier::new(2);
    let results: Vec<_> = thread::scope(|scope| {
        let workers: Vec<_> = [(workspace.agent(), 0), (workspace.human(), 1)]
            .into_iter()
            .map(|(sender, reply)| {
                let start = &start;
                let request =
                    json!({"question": question.row.id, "reply": question.replies[reply].id});

                scope.spawn(move || {
                    let context = Context {
                        store,
                        clock: &SystemClock,
                        ids: &RandomIdentifiers,
                        artifacts,
                    };
                    let request = read(&request).unwrap();

                    start.wait();
                    accept_reply(context, &sender, request)
                        .result
                        .map(|question| answer(&question))
                        .map_err(|error| error.body().code)
                })
            })
            .collect();

        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect()
    });
    let answers: Vec<_> = results
        .iter()
        .filter_map(|result| result.as_ref().ok())
        .collect();
    let shown = human(
        &workspace,
        show_question,
        &json!({"question": question.row.id}),
    );

    assert_eq!(answers, [&answer(&shown)]);
    assert!(
        results.contains(&Err("question_closed".to_owned())),
        "{results:?}"
    );
    assert_eq!(
        types(&human(&workspace, list_events, &json!({"type": "question"})).items)
            .iter()
            .filter(|event_type| **event_type == "question.answered")
            .count(),
        1
    );
}

fn withdraw(
    workspace: &TestWorkspace,
    sender: &Sender,
    question: &Question,
) -> Result<Question, ErrorBody> {
    let request = json!({"question": question.row.id});

    run_with_request_id(workspace, sender, withdraw_question, &request)
}

#[test]
fn the_asker_and_a_lane_admin_can_withdraw_an_open_question() {
    let workspace = with_task();
    let anna = add_third(&workspace);
    let id = workspace.actor(&Handle::new("anna").unwrap());
    let [agent, greg] = [workspace.agent(), workspace.human()];
    let to_agent = ask_on(&workspace, &greg, "ENG-1", "agent");
    let events = all_events(&workspace);

    // The asked actor has no right of its own.
    for sender in [&agent, &anna] {
        let error = refused(withdraw(&workspace, sender, &to_agent), "access_denied");

        assert_eq!(error.details["level"], "admin");
        assert_eq!(error.details["scope"]["key"], "ENG");
    }

    assert_eq!(all_events(&workspace), events);
    workspace.give(id, Level::Admin, workspace.lane_scope("ENG"));

    let to_greg = ask(&workspace);

    for (sender, question) in [(&anna, &to_agent), (&agent, &to_greg)] {
        let withdrawn = withdraw(&workspace, sender, question).unwrap();

        assert_eq!(withdrawn.row.state, QuestionState::Withdrawn);
        assert_eq!(answer(&withdrawn), None);
        assert_eq!(
            newest_changes(&workspace, "question.withdrawn", question),
            json!({"state": {"old": "open", "new": "withdrawn"}})
        );
    }

    assert_eq!(list(&workspace, &greg, &json!({})).items, []);
    explain(&workspace);
}

#[test]
fn the_asker_can_withdraw_its_question_after_the_asked_actor_is_deactivated() {
    let workspace = with_task();

    add_third(&workspace);

    let question = ask_on(&workspace, &workspace.agent(), "ENG-1", "anna");

    workspace.deactivate("anna");

    let withdrawn = withdraw(&workspace, &workspace.agent(), &question).unwrap();

    assert_eq!(withdrawn.row.state, QuestionState::Withdrawn);
    explain(&workspace);
}

#[test]
fn a_withdrawn_question_is_final() {
    let workspace = with_task();
    let greg = workspace.human();
    let agent = workspace.agent();
    let question = reply(&workspace, &greg, &ask(&workspace), "30");
    let [id, first] = [question.row.id, question.replies[0].id];

    withdraw(&workspace, &agent, &question).unwrap();

    let events = all_events(&workspace);
    let below = |comment: uuid::Uuid| {
        let request = json!({"comment": comment, "body": "Text"});

        run(&workspace, &greg, reply_to_comment, &request)
    };
    let replied = |values: Value| {
        let mut request = json!({"question": id, "body": "Text"});

        request
            .as_object_mut()
            .unwrap()
            .extend(values.as_object().unwrap().clone());

        run(&workspace, &greg, reply_to_question, &request)
    };
    let edited = json!({"comment": id, "body": "Text"});
    let errors = [
        replied(json!({})).unwrap_err(),
        replied(json!({"accept": true, "replace": true})).unwrap_err(),
        below(id).unwrap_err(),
        below(first).unwrap_err(),
        accept(&workspace, &greg, &question, 0, false).unwrap_err(),
        accept(&workspace, &greg, &question, 0, true).unwrap_err(),
        withdraw(&workspace, &agent, &question).unwrap_err(),
        withdraw(&workspace, &greg, &question).unwrap_err(),
        run(&workspace, &agent, edit_comment, &edited).unwrap_err(),
    ];

    for error in errors {
        assert_eq!(error.code, "question_closed");
        assert_eq!(error.details["question"], json!(id));
        assert_eq!(error.details["state"], "withdrawn");
        assert_eq!(error.details["answer"], Value::Null);
        assert!(!error.message.contains("--replace"), "{error:?}");
    }

    assert_eq!(all_events(&workspace), events);

    // A reply is a comment of its own, so its author can still correct it.
    let edited = json!({"comment": first, "body": "31"});

    assert_eq!(human(&workspace, edit_comment, &edited).body, "31");
    explain(&workspace);
}

#[test]
fn an_answered_question_cannot_be_withdrawn() {
    let workspace = with_task();
    let greg = workspace.human();
    let question = reply(&workspace, &greg, &ask(&workspace), "30");

    accept(&workspace, &greg, &question, 0, false).unwrap();

    let events = all_events(&workspace);

    for sender in [workspace.agent(), greg] {
        let error = refused(withdraw(&workspace, &sender, &question), "question_closed");

        assert_eq!(error.details["state"], "answered");
    }

    assert_eq!(all_events(&workspace), events);
}

#[test]
fn the_stored_events_of_a_closed_question_keep_their_form() {
    let workspace = with_task();
    let greg = workspace.human();
    let question = reply(&workspace, &greg, &ask(&workspace), "30");
    let stored = |event_type: &str| {
        serde_json::from_str::<Value>(&stored_changes(&workspace, event_type)).unwrap()
    };

    accept(&workspace, &greg, &question, 0, false).unwrap();
    withdraw(&workspace, &workspace.agent(), &ask(&workspace)).unwrap();

    assert_eq!(
        stored("question.answered"),
        json!({"answer": {"old": null, "new": question.replies[0].id}})
    );
    assert_eq!(
        stored("question.withdrawn"),
        json!({"state": {"old": "open", "new": "withdrawn"}})
    );
}
