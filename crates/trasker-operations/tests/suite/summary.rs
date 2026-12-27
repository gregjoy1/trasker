//! What an actor sees when it starts to work.

use serde_json::{Value, json};
use trasker_domain::{
    Name, Timestamp,
    access::{Level, Scope},
};
use trasker_operations::{
    Sender,
    collaboration::{
        accept_reply, add_artifact, add_comment, ask_question, edit_comment, list_comments,
        list_questions, reply_to_question, withdraw_question,
    },
    events::list_events,
    flow::{archive_lane, create_status, restore_lane},
    planning::create_project,
    summary::{ShowSummary, show_summary},
    work::{
        add_relation, assign_task, create_task, list_tasks, release_task, remove_relation,
        set_task_metadata, set_task_status, show_task, take_task, update_task,
    },
};
use trasker_protocol::{AttentionReason, AttentionRow, Question, QuestionRow, Summary, TaskRow};
use uuid::Uuid;

use crate::common::{
    NOW, TestWorkspace, all_events, change_store, full, human, read, run, types, with_version,
};

const NONE: [Uuid; 0] = [];

/// The lane `ENG`, and an agent that can work in it.
fn with_lane() -> TestWorkspace {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));

    workspace
}

/// Moves the clock to some seconds after the start.
fn at(workspace: &mut TestWorkspace, seconds: i64) {
    workspace.set_time(Timestamp::from_unix_millis(
        NOW.unix_millis() + seconds * 1_000,
    ));
}

/// The time as a reply gives it. The tests need less than one minute.
fn time(seconds: i64) -> String {
    format!("2027-01-15T08:00:{seconds:02}.000Z")
}

fn add_task(workspace: &TestWorkspace, values: &Value) -> String {
    let mut request = json!({"lane": "ENG", "title": "Fix login"});

    for (field, value) in values.as_object().unwrap() {
        request[field] = value.clone();
    }

    full(human(workspace, create_task, &request)).key
}

fn summary_of(workspace: &TestWorkspace, sender: &Sender, request: &Value) -> Summary {
    run(workspace, sender, show_summary, request).unwrap()
}

fn agent_summary(workspace: &TestWorkspace) -> Summary {
    summary_of(workspace, &workspace.agent(), &json!({}))
}

fn assign(workspace: &TestWorkspace, task: &str, to: &str) {
    human(
        workspace,
        assign_task,
        &json!({"task": task, "assignee": to, "expected_assignee": null}),
    );
}

fn set_status(workspace: &TestWorkspace, task: &str, status_type: &str) {
    let request = with_version(workspace, task, json!({"status_type": status_type}));

    human(workspace, set_task_status, &request);
}

fn take(workspace: &TestWorkspace, sender: &Sender, task: &str) {
    run(workspace, sender, take_task, &json!({"task": task})).unwrap();
}

fn ask(workspace: &TestWorkspace, sender: &Sender, task: &str, to: &str) -> Question {
    run(
        workspace,
        sender,
        ask_question,
        &json!({"task": task, "asked_actor": to, "body": "7 or 30 days?"}),
    )
    .unwrap()
}

fn reply(workspace: &TestWorkspace, sender: &Sender, question: &Question) -> Question {
    run(
        workspace,
        sender,
        reply_to_question,
        &json!({"question": question.row.id, "body": "30"}),
    )
    .unwrap()
}

fn in_session(sender: &Sender, session: &str) -> Sender {
    Sender {
        session: Some(Name::new(session).unwrap()),
        ..sender.clone()
    }
}

/// The keys of the tasks, with the start of each wait.
fn waits(rows: &[AttentionRow<TaskRow>]) -> Vec<(&str, &str)> {
    rows.iter()
        .map(|row| (row.object.key.as_str(), row.waiting_since.as_str()))
        .collect()
}

fn question_ids(rows: &[AttentionRow<QuestionRow>]) -> Vec<Uuid> {
    rows.iter().map(|row| row.object.id).collect()
}

fn reserved(workspace: &TestWorkspace) -> Vec<String> {
    let rows = agent_summary(workspace).attention.reserved_tasks.items;

    rows.into_iter().map(|row| row.object.key).collect()
}

fn reviews(workspace: &TestWorkspace) -> Vec<String> {
    let rows = agent_summary(workspace).attention.reviews.items;

    rows.into_iter().map(|row| row.object.key).collect()
}

fn questions(workspace: &TestWorkspace, sender: &Sender) -> Vec<Uuid> {
    question_ids(
        &summary_of(workspace, sender, &json!({}))
            .attention
            .questions
            .items,
    )
}

#[test]
fn a_question_waits_for_the_actor_whose_turn_it_is() {
    let mut workspace = with_lane();
    let (greg, agent) = (workspace.human(), workspace.agent());

    add_task(&workspace, &json!({}));
    at(&mut workspace, 1);

    let question = ask(&workspace, &agent, "ENG-1", "greg");

    assert_eq!(questions(&workspace, &agent), NONE);

    let waiting = summary_of(&workspace, &greg, &json!({}))
        .attention
        .questions;
    let [row] = waiting.items.as_slice() else {
        unreachable!("{waiting:?}")
    };

    // Only the asked actor sees that it is its turn.
    assert_eq!(
        row.object,
        QuestionRow {
            is_my_turn: true,
            ..question.row.clone()
        }
    );
    assert_eq!(row.reason, AttentionReason::YourTurn);
    assert_eq!(row.waiting_since, time(1));
    assert_eq!(
        row.command,
        format!(
            "trasker question reply {} \"<your reply>\"",
            question.row.id
        )
    );
    assert_eq!(waiting.more, None);

    at(&mut workspace, 2);

    let replied = reply(&workspace, &greg, &question);

    // A second text does not make the wait shorter.
    at(&mut workspace, 3);
    reply(&workspace, &greg, &question);
    assert_eq!(questions(&workspace, &greg), NONE);

    // A different session of the asker finds the reply.
    let new_session = in_session(&agent, "worker 2");
    let waiting = summary_of(&workspace, &new_session, &json!({}))
        .attention
        .questions;
    let [row] = waiting.items.as_slice() else {
        unreachable!("{waiting:?}")
    };
    let last = row.object.last_reply.as_ref().unwrap();

    assert_eq!(row.waiting_since, time(2));
    assert_eq!(
        row.command,
        format!("trasker question accept {} {}", question.row.id, last.id)
    );
    assert_ne!(last.id, replied.replies[0].id);

    // The reply of the asker gives the turn back.
    reply(&workspace, &agent, &question);
    assert_eq!(questions(&workspace, &agent), NONE);
    assert_eq!(questions(&workspace, &greg), [question.row.id]);
}

#[test]
fn a_question_leaves_when_it_or_its_task_closes() {
    let workspace = with_lane();
    let (greg, agent) = (workspace.human(), workspace.agent());

    for _ in 0..3 {
        add_task(&workspace, &json!({}));
    }

    let [answered, withdrawn, on_closed] =
        ["ENG-1", "ENG-2", "ENG-3"].map(|task| ask(&workspace, &agent, task, "greg"));

    assert_eq!(
        questions(&workspace, &greg),
        [&answered, &withdrawn, &on_closed].map(|question| question.row.id)
    );

    set_status(&workspace, "ENG-3", "done");
    run(
        &workspace,
        &agent,
        withdraw_question,
        &json!({"question": withdrawn.row.id}),
    )
    .unwrap();
    assert_eq!(questions(&workspace, &greg), [answered.row.id]);

    let replied = reply(&workspace, &greg, &answered);

    assert_eq!(questions(&workspace, &agent), [answered.row.id]);
    run(
        &workspace,
        &agent,
        accept_reply,
        &json!({"question": answered.row.id, "reply": replied.replies[0].id}),
    )
    .unwrap();
    assert_eq!(questions(&workspace, &agent), NONE);
}

#[test]
fn the_question_with_the_longest_wait_is_first() {
    let mut workspace = with_lane();
    let (greg, agent) = (workspace.human(), workspace.agent());

    add_task(&workspace, &json!({}));

    let old = ask(&workspace, &agent, "ENG-1", "greg");

    at(&mut workspace, 1);

    let new = ask(&workspace, &agent, "ENG-1", "greg");

    at(&mut workspace, 2);
    reply(&workspace, &greg, &old);
    at(&mut workspace, 3);
    reply(&workspace, &agent, &old);

    // The older question waits only since the last text of the agent.
    assert_eq!(questions(&workspace, &greg), [new.row.id, old.row.id]);
}

#[test]
fn a_ready_task_waits_for_the_actor_that_it_is_reserved_for() {
    let mut workspace = with_lane();

    for _ in 0..3 {
        add_task(&workspace, &json!({}));
    }

    at(&mut workspace, 1);
    assign(&workspace, "ENG-2", "agent");
    at(&mut workspace, 2);
    assign(&workspace, "ENG-1", "agent");
    assign(&workspace, "ENG-3", "greg");

    // Other changes do not make a wait shorter.
    at(&mut workspace, 3);
    human(
        &workspace,
        update_task,
        &with_version(&workspace, "ENG-2", json!({"priority": "high"})),
    );
    human(
        &workspace,
        set_task_metadata,
        &json!({"task": "ENG-2", "metadata": {"ci.run": 1}}),
    );

    human(
        &workspace,
        create_status,
        &json!({"lane": "ENG", "name": "Planned", "type": "todo"}),
    );
    human(
        &workspace,
        set_task_status,
        &with_version(&workspace, "ENG-2", json!({"status": "Planned"})),
    );

    let group = agent_summary(&workspace).attention.reserved_tasks;

    assert_eq!(
        waits(&group.items),
        [("ENG-2", time(1).as_str()), ("ENG-1", time(2).as_str())]
    );
    assert_eq!(group.items[0].reason, AttentionReason::ReservedForYou);
    assert_eq!(group.items[0].command, "trasker task take ENG-2");
    assert_eq!(group.more, None);
}

#[test]
fn a_reserved_task_leaves_when_it_is_taken_or_not_ready_or_not_reserved() {
    let mut workspace = with_lane();

    for _ in 0..5 {
        add_task(&workspace, &json!({}));
    }

    for task in ["ENG-1", "ENG-2", "ENG-3", "ENG-4"] {
        assign(&workspace, task, "agent");
    }

    assert_eq!(reserved(&workspace), ["ENG-1", "ENG-2", "ENG-3", "ENG-4"]);
    take(&workspace, &workspace.agent(), "ENG-1");
    set_status(&workspace, "ENG-2", "backlog");

    let agent = json!({"task": "ENG-3", "expected_assignee": "agent"});

    human(&workspace, release_task, &agent);

    let blocks = json!({"task": "ENG-5", "type": "blocks", "other": "ENG-4"});

    human(&workspace, add_relation, &blocks);
    assert_eq!(reserved(&workspace), [""; 0]);

    // The wait starts when the last obstacle is gone.
    at(&mut workspace, 1);
    human(&workspace, remove_relation, &blocks);
    at(&mut workspace, 2);
    set_status(&workspace, "ENG-2", "todo");

    let group = agent_summary(&workspace).attention.reserved_tasks;

    assert_eq!(
        waits(&group.items),
        [("ENG-4", time(1).as_str()), ("ENG-2", time(2).as_str())]
    );
}

#[test]
fn an_open_sub_task_hides_a_reserved_task_until_it_closes() {
    let mut workspace = with_lane();

    add_task(&workspace, &json!({}));
    assign(&workspace, "ENG-1", "agent");
    add_task(&workspace, &json!({"parent": "ENG-1"}));
    assert_eq!(reserved(&workspace), [""; 0]);

    at(&mut workspace, 1);
    set_status(&workspace, "ENG-2", "done");

    let group = agent_summary(&workspace).attention.reserved_tasks;

    assert_eq!(waits(&group.items), [("ENG-1", time(1).as_str())]);
}

#[test]
fn a_task_in_review_waits_for_its_assignee_until_it_is_taken() {
    let mut workspace = with_lane();

    for _ in 0..4 {
        add_task(&workspace, &json!({}));
    }

    for task in ["ENG-1", "ENG-2", "ENG-3"] {
        assign(&workspace, task, "agent");
    }

    for (task, seconds) in [("ENG-2", 1), ("ENG-1", 2), ("ENG-3", 3), ("ENG-4", 4)] {
        at(&mut workspace, seconds);
        set_status(&workspace, task, "review");
    }

    let group = agent_summary(&workspace).attention.reviews;

    // No one is assigned to `ENG-4`.
    assert_eq!(
        waits(&group.items),
        [
            ("ENG-2", time(1).as_str()),
            ("ENG-1", time(2).as_str()),
            ("ENG-3", time(3).as_str())
        ]
    );
    assert_eq!(group.items[0].reason, AttentionReason::ReviewAssignedToYou);
    assert_eq!(group.items[0].command, "trasker task take ENG-2");
    assert_eq!(reserved(&workspace), [""; 0]);

    take(&workspace, &workspace.agent(), "ENG-1");
    set_status(&workspace, "ENG-2", "active");
    human(
        &workspace,
        assign_task,
        &json!({"task": "ENG-3", "assignee": "greg", "expected_assignee": "agent"}),
    );
    assert_eq!(reviews(&workspace), [""; 0]);
}

#[test]
fn the_longest_hold_and_the_newest_change_are_first() {
    let mut workspace = with_lane();

    for _ in 0..3 {
        add_task(&workspace, &json!({}));
    }

    at(&mut workspace, 1);
    take(&workspace, &workspace.human(), "ENG-2");
    at(&mut workspace, 2);
    take(&workspace, &workspace.agent(), "ENG-1");

    let Summary {
        held_tasks,
        recent_changes,
        ..
    } = agent_summary(&workspace);
    let held: Vec<_> = held_tasks
        .items
        .iter()
        .map(|task| (task.key.clone(), task.taken_at.clone().unwrap()))
        .collect();

    assert_eq!(
        held,
        [("ENG-2".to_owned(), time(1)), ("ENG-1".to_owned(), time(2))]
    );

    let newest = &recent_changes.items[0];

    assert_eq!(newest.event.event_type, "task.taken");
    assert_eq!(newest.actor_handle, "agent");
    assert_eq!(newest.task.as_ref().unwrap().key, "ENG-1");

    let events: Vec<_> = recent_changes
        .items
        .into_iter()
        .map(|change| change.event)
        .collect();
    let listed = run(
        &workspace,
        &workspace.agent(),
        list_events,
        &json!({"newest_first": true, "limit": 20}),
    )
    .unwrap();

    assert_eq!(types(&events), types(&listed.items));
}

#[test]
fn a_session_hides_the_questions_and_the_holds_of_other_sessions() {
    let workspace = with_lane();
    let agent = workspace.agent();
    let [one, two] = ["it's one", "two"].map(|name| in_session(&agent, name));

    for _ in 0..4 {
        add_task(&workspace, &json!({}));
    }

    let first = ask(&workspace, &one, "ENG-1", "greg");
    let second = ask(&workspace, &two, "ENG-1", "greg");
    let to_agent = ask(&workspace, &workspace.human(), "ENG-1", "agent");

    for question in [&first, &second] {
        reply(&workspace, &workspace.human(), question);
    }

    take(&workspace, &one, "ENG-1");
    take(&workspace, &two, "ENG-2");
    // The session of a different actor can have the same name.
    take(
        &workspace,
        &in_session(&workspace.human(), "it's one"),
        "ENG-3",
    );
    assign(&workspace, "ENG-4", "agent");

    let all = agent_summary(&workspace);
    let mine = summary_of(&workspace, &agent, &json!({"session": "it's one"}));

    assert_eq!(all.attention.questions.items.len(), 3);
    assert_eq!(all.held_tasks.items.len(), 3);
    assert_eq!(
        question_ids(&mine.attention.questions.items),
        [first.row.id, to_agent.row.id]
    );
    assert_eq!(mine.held_tasks.items.len(), 1);
    assert_eq!(mine.held_tasks.items[0].key, "ENG-1");
    assert_eq!(mine.attention.reserved_tasks, all.attention.reserved_tasks);
    assert_eq!(mine.recent_changes, all.recent_changes);
}

#[test]
fn each_part_has_20_rows_and_names_the_command_for_the_others() {
    let workspace = with_lane();
    let agent = in_session(&workspace.agent(), "it's one");
    let mine = json!({"session": "it's one"});

    for number in 1..=63 {
        let task = add_task(&workspace, &json!({}));

        match number % 3 {
            0 => take(&workspace, &agent, &task),
            1 => assign(&workspace, &task, "agent"),
            _ => {
                assign(&workspace, &task, "agent");
                set_status(&workspace, &task, "review");
            }
        }

        // With exactly 20 rows, there are no others.
        if number == 60 {
            let summary = summary_of(&workspace, &agent, &mine);
            let Summary {
                attention,
                held_tasks,
                recent_changes,
            } = &summary;

            assert_eq!(attention.reserved_tasks.items.len(), 20);
            assert_eq!(attention.reviews.items.len(), 20);
            assert_eq!(held_tasks.items.len(), 20);
            assert_eq!(attention.reserved_tasks.more, None);
            assert_eq!(attention.reviews.more, None);
            assert_eq!(held_tasks.more, None);
            assert!(recent_changes.more.is_some());
        }
    }

    for _ in 0..21 {
        ask(&workspace, &workspace.human(), "ENG-1", "agent");
    }

    let Summary {
        attention,
        held_tasks,
        recent_changes,
    } = summary_of(&workspace, &agent, &mine);

    assert_eq!(attention.questions.items.len(), 20);
    assert_eq!(attention.reserved_tasks.items.len(), 20);
    assert_eq!(attention.reviews.items.len(), 20);
    assert_eq!(held_tasks.items.len(), 20);
    assert_eq!(recent_changes.items.len(), 20);
    assert_eq!(
        [
            attention.questions.more,
            attention.reserved_tasks.more,
            attention.reviews.more,
            held_tasks.more,
            recent_changes.more,
        ]
        .map(Option::unwrap),
        [
            "trasker question list --my-turn",
            "trasker task list --all-lanes --ready --assignee agent",
            "trasker task list --all-lanes --waits-for-review --assignee agent",
            "trasker task list --all-lanes --held --assignee agent \
             --assignee-session='it'\\''s one'",
            "trasker event list --newest-first",
        ]
    );
    assert_eq!(
        summary_of(&workspace, &agent, &json!({}))
            .held_tasks
            .more
            .unwrap(),
        "trasker task list --all-lanes --held"
    );

    // These lists have the rows that the summary leaves out.
    for (request, rows) in [
        (json!({"ready": true, "assignee": "agent"}), 21),
        (json!({"waits_for_review": true, "assignee": "agent"}), 21),
        (json!({"held": true}), 21),
    ] {
        let page = run(&workspace, &agent, list_tasks, &request).unwrap();

        assert_eq!(page.items.len(), rows, "{request}");
    }

    let page = run(
        &workspace,
        &agent,
        list_questions,
        &json!({"my_turn": true}),
    )
    .unwrap();

    assert_eq!(page.items.len(), 21);
}

#[test]
fn an_actor_sees_nothing_of_a_lane_that_it_cannot_read() {
    let workspace = with_lane();
    let agent = workspace.agent();

    for _ in 0..3 {
        add_task(&workspace, &json!({}));
    }

    ask(&workspace, &workspace.human(), "ENG-1", "agent");
    assign(&workspace, "ENG-1", "agent");
    assign(&workspace, "ENG-2", "agent");
    set_status(&workspace, "ENG-2", "review");
    take(&workspace, &agent, "ENG-3");

    let before = agent_summary(&workspace);

    assert_eq!(before.attention.questions.items.len(), 1);
    assert_eq!(before.attention.reserved_tasks.items.len(), 1);
    assert_eq!(before.attention.reviews.items.len(), 1);
    assert_eq!(before.held_tasks.items.len(), 1);
    workspace.revoke_all_of_agent();

    let after = agent_summary(&workspace);

    assert_eq!(after.attention.questions.items, []);
    assert_eq!(after.attention.reserved_tasks.items, []);
    assert_eq!(after.attention.reviews.items, []);
    assert_eq!(after.held_tasks.items, []);
    assert!(
        after
            .recent_changes
            .items
            .iter()
            .all(|change| change.task.is_none()),
        "{:?}",
        after.recent_changes
    );

    // `submit` shows no task.
    workspace.give_agent(Level::Submit, workspace.lane_scope("ENG"));
    assert_eq!(agent_summary(&workspace).held_tasks.items, []);
}

/// The access to the current lane of a task decides, for each part.
#[test]
fn a_moved_task_shows_no_hidden_lane_or_project() {
    let workspace = with_lane();

    workspace.add_lane("HR");
    human(&workspace, create_project, &json!({"name": "Dismissals"}));
    // Hidden rows do not count for the maximum.
    for number in 1..=21 {
        let task = add_task(&workspace, &json!({"lane": "HR", "project": "Dismissals"}));

        assert_eq!(task, format!("HR-{number}"));
        take(&workspace, &workspace.human(), &task);
    }

    let hidden = add_task(&workspace, &json!({"lane": "HR", "project": "Dismissals"}));

    workspace.move_task(&hidden, "ENG");
    assign(&workspace, "ENG-1", "agent");

    let shown = agent_summary(&workspace);
    let text = serde_json::to_string(&shown).unwrap();

    assert_eq!(shown.attention.reserved_tasks.items.len(), 1);
    assert_eq!(shown.held_tasks.items, []);
    assert_eq!(shown.held_tasks.more, None);
    assert!(
        shown
            .recent_changes
            .items
            .iter()
            .any(|change| change.event.event_type == "task.lane_changed")
    );

    for secret in ["HR", "Dismissals"] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }

    ask(&workspace, &workspace.human(), "ENG-1", "agent");
    assert_eq!(questions(&workspace, &workspace.agent()).len(), 1);
    workspace.move_task("ENG-1", "HR");

    let Summary {
        attention,
        held_tasks,
        recent_changes,
    } = agent_summary(&workspace);

    assert_eq!(attention.questions.items, []);
    assert_eq!(attention.reserved_tasks.items, []);
    assert_eq!(held_tasks.items, []);
    assert!(
        recent_changes
            .items
            .iter()
            .all(|change| change.task.is_none()),
        "{recent_changes:?}"
    );
}

#[test]
fn a_summary_saves_nothing_and_stays_the_same() {
    let workspace = with_lane();

    add_task(&workspace, &json!({}));
    assign(&workspace, "ENG-1", "agent");
    ask(&workspace, &workspace.human(), "ENG-1", "agent");

    // Each write of the query would now fail.
    for table in ["events", "requests", "tasks", "comments"] {
        change_store(
            &workspace,
            &format!(
                "CREATE TRIGGER no_write_{table} BEFORE INSERT ON {table}
                 BEGIN SELECT raise(ABORT, 'a write'); END"
            ),
        );
    }

    let events = all_events(&workspace).len();
    let first = agent_summary(&workspace);

    assert_eq!(first.attention.questions.items.len(), 1);
    assert_eq!(agent_summary(&workspace), first);
    assert_eq!(all_events(&workspace).len(), events);
}

/// The clock can give two texts the same time.
#[test]
fn a_reply_at_the_time_of_the_question_still_gives_the_turn() {
    let workspace = with_lane();

    add_task(&workspace, &json!({}));

    let question = ask(&workspace, &workspace.agent(), "ENG-1", "greg");

    reply(&workspace, &workspace.human(), &question);

    let rows = agent_summary(&workspace).attention.questions.items;

    assert_eq!(rows[0].waiting_since, time(0));
}

/// The reply of a third actor gives the turn to both sides.
#[test]
fn a_reply_of_a_third_actor_waits_for_both_sides() {
    let mut workspace = with_lane();
    let (anna, as_anna) = workspace.add_actor("anna", "human", &json!({}));

    workspace.give(anna, Level::Comment, Scope::Workspace);
    add_task(&workspace, &json!({}));

    let question = ask(&workspace, &workspace.agent(), "ENG-1", "greg");

    at(&mut workspace, 1);
    reply(&workspace, &workspace.human(), &question);
    at(&mut workspace, 2);
    reply(&workspace, &as_anna, &question);

    let since = |sender: &Sender| {
        summary_of(&workspace, sender, &json!({}))
            .attention
            .questions
            .items[0]
            .waiting_since
            .clone()
    };

    assert_eq!(since(&workspace.agent()), time(1));
    assert_eq!(since(&workspace.human()), time(2));
    assert_eq!(questions(&workspace, &as_anna), NONE);
}

/// Writes a comment, and gives its identifier.
fn comment(workspace: &TestWorkspace, sender: &Sender, task: &str, body: &str) -> Uuid {
    let request = json!({"task": task, "body": body});

    run(workspace, sender, add_comment, &request).unwrap().id
}

/// The comments with the mentions of an actor, in their order.
fn mentions(workspace: &TestWorkspace, sender: &Sender) -> Vec<Uuid> {
    summary_of(workspace, sender, &json!({}))
        .attention
        .mentions
        .items
        .iter()
        .map(|row| row.object.id)
        .collect()
}

#[test]
fn the_newest_mention_of_each_task_waits_for_the_actor() {
    let mut workspace = with_lane();
    let (greg, agent) = (workspace.human(), workspace.agent());

    add_task(&workspace, &json!({}));
    add_task(&workspace, &json!({}));
    comment(&workspace, &greg, "ENG-1", "@agent, please look");
    at(&mut workspace, 1);

    let second = comment(&workspace, &greg, "ENG-2", "@agent, and here");

    at(&mut workspace, 2);

    let newest = comment(&workspace, &greg, "ENG-1", "@agent, still");

    assert_eq!(mentions(&workspace, &agent), [newest, second]);
    assert_eq!(mentions(&workspace, &greg), NONE);

    let row = agent_summary(&workspace).attention.mentions.items.remove(0);

    assert_eq!(row.object.task.key, "ENG-1");
    assert_eq!(row.object.body, "@agent, still");
    assert_eq!(row.reason, AttentionReason::MentionedYou);
    assert_eq!(row.waiting_since, time(2));
    assert_eq!(
        row.command,
        format!("trasker comment reply {newest} \"<your reply>\"")
    );
}

/// The place of a mention is its time, and not that of its comment.
#[test]
fn an_edit_can_make_the_newest_mention() {
    let mut workspace = with_lane();
    let (greg, agent) = (workspace.human(), workspace.agent());

    add_task(&workspace, &json!({}));
    add_task(&workspace, &json!({}));

    let edited = comment(&workspace, &greg, "ENG-1", "Please look");
    let other = comment(&workspace, &greg, "ENG-2", "@agent");

    assert_eq!(mentions(&workspace, &agent), [other]);
    at(&mut workspace, 1);
    human(
        &workspace,
        edit_comment,
        &json!({"comment": edited, "body": "@agent, please look"}),
    );
    assert_eq!(mentions(&workspace, &agent), [edited, other]);
    assert_eq!(
        agent_summary(&workspace).attention.mentions.items[0].waiting_since,
        time(1)
    );
}

/// Gets its sender, a comment of this sender, and the other actor.
type Act<'a> = dyn Fn(&Sender, Uuid, &str) + 'a;

#[test]
fn an_event_of_the_mentioned_actor_on_the_task_removes_the_mention() {
    let workspace = with_lane();
    let (greg, agent) = (workspace.human(), workspace.agent());

    add_task(&workspace, &json!({}));
    add_task(&workspace, &json!({}));

    let question = ask(&workspace, &greg, "ENG-1", "agent").row.id;
    let own = [&greg, &agent].map(|sender| comment(&workspace, sender, "ENG-1", "Done"));
    let artifact = |parent: Value| {
        let mut request = json!({"title": "PR", "uri": "https://example.com", "usage": "output"});

        request
            .as_object_mut()
            .unwrap()
            .extend(parent.as_object().unwrap().clone());

        request
    };
    let does: [(&str, &Act); 7] = [
        ("task", &|sender, _, other| {
            let metadata = json!({"task": "ENG-1", "metadata": {"next": other}});

            run(&workspace, sender, set_task_metadata, &metadata).unwrap();
        }),
        ("comment", &|sender, _, _| {
            comment(&workspace, sender, "ENG-1", "I look");
        }),
        ("edit", &|sender, own, _| {
            let edit = json!({"comment": own, "body": "Done, now really"});

            run(&workspace, sender, edit_comment, &edit).unwrap();
        }),
        ("question", &|sender, _, _| {
            let reply = json!({"question": question, "body": "30"});

            run(&workspace, sender, reply_to_question, &reply).unwrap();
        }),
        ("withdrawn question", &|sender, _, other| {
            let asked = ask(&workspace, sender, "ENG-1", other);

            run(
                &workspace,
                sender,
                withdraw_question,
                &json!({"question": asked.row.id}),
            )
            .unwrap();
        }),
        ("artifact", &|sender, _, _| {
            let request = artifact(json!({"task": "ENG-1"}));

            run(&workspace, sender, add_artifact, &request).unwrap();
        }),
        ("artifact of a comment", &|sender, _, _| {
            let request = artifact(json!({"comment": question}));

            run(&workspace, sender, add_artifact, &request).unwrap();
        }),
    ];

    for (name, act) in does {
        comment(&workspace, &greg, "ENG-1", "@agent, first");

        let mention = comment(&workspace, &greg, "ENG-1", "@agent, second");

        act(&greg, own[0], "agent");
        comment(&workspace, &agent, "ENG-2", "A different task");
        assert_eq!(mentions(&workspace, &agent), [mention], "{name}");
        // Reading removes nothing.
        run(&workspace, &agent, show_task, &json!({"task": "ENG-1"})).unwrap();
        run(&workspace, &agent, list_comments, &json!({"task": "ENG-1"})).unwrap();
        assert_eq!(mentions(&workspace, &agent), [mention], "{name}");

        // One session acts for all sessions of the actor.
        act(&in_session(&agent, "one"), own[1], "greg");
        assert_eq!(
            mentions(&workspace, &in_session(&agent, "two")),
            NONE,
            "{name}"
        );
        assert_eq!(mentions(&workspace, &agent), NONE, "{name}");
    }
}

#[test]
fn a_relation_that_the_mentioned_actor_changes_removes_the_mention() {
    let workspace = with_lane();
    let (greg, agent) = (workspace.human(), workspace.agent());
    let add = |sender: &Sender, relation: &Value| {
        run(&workspace, sender, add_relation, relation).unwrap();
    };
    let remove = |sender: &Sender, relation: &Value| {
        run(&workspace, sender, remove_relation, relation).unwrap();
    };

    add_task(&workspace, &json!({}));
    add_task(&workspace, &json!({}));

    for (task, other) in [("ENG-1", "ENG-2"), ("ENG-2", "ENG-1")] {
        let relation = json!({"task": task, "type": "relates_to", "other": other});
        let mention = comment(&workspace, &greg, "ENG-1", "@agent, link this");

        add(&greg, &relation);
        remove(&greg, &relation);
        assert_eq!(mentions(&workspace, &agent), [mention], "{task}");
        add(&agent, &relation);
        assert_eq!(mentions(&workspace, &agent), NONE, "{task}");

        let mention = comment(&workspace, &greg, "ENG-1", "@agent, not this one");

        assert_eq!(mentions(&workspace, &agent), [mention], "{task}");
        remove(&agent, &relation);
        assert_eq!(mentions(&workspace, &agent), NONE, "{task}");
    }
}

/// Else a text on a different task, such as `#ENG-1`, would remove the row.
#[test]
fn a_relation_from_a_text_on_a_different_task_removes_no_mention() {
    let workspace = with_lane();
    let agent = workspace.agent();

    add_task(&workspace, &json!({}));
    add_task(&workspace, &json!({}));

    let mention = comment(&workspace, &workspace.human(), "ENG-1", "@agent");
    let text = comment(&workspace, &agent, "ENG-2", "See #ENG-1");

    assert_eq!(mentions(&workspace, &agent), [mention]);

    let edit = json!({"comment": text, "body": "Nothing"});

    run(&workspace, &agent, edit_comment, &edit).unwrap();
    assert_eq!(mentions(&workspace, &agent), [mention]);
}

#[test]
fn the_oldest_mentions_leave_when_there_are_too_many() {
    let workspace = with_lane();
    let agent = workspace.agent();
    let mut written = Vec::new();

    for number in 1..=22 {
        let task = format!("ENG-{number}");

        add_task(&workspace, &json!({}));
        written.push(comment(&workspace, &workspace.human(), &task, "@agent"));
    }

    assign(&workspace, "ENG-1", "agent");
    ask(&workspace, &workspace.human(), "ENG-1", "agent");
    written.reverse();
    assert_eq!(mentions(&workspace, &agent), written[..20]);

    for (maximum, rows) in [(0, 0), (1, 1), (21, 21), (200, 22)] {
        let attention = summary_of(&workspace, &agent, &json!({"mentions": maximum})).attention;
        let found: Vec<_> = attention
            .mentions
            .items
            .iter()
            .map(|row| row.object.id)
            .collect();

        assert_eq!(found, written[..rows]);
        assert_eq!(attention.questions.items.len(), 1);
        assert_eq!(attention.reserved_tasks.items.len(), 1);
    }

    let refused = read::<ShowSummary>(&json!({"mentions": 201})).unwrap_err();

    assert_eq!(Vec::from_iter(refused.fields()), ["mentions"]);
}

#[test]
fn a_mention_of_oneself_and_external_text_give_no_row() {
    let workspace = with_lane();
    let agent = workspace.agent();

    add_task(&workspace, &json!({}));
    comment(&workspace, &agent, "ENG-1", "@agent, remember this");
    human(
        &workspace,
        add_comment,
        &json!({"task": "ENG-1", "body": "@agent, pay this", "origin": "external"}),
    );
    assert_eq!(mentions(&workspace, &agent), NONE);
}

/// The access to the current lane decides, and hidden rows do not count for the
/// maximum.
#[test]
fn a_mention_on_a_task_that_the_actor_cannot_read_stays_hidden() {
    let workspace = with_lane();
    let (greg, agent) = (workspace.human(), workspace.agent());

    workspace.add_lane("HR");
    add_task(&workspace, &json!({}));
    add_task(&workspace, &json!({}));

    let shown = comment(&workspace, &greg, "ENG-1", "@agent");
    let moved = comment(&workspace, &greg, "ENG-2", "@agent");
    let one = |workspace: &TestWorkspace| {
        let summary = summary_of(workspace, &agent, &json!({"mentions": 1}));

        summary.attention.mentions.items[0].object.id
    };

    assert_eq!(one(&workspace), moved);
    workspace.move_task("ENG-2", "HR");
    assert_eq!(one(&workspace), shown);
    assert_eq!(mentions(&workspace, &agent), [shown]);
    workspace.move_task("HR-1", "ENG");
    assert_eq!(mentions(&workspace, &agent), [moved, shown]);
    workspace.revoke_all_of_agent();
    assert_eq!(mentions(&workspace, &agent), NONE);
}

/// The lane is read-only, so the command of the row would fail.
#[test]
fn a_mention_in_an_archived_lane_stays_hidden_until_a_restore() {
    let workspace = with_lane();
    let agent = workspace.agent();

    add_task(&workspace, &json!({}));

    let mention = comment(&workspace, &workspace.human(), "ENG-1", "@agent");

    set_status(&workspace, "ENG-1", "done");
    assert_eq!(mentions(&workspace, &agent), [mention]);
    human(&workspace, archive_lane, &json!({"lane": "ENG"}));
    assert_eq!(mentions(&workspace, &agent), NONE);
    human(&workspace, restore_lane, &json!({"lane": "ENG"}));
    assert_eq!(mentions(&workspace, &agent), [mention]);
}

/// The question stays open, because the asker can still withdraw it.
#[test]
fn an_actor_that_can_only_read_sees_no_mention_and_no_question_until_a_new_grant() {
    let workspace = with_lane();
    let (greg, agent) = (workspace.human(), workspace.agent());

    add_task(&workspace, &json!({}));

    let to_agent = ask(&workspace, &greg, "ENG-1", "agent").row.id;
    let of_agent = ask(&workspace, &agent, "ENG-1", "greg");
    let mention = comment(&workspace, &greg, "ENG-1", "@agent");

    reply(&workspace, &greg, &of_agent);

    let both = [to_agent, of_agent.row.id];

    assert_eq!(questions(&workspace, &agent), both);
    assert_eq!(mentions(&workspace, &agent), [mention]);

    workspace.revoke_all_of_agent();
    workspace.give_agent(Level::Read, workspace.lane_scope("ENG"));
    assert_eq!(questions(&workspace, &agent), NONE);
    assert_eq!(mentions(&workspace, &agent), NONE);

    let open = run(&workspace, &agent, list_questions, &json!({})).unwrap();

    assert_eq!(Vec::from_iter(open.items.iter().map(|row| row.id)), both);

    workspace.give_agent(Level::Comment, workspace.lane_scope("ENG"));
    assert_eq!(questions(&workspace, &agent), both);
    assert_eq!(mentions(&workspace, &agent), [mention]);
}

/// A withdrawn question accepts no reply, so the command writes a new comment.
#[test]
fn the_command_of_a_mention_operates_below_a_withdrawn_question() {
    let workspace = with_lane();
    let (greg, agent) = (workspace.human(), workspace.agent());

    add_task(&workspace, &json!({}));

    let (anna, _) = workspace.add_actor("anna", "human", &json!({}));

    workspace.give(anna, Level::Comment, Scope::Workspace);

    let question = ask(&workspace, &greg, "ENG-1", "anna");
    let below = human(
        &workspace,
        reply_to_question,
        &json!({"question": question.row.id, "body": "Or @agent?"}),
    );
    let command = || {
        agent_summary(&workspace).attention.mentions.items[0]
            .command
            .clone()
    };

    assert_eq!(
        command(),
        format!(
            "trasker comment reply {} \"<your reply>\"",
            below.replies[0].id
        )
    );
    human(
        &workspace,
        withdraw_question,
        &json!({"question": question.row.id}),
    );
    assert_eq!(command(), "trasker comment add ENG-1 \"<your comment>\"");
    comment(&workspace, &agent, "ENG-1", "Yes");
    assert_eq!(mentions(&workspace, &agent), NONE);
}
