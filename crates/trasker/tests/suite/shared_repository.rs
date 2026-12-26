//! The story "Shared repository": humans and agents share the work of one
//! repository.

use crate::{
    init::{AS_HUMAN, repository},
    story::tell,
};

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

        story.step("the human reads the history of the task");

        let history = story
            .trasker(
                &shop,
                &[
                    "event",
                    "list",
                    "--subject",
                    "SHOP-1",
                    "--as",
                    "human",
                    "--json",
                ],
            )
            .json();

        assert_eq!(history["items"][0]["type"], "task.created");
        assert_eq!(history["items"][0]["number"], shown["version"]);
        assert_eq!(history["items"][1]["type"], "task.taken");
        assert_eq!(history["items"][1]["session"], "build-1");
        assert_eq!(history["items"][2]["type"], "task.status_changed");
        assert_eq!(history["items"][2]["number"], started["version"]);
    });
}
