//! Workspaces with random contents. The real operations make them, so each one
//! obeys all rules.

use proptest::{
    prelude::*,
    sample::Index,
    test_runner::{Config, RngAlgorithm, TestRng, TestRunner},
};
use serde_json::{Value, json};
use trasker_domain::{Timestamp, access::Level};
use trasker_operations::{
    Answer, Context, Sender,
    fields::{FromFields, ResponseTo},
    planning::create_project,
    work::{assign_task, create_label, create_task, take_task},
};
use trasker_protocol::{TaskOrKey, time_to_text};

use crate::common::{NOW, TestWorkspace, read};

pub(crate) const LANES: [&str; 3] = ["ENG", "OPS", "WEB"];

pub(crate) const PROJECTS: [&str; 2] = ["Launch", "Move"];

/// Runs a test with random values. The same seed always gives the same values,
/// and a failure prints the smallest ones that fail.
pub(crate) fn check<S: Strategy>(seed: u64, cases: u32, values: &S, test: impl Fn(S::Value)) {
    let mut bytes = [0; 32];

    bytes[..8].copy_from_slice(&seed.to_le_bytes());

    let config = Config {
        cases,
        failure_persistence: None,
        ..Config::default()
    };
    let random = TestRng::from_seed(RngAlgorithm::ChaCha, &bytes);
    let result = TestRunner::new_with_rng(config, random).run(values, |value| {
        test(value);

        Ok(())
    });

    let failure = result.err().map(|error| error.to_string());

    assert!(
        failure.is_none(),
        "seed {seed}: {}",
        failure.unwrap_or_default()
    );
}

/// What a random workspace contains.
#[derive(Clone, Debug)]
pub(crate) struct Contents {
    /// What the agent can do in each of `LANES`. The human can do everything.
    pub(crate) agent: [Option<Level>; 3],
    /// The same for each of `PROJECTS`.
    agent_on_projects: [Option<Level>; 2],
    tasks: Vec<RandomTask>,
}

#[derive(Clone, Debug)]
struct RandomTask {
    lane: &'static str,
    status_type: &'static str,
    priority: &'static str,
    /// Few times, so that many tasks have the same one.
    created_after: i64,
    /// Selects an older task.
    parent: Option<Index>,
    /// Selects an older task. With one for each new task, there is no loop.
    relation: Option<(&'static str, Index)>,
    worker: Worker,
    details: Details,
}

/// The values that no rule for ready tasks uses, but a filter or an order does.
#[derive(Clone, Debug)]
struct Details {
    project: Option<&'static str>,
    labels: Vec<&'static str>,
    /// The value of `METADATA_KEY`.
    metadata: Option<Value>,
    due_after: Option<i64>,
    /// When the worker starts, after the task was created.
    changed_after: i64,
}

/// A label of the workspace, and one name that each lane has for its own label.
pub(crate) const LABELS: [&str; 2] = ["ready-for-agent", "area"];

pub(crate) const METADATA_KEY: &str = "ci.run";

/// The text `1` and the number `1` are different values.
pub(crate) fn metadata_values() -> Vec<Value> {
    vec![json!(1), json!("1"), json!(true)]
}

#[derive(Clone, Copy, Debug)]
enum Worker {
    Nobody,
    Reserved { for_agent: bool },
    Holds { is_agent: bool },
}

/// Gives workspaces with this number of tasks.
pub(crate) fn contents(tasks: std::ops::RangeInclusive<usize>) -> impl Strategy<Value = Contents> {
    let level = || {
        prop_oneof![
            4 => Just(Some(Level::Work)),
            1 => Just(Some(Level::Comment)),
            1 => Just(Some(Level::Submit)),
            1 => Just(None),
        ]
    };

    (
        [level(), level(), level()],
        [level(), level()],
        prop::collection::vec(random_task(), tasks),
    )
        .prop_map(|(agent, agent_on_projects, tasks)| Contents {
            agent,
            agent_on_projects,
            tasks,
        })
}

fn details() -> impl Strategy<Value = Details> {
    (
        prop::option::of(prop::sample::select(PROJECTS.to_vec())),
        prop::sample::subsequence(LABELS.to_vec(), 0..=LABELS.len()),
        prop::option::of(prop::sample::select(metadata_values())),
        prop::option::of(0..4_i64),
        0..4_i64,
    )
        .prop_map(
            |(project, labels, metadata, due_after, changed_after)| Details {
                project,
                labels,
                metadata,
                due_after,
                changed_after,
            },
        )
}

fn random_task() -> impl Strategy<Value = RandomTask> {
    let status_type = prop_oneof![
        6 => Just("todo"),
        3 => prop::sample::select(vec!["triage", "backlog", "active", "review"]),
        4 => prop::sample::select(vec!["done", "canceled"]),
    ];
    let worker = prop_oneof![
        4 => Just(Worker::Nobody),
        1 => any::<bool>().prop_map(|for_agent| Worker::Reserved { for_agent }),
        1 => any::<bool>().prop_map(|is_agent| Worker::Holds { is_agent }),
    ];
    let relation = (
        prop::sample::select(vec!["blocks", "blocked_by", "relates_to"]),
        any::<Index>(),
    );

    (
        prop::sample::select(LANES.to_vec()),
        status_type,
        prop::sample::select(vec!["low", "medium", "high", "urgent"]),
        0..4_i64,
        prop::option::weighted(0.5, any::<Index>()),
        prop::option::weighted(0.4, relation),
        worker,
        details(),
    )
        .prop_map(
            |(lane, status_type, priority, created_after, parent, relation, worker, details)| {
                RandomTask {
                    lane,
                    status_type,
                    priority,
                    created_after,
                    parent,
                    relation,
                    worker,
                    details,
                }
            },
        )
}

/// One of the few times that the tasks have, in the form of a request.
pub(crate) fn random_time(after: i64) -> String {
    time_to_text(Timestamp::from_unix_millis(NOW.unix_millis() + after)).unwrap()
}

impl Contents {
    pub(crate) fn make(&self) -> TestWorkspace {
        let mut workspace = TestWorkspace::new();

        for (key, level) in LANES.into_iter().zip(self.agent) {
            let lane = workspace.add_lane(key);

            if let Some(level) = level {
                workspace.give_agent(level, lane);
            }

            create_label(
                workspace.context(),
                &workspace.human(),
                read(&json!({"name": "area", "lane": key})).unwrap(),
            )
            .result
            .unwrap();
        }

        for (name, level) in PROJECTS.into_iter().zip(self.agent_on_projects) {
            create_project(
                workspace.context(),
                &workspace.human(),
                read(&json!({"name": name})).unwrap(),
            )
            .result
            .unwrap();

            if let Some(level) = level {
                workspace.give_agent(level, workspace.project_scope(name));
            }
        }

        let mut older = Vec::new();

        for task in &self.tasks {
            let created_at = NOW.unix_millis() + task.created_after;

            workspace.set_time(Timestamp::from_unix_millis(created_at));

            let key = task.create(&workspace, &older);

            workspace.set_time(Timestamp::from_unix_millis(
                created_at + task.details.changed_after,
            ));
            task.set_worker(&workspace, &key);
            older.push(key);
        }

        workspace
    }
}

impl RandomTask {
    fn create(&self, workspace: &TestWorkspace, older: &[String]) -> String {
        let find = |index: &Index| (!older.is_empty()).then(|| index.get(older));
        let mut request = json!({
            "lane": self.lane,
            "title": format!("Task {}", older.len()),
            "status_type": self.status_type,
            "priority": self.priority,
            "parent": self.parent.as_ref().and_then(find),
            "project": self.details.project,
            "labels": self.details.labels,
            "metadata": {METADATA_KEY: self.details.metadata},
            "due_at": self.details.due_after.map(random_time),
        });

        if let Some((relation_type, other)) = &self.relation
            && let Some(other) = find(other)
        {
            request[relation_type] = json!([other]);
        }

        let create = |request: &Value| {
            create_task(
                workspace.context(),
                &workspace.human(),
                read(request).unwrap(),
            )
            .result
        };
        let created = create(&request);
        let created = created.or_else(|error| {
            // An open task cannot be below a closed one.
            assert_eq!(error.body().code, "parent_closed");
            request["parent"] = json!(null);

            create(&request)
        });

        match created.unwrap() {
            TaskOrKey::Task(task) => task.key,
            TaskOrKey::Key { key } => key,
        }
    }

    fn set_worker(&self, workspace: &TestWorkspace, key: &str) {
        let refused = match self.worker {
            Worker::Nobody => None,
            Worker::Reserved { for_agent } => {
                let assignee = if for_agent { "agent" } else { "greg" };
                let request = json!({"task": key, "assignee": assignee, "expected_assignee": null});

                refusal(workspace, &workspace.human(), assign_task, &request)
            }
            Worker::Holds { is_agent } => {
                let holder = if is_agent {
                    workspace.agent()
                } else {
                    workspace.human()
                };

                refusal(workspace, &holder, take_task, &json!({"task": key}))
            }
        };

        // A closed task, or an agent without `work`, has no holder.
        assert!(
            refused.as_deref().is_none_or(|code| {
                [
                    "task_closed",
                    "actor_lacks_access",
                    "access_denied",
                    "not_found",
                ]
                .contains(&code)
            }),
            "{refused:?}"
        );
    }
}

/// Runs a command, and gives the code of its error.
fn refusal<Q: FromFields>(
    workspace: &TestWorkspace,
    sender: &Sender,
    steps: fn(Context<'_>, &Sender, Q) -> Answer<ResponseTo<Q>>,
    request: &Value,
) -> Option<String> {
    let answer = steps(workspace.context(), sender, read(request).unwrap());

    answer.result.err().map(|error| error.body().code)
}
