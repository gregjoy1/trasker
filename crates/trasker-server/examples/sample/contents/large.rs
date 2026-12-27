//! A workspace of the size to support. Real operations make the first block of
//! work. The other blocks are copies of it, because one commit for each command
//! would need more than an hour.

use std::collections::BTreeMap;

use trasker_protocol::{
    ArtifactUsage, CreateProject, CreateTask, NewArtifact, Priority, RelationType::BlockedBy,
    StatusType,
};

use super::{
    SampleError,
    busy::{labels, related},
    collaboration::{artifact, comment},
    past::Span,
    workspace::{
        HUMAN,
        SampleActor::{Agent, Human},
        SampleWorkspace, task,
    },
};

const DAYS: i64 = 500;

pub(crate) const STARTED: Span = Span::days(DAYS);

/// One block starts on each day. It has 200 tasks, of which 20 are open, and
/// 2,000 events.
pub(crate) const BLOCKS: u32 = 500;

/// The time from the start of a block to the start of the next one.
pub(crate) const STEP: Span = Span::days(1);

const BATCHES: usize = 20;
const EVENTS: i64 = 2_000;

const LANES: [&str; 5] = ["SHOP", "OPS", "DOCS", "APP", "DATA"];

/// Half of the tasks belong to one of them.
const PROJECTS: [&str; 5] = [
    "Faster orders",
    "New prices",
    "Second language",
    "Fewer returns",
    "Move the data",
];

const SESSIONS: [&str; 4] = ["worker-1", "worker-2", "worker-3", "worker-4"];

const ACTIONS: [&str; 10] = [
    "Correct",
    "Measure",
    "Test",
    "Describe",
    "Simplify",
    "Replace",
    "Check",
    "Extend",
    "Translate",
    "Move",
];

const SUBJECTS: [&str; BATCHES] = [
    "the search for a product",
    "the total of an order",
    "the export of the invoices",
    "the page of a customer",
    "the photos of the products",
    "the backup of the orders",
    "the list of the deliveries",
    "the text of an email",
    "the form for a return",
    "the limit of a discount",
    "the number of the stock",
    "the start page",
    "the report of the week",
    "the alarm for a full disk",
    "the import of the prices",
    "the menu on a phone",
    "the password of an account",
    "the tax of an order",
    "the queue of the payments",
    "the help for new customers",
];

const DESCRIPTION: &str = "The support team gets questions about this each week.\n\n\
    - Find out how it operates now, and write down each case that is wrong.\n\
    - Agree with the team what the correct result is.\n\
    - Change it, and add a test for each case.\n\n\
    A customer must see no difference in the other pages. If the change needs more than two \
    days, divide it into smaller tasks.";

/// Makes the lanes, which all blocks share.
pub(crate) fn start(workspace: &SampleWorkspace) -> Result<(), SampleError> {
    for key in LANES {
        workspace.lane(key, key, "A part of a large shop.")?;
    }

    for name in PROJECTS {
        workspace.project(&CreateProject {
            name: name.to_owned(),
            description: None,
            target_at: None,
        })?;
    }

    workspace.label(None, "bug", "Something operates in a wrong way.")?;
    workspace.label(None, "customer", "A customer asked for it.")
}

/// Makes the first block, which is shorter than `STEP`.
pub(crate) fn fill(workspace: &SampleWorkspace) -> Result<(), SampleError> {
    let start = workspace.last_event()?;
    let mut batches = Vec::new();
    let mut open = Vec::new();

    // Each batch closes two hours after its start.
    for (hours, hour) in (0..).zip(0..BATCHES + 2) {
        workspace.go_to(STARTED.less(Span::hours(hours)))?;

        if hour < BATCHES {
            batches.push(create_batch(workspace, hour)?);
            open.push(create_open(workspace, hour, &open)?);
            discuss_open(workspace, hour, &open[hour])?;
        }

        if let Some(batch) = hour.checked_sub(2).and_then(|batch| batches.get(batch)) {
            close_batch(workspace, batch)?;
        }
    }

    let closed: Vec<_> = batches.iter().flatten().collect();

    for (run, key) in (1..).zip(closed.iter().cycle()) {
        if workspace.last_event()? >= start + EVENTS {
            break;
        }

        workspace.set_metadata(Agent(SESSIONS[0]), key, "ci.run", run)?;
    }

    Ok(())
}

fn planned(number: usize) -> CreateTask {
    let batch = number / ACTIONS.len();
    let mut names = Vec::new();

    if number.is_multiple_of(4) {
        names.push("bug");
    }

    if number.is_multiple_of(7) {
        names.push("customer");
    }

    CreateTask {
        priority: Some(
            [
                Priority::Medium,
                Priority::Low,
                Priority::High,
                Priority::Medium,
            ][number % 4],
        ),
        labels: labels(&names),
        // The agents cannot use a project, and they make some of the first tasks.
        project: (batch >= BATCHES / 2).then(|| PROJECTS[batch % PROJECTS.len()].to_owned()),
        description: (!number.is_multiple_of(3)).then(|| DESCRIPTION.to_owned()),
        ..task(
            LANES[(number + batch) % LANES.len()],
            StatusType::Todo,
            &format!("{} {}", ACTIONS[number % ACTIONS.len()], SUBJECTS[batch]),
        )
    }
}

/// Makes nine tasks that `close_batch` closes: one with two sub-tasks, one that
/// blocks a different one, and four alone.
fn create_batch(workspace: &SampleWorkspace, batch: usize) -> Result<Vec<String>, SampleError> {
    let first = batch * ACTIONS.len();
    let mut keys: Vec<String> = Vec::new();

    for place in 0..ACTIONS.len() - 1 {
        let task = planned(first + place);

        keys.push(workspace.task(
            Human,
            &match place {
                1 | 2 => CreateTask {
                    parent: Some(keys[0].clone()),
                    ..task
                },
                4 => CreateTask {
                    relations: related(BlockedBy, &keys[3]),
                    ..task
                },
                _ => task,
            },
        )?);
    }

    Ok(keys)
}

/// Works on each task from start to end. The first one is the last, because its
/// sub-tasks must close before it.
fn close_batch(workspace: &SampleWorkspace, keys: &[String]) -> Result<(), SampleError> {
    discuss_closed(workspace, keys)?;

    for (place, key) in keys.iter().enumerate().skip(1).chain([(0, &keys[0])]) {
        if place == 8 {
            workspace.move_to(Human, key, StatusType::Canceled)?;

            continue;
        }

        let agent = Agent(SESSIONS[place % SESSIONS.len()]);
        let reviewer = Agent(SESSIONS[(place + 1) % SESSIONS.len()]);

        workspace.take(agent, key)?;
        workspace.move_to(agent, key, StatusType::Active)?;
        workspace.set_metadata(agent, key, "git.branch", format!("change-{key}"))?;
        workspace.hand_over(agent, key, StatusType::Review)?;

        // A part of the work needs a second attempt.
        if place % 3 == 0 {
            workspace.take(reviewer, key)?;
            workspace.move_to(reviewer, key, StatusType::Active)?;
            workspace.hand_over(reviewer, key, StatusType::Review)?;
        }

        workspace.move_to(Human, key, StatusType::Done)?;
    }

    Ok(())
}

/// Makes the one task of a batch that stays open. `open` has the earlier ones.
/// Most of the important ones cannot start, so `next` must look past them.
fn create_open(
    workspace: &SampleWorkspace,
    batch: usize,
    open: &[String],
) -> Result<String, SampleError> {
    let task = planned(batch * ACTIONS.len() + ACTIONS.len() - 1);
    let of_type = |status_type| CreateTask {
        status_type: Some(status_type),
        ..task.clone()
    };
    let agent = Agent(SESSIONS[batch % SESSIONS.len()]);

    match batch {
        0 | 1 => workspace.task(agent, &of_type(StatusType::Triage)),
        2..=5 => workspace.task(Human, &of_type(StatusType::Backlog)),
        6 => workspace.task(agent, &of_type(StatusType::Review)),
        7..=9 => {
            let key = workspace.task(Human, &task)?;

            workspace.take(agent, &key)?;
            workspace.move_to(agent, &key, StatusType::Active)?;

            Ok(key)
        }
        10..=13 => workspace.task(
            Human,
            &CreateTask {
                priority: Some(Priority::Urgent),
                relations: related(BlockedBy, &open[batch - 8]),
                ..task
            },
        ),
        14 => workspace.task(
            Human,
            &CreateTask {
                priority: Some(Priority::Urgent),
                due_at: workspace.after_base(Span::days(30 - DAYS)),
                ..task
            },
        ),
        15 => workspace.task(
            Human,
            &CreateTask {
                parent: Some(open[14].clone()),
                ..task
            },
        ),
        16 => {
            let key = workspace.task(Human, &task)?;

            workspace.reserve_for_agent(&key)?;

            Ok(key)
        }
        _ => workspace.task(
            Human,
            &CreateTask {
                metadata: BTreeMap::from([("plan.week".to_owned(), batch.into())]),
                ..task
            },
        ),
    }
}

/// Writes on a batch before its tasks close: a question with its answer, a mention
/// and a link.
fn discuss_closed(workspace: &SampleWorkspace, keys: &[String]) -> Result<(), SampleError> {
    let agent = Agent(SESSIONS[0]);
    let question = workspace.ask(agent, &keys[0], HUMAN, "Which case is the most important?")?;

    workspace.reply(Human, question, "The one that customers see.", true)?;
    workspace.comment(
        agent,
        &comment(&keys[5], &format!("@{HUMAN} The change is ready.")),
    )?;
    workspace.add_artifact(
        agent,
        &keys[6],
        NewArtifact {
            uri: Some("https://git.example/shop/pull/1".to_owned()),
            ..artifact(ArtifactUsage::Output, "The change")
        },
    )
}

/// Writes on the open task of a batch. A part of the texts waits for the human, and
/// a part for the agent.
fn discuss_open(workspace: &SampleWorkspace, batch: usize, key: &str) -> Result<(), SampleError> {
    let agent = Agent(SESSIONS[batch % SESSIONS.len()]);

    match batch {
        0 | 1 => workspace.comment(
            agent,
            &comment(key, &format!("@{HUMAN} Is this important?")),
        ),
        2..=5 => workspace
            .ask(agent, key, HUMAN, "Which case is the most important?")
            .map(drop),
        6..=9 => workspace
            .ask(Human, key, "agent", "What did you find?")
            .map(drop),
        _ => Ok(()),
    }
}
