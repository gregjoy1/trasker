//! The story "Shared repository": humans and agents share the work of one
//! repository.

use std::{
    panic::resume_unwind,
    path::{Path, PathBuf},
    sync::Barrier,
    thread,
};

use serde_json::Value;

use crate::{
    init::{AS_HUMAN, git, repository},
    story::{Story, tell},
};

/// A subagent, with its own session and its own worktree.
struct Agent<'a> {
    story: &'a Story,
    session: &'static str,
    worktree: PathBuf,
}

impl<'a> Agent<'a> {
    fn new(story: &'a Story, shop: &Path, session: &'static str) -> Self {
        let worktree = story.client.home.path(&format!("worktrees/{session}"));

        git(
            &story.client,
            shop,
            &["worktree", "add", "--quiet", worktree.to_str().unwrap()],
        );

        Self {
            story,
            session,
            worktree,
        }
    }

    fn next(&self) -> Value {
        let arguments = ["task", "next", "--session", self.session, "--json"];

        self.story.trasker(&self.worktree, &arguments).json()["task"].take()
    }

    fn finds_nothing(&self) {
        self.story
            .trasker_finds_nothing(&self.worktree, &["task", "next", "--session", self.session]);
    }

    fn close(&self, task: &Value) {
        self.story.trasker(
            &self.worktree,
            &[
                "task",
                "set-status",
                task["key"].as_str().unwrap(),
                "--type",
                "done",
                "--version",
                &task["version"].to_string(),
                "--session",
                self.session,
            ],
        );
    }
}

#[test]
fn shared_repository() {
    tell("Shared repository", |story| {
        story.step("the human makes a workspace");
        story.trasker_server(&["init", "personal", "--yes"]);

        story.step("the human starts the server");

        let _server = story.serve();

        story.step("the human connects the repository");

        let shop = repository(&story.client, "Sites/shop");
        let connected = story.trasker(&shop, &AS_HUMAN);

        assert!(connected.stderr.contains("Lane: SHOP (shop), a new lane"));

        story.step("the human creates a task");

        let created = story
            .trasker(
                &shop,
                &[
                    "task",
                    "create",
                    "Sell gift cards",
                    "--description",
                    "Customers ask for them.",
                    "--priority",
                    "high",
                    "--as",
                    "human",
                    "--json",
                ],
            )
            .json();

        assert_eq!(created["key"], "SHOP-1");

        story.step("the agent lists the tasks");

        let listed = story.trasker(&shop, &["task", "list"]).stdout;

        assert_eq!(
            listed,
            "SHOP-1      high    Sell gift cards  (Todo, has a description)\n"
        );

        story.step("the agent shows the task");

        let shown = story
            .trasker(&shop, &["task", "show", "SHOP-1", "--json"])
            .json();

        assert_eq!(shown, created);
        assert_eq!(shown["description"], "Customers ask for them.");
        assert_eq!(shown["created_by"]["handle"], "greg-joy");

        story.step("the agent takes the task");

        let taken = story
            .trasker(
                &shop,
                &["task", "take", "SHOP-1", "--session", "build-1", "--json"],
            )
            .json();

        assert_eq!(taken["assignee"]["handle"], "agent");
        assert_eq!(taken["assignee_session"], "build-1");
        // Thus the agent can use the version that it read before.
        assert_eq!(taken["version"], shown["version"]);

        story.step("the agent starts the task");

        let started = story
            .trasker(
                &shop,
                &[
                    "task",
                    "set-status",
                    "SHOP-1",
                    "In Progress",
                    "--version",
                    &shown["version"].to_string(),
                    "--json",
                ],
            )
            .json();

        assert_eq!(started["status"]["type"], "active");
        assert_ne!(started["version"], shown["version"]);

        agents_share_the_parts(story, &shop);
        human_answers_a_question(story, &shop);
        human_ends_the_task(story, &shop);
    });
}

fn agents_share_the_parts(story: &Story, shop: &Path) {
    story.step("the agent divides the task into sub-tasks");

    let sub_task = |title: &str, flags: &[&str]| {
        let create = ["task", "create", title, "--parent", "SHOP-1", "--json"];
        let session = ["--session", "build-1"];

        story
            .trasker(shop, &[&create[..], &session, flags].concat())
            .json()
    };

    assert_eq!(sub_task("Make the codes", &[])["key"], "SHOP-2");
    assert_eq!(sub_task("Design the cards", &[])["key"], "SHOP-3");

    // It would be the first one, if nothing blocked it.
    let last_part = sub_task(
        "Accept the codes",
        &["--priority", "urgent", "--blocked-by", "SHOP-2"],
    );

    assert_eq!(last_part["key"], "SHOP-4");
    assert_eq!(last_part["is_blocked"], true);

    story.step("two agents in two worktrees ask for work at the same time");

    let agents = ["codes-1", "cards-1"].map(|session| Agent::new(story, shop, session));
    let mut work = ask_at_the_same_time(&agents);

    for (agent, task) in &work {
        assert_eq!(task["assignee_session"], agent.session);
        assert_eq!(task["parent"]["key"], "SHOP-1");
    }

    work.sort_by_key(|(_, task)| task["key"].to_string());

    let [(with_blocker, blocker), (other, other_task)] = &work;

    assert_eq!(blocker["key"], "SHOP-2");
    assert_eq!(other_task["key"], "SHOP-3");

    story.step("no agent gets the blocked task");
    with_blocker.finds_nothing();

    story.step("an agent closes a task that blocks nothing");
    other.close(other_task);
    other.finds_nothing();

    story.step("an agent closes the blocker");
    with_blocker.close(blocker);

    story.step("the other agent gets the task that was blocked");

    let unblocked = other.next();

    assert_eq!(unblocked["key"], "SHOP-4");
    assert_eq!(unblocked["is_blocked"], false);

    story.step("an agent reads why the task became ready");

    let history = history(story, &other.worktree, "SHOP-4", &[]);

    assert_eq!(
        types(&history),
        [
            "task.created",
            "task.blocked",
            "task.unblocked",
            "task.taken"
        ]
    );
    assert_eq!(history[3]["session"], other.session);

    story.step("the agent closes the last sub-task");
    other.close(&unblocked);
}

/// Gives each agent with its task, in the order of the agents.
fn ask_at_the_same_time<'a>(agents: &'a [Agent<'a>; 2]) -> [(&'a Agent<'a>, Value); 2] {
    let start = Barrier::new(agents.len());

    thread::scope(|scope| {
        let threads = agents.each_ref().map(|agent| {
            let start = &start;

            scope.spawn(move || {
                start.wait();

                (agent, agent.next())
            })
        });

        // The story then prints the problem of the thread as its own.
        threads.map(|thread| {
            thread
                .join()
                .unwrap_or_else(|problem| resume_unwind(problem))
        })
    })
}

fn human_answers_a_question(story: &Story, shop: &Path) {
    story.step("the agent asks the human a question");

    let asked = story
        .trasker(
            shop,
            &[
                "question",
                "ask",
                "SHOP-1",
                "Must a card expire?",
                "--to",
                "greg-joy",
                "--session",
                "build-1",
                "--json",
            ],
        )
        .json();

    story.step("the human finds the question in the summary");

    let waiting = story.waiting_question(shop, &["--as", "human"]);

    assert_eq!(waiting["id"], asked["id"]);
    assert_eq!(waiting["task"]["key"], "SHOP-1");

    story.step("the human replies");

    let mut reply = words(&waiting["command"]);

    // The command ends with a place for the text.
    reply.pop();
    reply.push("No, never.".to_owned());
    follow(story, shop, &reply, &["--as", "human"]);

    story.step("a new session of the agent finds the reply in the summary");

    let new_session = ["--session", "build-2"];
    let waiting = story.waiting_question(shop, &new_session);

    assert_eq!(waiting["id"], asked["id"]);

    let id = asked["id"].as_str().unwrap();
    let read = ["question", "show", id, "--json"];
    let replied = story
        .trasker(shop, &[&read[..], &new_session].concat())
        .json();

    assert_eq!(replied["replies"][0]["body"], "No, never.");
    assert_eq!(replied["replies"][0]["author"]["handle"], "greg-joy");

    story.step("the new session accepts the answer");
    follow(story, shop, &words(&waiting["command"]), &new_session);

    let answered = story.trasker(shop, &read).json();

    assert_eq!(answered["state"], "answered");
    assert_eq!(answered["answer"]["id"], replied["replies"][0]["id"]);
}

/// The words of a command that the tracker printed, as a shell splits them.
fn words(command: &Value) -> Vec<String> {
    shlex::split(command.as_str().unwrap()).unwrap()
}

fn follow(story: &Story, shop: &Path, words: &[String], flags: &[&str]) {
    let words: Vec<_> = words.iter().map(String::as_str).collect();

    assert_eq!(words[0], "trasker");
    story.trasker(shop, &[&words[1..], flags].concat());
}

fn human_ends_the_task(story: &Story, shop: &Path) {
    story.step("the human closes the task");

    let ready_to_close = story
        .trasker(shop, &["task", "show", "SHOP-1", "--json"])
        .json();

    story.trasker(
        shop,
        &[
            "task",
            "set-status",
            "SHOP-1",
            "Done",
            "--version",
            &ready_to_close["version"].to_string(),
            "--as",
            "human",
        ],
    );

    story.step("the human reads the history of the task");

    let history = history(story, shop, "SHOP-1", &["--as", "human"]);

    assert_eq!(
        types(&history),
        [
            "task.created",
            "task.taken",
            "task.status_changed",
            "task.sub_tasks_closed",
            "task.status_changed",
            "task.released",
        ]
    );
    assert_eq!(history[1]["session"], "build-1");
    assert_eq!(history[2]["number"], ready_to_close["version"]);
}

/// The events of a task, from the oldest to the newest.
fn history(story: &Story, directory: &Path, task: &str, flags: &[&str]) -> Vec<Value> {
    let list = ["event", "list", "--subject", task, "--json"];
    let mut page = story
        .trasker(directory, &[&list[..], flags].concat())
        .json();

    serde_json::from_value(page["items"].take()).unwrap()
}

fn types(events: &[Value]) -> Vec<&str> {
    events
        .iter()
        .map(|event| event["type"].as_str().unwrap())
        .collect()
}
