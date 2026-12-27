//! The size to support, with 50 agents at the same time:
//! `docs/design/testing.md`, "Slow tests".

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::TempDir;
use trasker_domain::{Name, Timestamp};
use trasker_operations::{
    Context, RandomIdentifiers, Sender, SystemClock,
    artifact_store::LocalArtifactStore,
    collaboration::{
        add_artifact, add_comment, edit_comment, list_artifacts, list_comments, list_questions,
    },
    events::list_events,
    fields::{FromFields, ResponseTo},
    search,
    store::sqlite::SqliteStore,
    summary::show_summary,
    work::{create_task, list_tasks, next_task, set_task_metadata, set_task_status, show_task},
};
use trasker_protocol::TakenTask;
use uuid::Uuid;

use crate::{
    common::{Steps, artifacts, assert_search_is_complete, full, lock, open, path, read},
    history::assert_events_explain,
    random_commands::show,
};

#[path = "../../../trasker-server/examples/sample/contents/mod.rs"]
#[expect(dead_code, reason = "these tests use only the sample `large`")]
mod contents;

const AGENTS: usize = 50;

/// The comments, and also the artifacts, of one task that has many.
const COMMENTS: usize = 1_000;

/// The number of times that each agent looks for work.
const ROUNDS: usize = 20;

const TARGET: Duration = Duration::from_millis(100);

const BASE: Timestamp = Timestamp::from_unix_millis(1_700_000_000_000);

fn make(blocks: u32) -> (TempDir, contents::Secrets) {
    let directory = tempfile::tempdir().unwrap();
    let secrets = contents::make_large(lock(&path(&directory)), BASE, blocks).unwrap();

    (directory, secrets)
}

/// The full sample is too large for this check, but each of its blocks is a copy
/// of the same one.
#[test]
#[ignore = "slow: a replay of thousands of events"]
fn the_copies_in_large_obey_the_rules() {
    let (directory, _) = make(3);

    assert_store_is_correct(&path(&directory), 3);
    assert_events_explain(&open(&directory), &BTreeMap::new());
}

#[test]
#[ignore = "slow: 100,000 tasks, 1 million events and 50 agents"]
fn the_size_to_support_meets_the_time_target() {
    let (directory, secrets) = make(contents::BLOCKS_OF_LARGE);

    assert_store_is_correct(&path(&directory), 500);

    let store = open(&directory);
    let artifacts = artifacts(&directory);
    let workspace = Workspace {
        store: &store,
        artifacts: &artifacts,
        secrets: &secrets,
        turn: Mutex::new(()),
    };
    let mut lists = Vec::new();
    let mut nexts = Vec::new();

    thread::scope(|scope| {
        let agents: Vec<_> = (0..AGENTS)
            .map(|agent| {
                let workspace = &workspace;

                scope.spawn(move || workspace.work(agent))
            })
            .collect();

        for agent in agents {
            let (list, next) = agent.join().unwrap();

            lists.extend(list);
            nexts.extend(next);
        }
    });

    workspace.report_searches();
    workspace.report_other_calls();

    let slow: Vec<_> = [("task list", lists), ("task next", nexts)]
        .into_iter()
        .filter(|(name, times)| {
            assert_eq!(times.len(), AGENTS * ROUNDS);

            report(name, times.clone()) >= TARGET
        })
        .map(|(name, _)| name)
        .collect();

    assert!(slow.is_empty(), "{slow:?} did not meet the time target");
}

/// `size` is the number of blocks.
fn assert_store_is_correct(store: &Path, size: i64) {
    let store = Connection::open(store).unwrap();
    let count = |query: &str| -> i64 { store.query_row(query, [], |row| row.get(0)).unwrap() };

    assert_eq!(count("SELECT count(*) FROM tasks"), size * 200);
    assert_eq!(
        count(
            "SELECT count(*) FROM tasks JOIN statuses ON statuses.id = status_id
             WHERE type NOT IN ('done', 'canceled')"
        ),
        size * 20
    );
    assert_eq!(
        count(
            "SELECT count(DISTINCT tasks.lane_id) FROM tasks
             JOIN statuses ON statuses.id = status_id
             WHERE type NOT IN ('done', 'canceled')"
        ),
        5,
        "each lane has open tasks"
    );

    assert_eq!(
        count("SELECT count(*) FROM tasks WHERE project_id IS NOT NULL"),
        size * 100
    );
    // In each block: 20 answered questions with their answers, 20 comments on closed
    // tasks and 2 on open ones, and 8 open questions.
    assert_eq!(count("SELECT count(*) FROM comments"), size * 70);
    assert_eq!(
        count("SELECT count(*) FROM comments WHERE question_state = 'open'"),
        size * 8
    );
    assert_eq!(count("SELECT count(*) FROM artifacts"), size * 20);

    // The rest is for the workspace, its lanes, its projects and its labels.
    let events = count("SELECT count(*) FROM events");

    assert!(
        (size * 2_000..size * 2_000 + 100).contains(&events),
        "{events}"
    );
    assert_eq!(count("SELECT max(number) FROM events"), events);
    assert_eq!(count("SELECT count(*) FROM pragma_foreign_key_check"), 0);
    assert_eq!(
        count(
            "SELECT count(*) FROM tasks JOIN events ON events.number = version
             WHERE subject_id <> tasks.id"
        ),
        0
    );
    assert_eq!(
        count(
            "SELECT count(*) FROM comments
             JOIN comments AS replies ON replies.id IN (comments.last_reply_id, comments.answer_id)
             WHERE replies.parent_id <> comments.id OR replies.task_id <> comments.task_id"
        ),
        0
    );
    assert_eq!(
        count(
            "SELECT count(*) FROM lanes
             WHERE next_task_number <> (SELECT max(number) + 1 FROM tasks WHERE lane_id = lanes.id)"
        ),
        0
    );
    assert_search_is_complete(&store);
}

struct Workspace<'a> {
    store: &'a SqliteStore,
    artifacts: &'a LocalArtifactStore,
    secrets: &'a contents::Secrets,
    /// The server has one thread for all commands. Here an agent waits for its
    /// turn, so that this wait is not a part of the time.
    turn: Mutex<()>,
}

impl Workspace<'_> {
    /// Gives the times of each `task list` and of each `task next`.
    fn work(&self, agent: usize) -> (Vec<Duration>, Vec<Duration>) {
        let agent = Sender {
            token: self.secrets.agent.hash(),
            session: Some(Name::new(format!("agent {agent}")).unwrap()),
            request: None,
        };
        let mut lists = Vec::new();
        let mut nexts = Vec::new();

        for round in 0..ROUNDS {
            let (page, time) = self.call(list_tasks, &agent, &json!({}));

            assert_eq!(page.items.len(), 50);
            lists.push(time);

            let (TakenTask { task }, time) = self.command(next_task, &agent, &json!({}));

            nexts.push(time);

            let task = full(task.unwrap());
            let active = json!({
                "task": task.key, "version": task.version, "status_type": "active",
            });
            let task = full(self.command(set_task_status, &agent, &active).0);
            let metadata = json!({"task": task.key, "metadata": {"ci.run": round}});

            self.command(set_task_metadata, &agent, &metadata);

            let done = json!({
                "task": task.key, "version": task.version, "status_type": "done",
            });

            self.command(set_task_status, &agent, &done);

            let new = json!({"lane": task.lane.key, "title": "Look at the result"});

            self.command(create_task, &agent, &new);
        }

        (lists, nexts)
    }

    /// The search has no time target.
    fn report_searches(&self) {
        let agent = Sender {
            token: self.secrets.agent.hash(),
            session: None,
            request: None,
        };

        for (matches, text) in [
            ("no task", "giraffe"),
            ("1 of 200 tasks", "translate password"),
            ("1 of 20 tasks", "password"),
            ("most tasks", "customer"),
        ] {
            let times = (0..ROUNDS)
                .map(|_| self.call(search, &agent, &json!({"text": text})).1)
                .collect();

            report(&format!("search that finds {matches}"), times);
        }
    }

    /// The calls that read projects, comments, questions, artifacts and mentions,
    /// with one caller. They have no time target.
    fn report_other_calls(&self) {
        let sender = |token| Sender {
            token,
            session: None,
            request: None,
        };
        let human = sender(self.secrets.human.hash());
        let agent = sender(self.secrets.agent.hash());
        let task = &self.call(list_tasks, &human, &json!({})).0.items[0].key;
        let task_name = json!({"task": task});
        let project = json!({"project": "Second language"});
        let types = json!({"type": ["comment", "question", "artifact"]});

        self.report_calls("task list --project", list_tasks, &human, &project);
        self.report_calls("event list of the texts", list_events, &human, &types);
        self.report_calls("question list", list_questions, &human, &json!({}));
        self.report_calls("summary of the human", show_summary, &human, &json!({}));
        self.report_calls("summary of the agent", show_summary, &agent, &json!({}));

        let mut comment = Uuid::nil();

        for number in 0..COMMENTS {
            let request = json!({"task": task, "body": format!("Note {number}")});

            comment = self.command(add_comment, &human, &request).0.id;

            let request = json!({
                "task": task, "title": "A page", "usage": "input", "uri": "https://page.example",
            });

            self.command(add_artifact, &human, &request);
        }

        let name = |call| format!("{call} on a task with {COMMENTS} comments and artifacts");

        self.report_calls(&name("task show"), show_task, &human, &task_name);
        self.report_calls(&name("comment list"), list_comments, &human, &task_name);
        self.report_calls(&name("artifact list"), list_artifacts, &human, &task_name);

        let times = (0..ROUNDS).map(|round| {
            let request = json!({"comment": comment, "body": format!("Round {round}")});

            self.command(edit_comment, &human, &request).1
        });

        report(&name("comment edit, with its commit,"), times.collect());
    }

    fn report_calls<Q: FromFields>(
        &self,
        name: &str,
        steps: Steps<Q>,
        sender: &Sender,
        request: &Value,
    ) {
        let times = (0..ROUNDS).map(|_| self.call(steps, sender, request).1);

        report(name, times.collect());
    }

    /// Runs a command when no other one runs.
    fn command<Q: FromFields>(
        &self,
        steps: Steps<Q>,
        agent: &Sender,
        request: &Value,
    ) -> (ResponseTo<Q>, Duration) {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);

        self.call(steps, agent, request)
    }

    fn call<Q: FromFields>(
        &self,
        steps: Steps<Q>,
        agent: &Sender,
        request: &Value,
    ) -> (ResponseTo<Q>, Duration) {
        let request = read(request).unwrap();
        let context = Context {
            store: self.store,
            clock: &SystemClock,
            ids: &RandomIdentifiers,
            artifacts: self.artifacts,
        };
        let start = Instant::now();
        let answer = steps(context, agent, request);
        let time = start.elapsed();

        (answer.result.unwrap(), time)
    }
}

/// Prints the times, and gives the time that 95% of the calls do not pass.
fn report(name: &str, mut times: Vec<Duration>) -> Duration {
    times.sort_unstable();

    let part = |percent: usize| times[(times.len() * percent).div_ceil(100) - 1];
    let [median, target, maximum] = [50, 95, 100].map(part);

    show(&format!(
        "{name}: median {median:.1?}, 95% {target:.1?}, maximum {maximum:.1?}, {} calls",
        times.len()
    ));

    target
}
