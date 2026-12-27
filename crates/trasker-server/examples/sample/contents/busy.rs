//! A small company with a web shop. Its steps are in the order of their times.
//! Each build step adds its own objects.

use std::collections::BTreeMap;

use trasker_protocol::{
    AddComment, ArtifactUsage, Choice, CreateActor, CreateProject, CreateStatus, CreateTask,
    ExternalOrigin, Level, NewActorKind, NewArtifact, Priority, RelationType, StatusType,
};

use super::{
    SampleError,
    collaboration::{SampleFile, artifact, comment},
    past::Span,
    workspace::{
        HUMAN,
        SampleActor::{self, Agent, Human},
        SampleWorkspace, task,
    },
};

pub(crate) const STARTED: Span = Span::days(45);

const PROJECT: &str = "Payment by bank transfer";

pub(crate) fn fill(workspace: &mut SampleWorkspace) -> Result<(), SampleError> {
    let importer = make_lanes_and_actors(workspace)?;

    first_weeks(workspace)?;
    two_weeks_ago(workspace)?;

    let bank_transfer = a_week_ago(workspace)?;

    five_days_ago(workspace)?;
    three_days_ago(workspace, &bank_transfer)?;
    yesterday(workspace, &bank_transfer)?;
    today(workspace, importer)
}

/// Gives the actor that imports the emails.
fn make_lanes_and_actors(workspace: &mut SampleWorkspace) -> Result<SampleActor, SampleError> {
    workspace.lane("SHOP", "Web shop", "The shop that customers see.")?;
    workspace.lane("OPS", "Operations", "Servers, payments and backups.")?;
    workspace.label(None, "bug", "Something does not operate as it must.")?;
    workspace.label(None, "customer", "A customer asked for it.")?;
    workspace.label(Some("SHOP"), "payment", "It changes how customers pay.")?;

    let importer = workspace.actor(
        "mail-importer",
        &CreateActor {
            handle: "mail-importer".to_owned(),
            kind: NewActorKind::Agent,
            display_name: Some("Mail importer".to_owned()),
            origin: Some(ExternalOrigin::External),
        },
        Level::Submit,
        "SHOP",
    )?;

    workspace.go_to(Span::days(40))?;
    workspace.lane("DOCS", "Documentation", "Help pages for customers.")?;
    change_statuses_of_docs(workspace)?;
    workspace.actor(
        "translator",
        &CreateActor {
            handle: "translator".to_owned(),
            // A new human can work in all lanes. A new agent has no access.
            kind: NewActorKind::Agent,
            display_name: Some("Translator".to_owned()),
            origin: None,
        },
        Level::Read,
        "DOCS",
    )?;

    Ok(importer)
}

fn change_statuses_of_docs(workspace: &SampleWorkspace) -> Result<(), SampleError> {
    workspace.rename_status("DOCS", "In Progress", "Writing")?;
    workspace.status(&CreateStatus {
        lane: "DOCS".to_owned(),
        name: "Legal Check".to_owned(),
        status_type: StatusType::Review,
        color: None,
        description: Some("A lawyer reads the page.".to_owned()),
    })?;
    workspace.archive_status("DOCS", "In Review")?;
    workspace.order_statuses(
        "DOCS",
        &[
            "Triage",
            "Backlog",
            "Todo",
            "Writing",
            "Legal Check",
            "Done",
            "Canceled",
        ],
    )
}

fn first_weeks(workspace: &SampleWorkspace) -> Result<(), SampleError> {
    workspace.go_to(Span::days(38))?;
    workspace.task(
        Human,
        &CreateTask {
            priority: Some(Priority::High),
            labels: labels(&["bug"]),
            description: Some(
                "Customers lose their cart when they sign in.\n\n\
                 - Keep the cart of the visitor.\n\
                 - Add its products to the saved cart."
                    .to_owned(),
            ),
            ..task("SHOP", StatusType::Done, "Keep the cart after sign-in")
        },
    )?;
    workspace.task(
        Human,
        &task("OPS", StatusType::Done, "Renew the certificate of the shop"),
    )?;

    workspace.go_to(Span::days(33))?;
    workspace.task(
        Human,
        &task("SHOP", StatusType::Canceled, "Add a page for gift cards"),
    )?;
    workspace.task(
        Agent("docs-1"),
        &task("DOCS", StatusType::Done, "Explain how to return a product"),
    )?;

    workspace.go_to(Span::days(26))?;
    workspace.task(
        Human,
        &CreateTask {
            priority: Some(Priority::Low),
            labels: labels(&["customer"]),
            ..task("SHOP", StatusType::Backlog, "Show products in a dark theme")
        },
    )?;
    workspace.task(
        Agent("ops-1"),
        &task(
            "OPS",
            StatusType::Canceled,
            "Move the images to a second disk",
        ),
    )?;

    let new_server = workspace.task(
        Human,
        &task("OPS", StatusType::Todo, "Move the shop to the new server"),
    )?;

    workspace.go_to(Span::days(24))?;
    workspace.take(Agent("ops-1"), &new_server)?;
    workspace.move_to(Agent("ops-1"), &new_server, StatusType::Active)?;

    workspace.go_to(Span::days(19))?;
    workspace.move_to(Agent("ops-1"), &new_server, StatusType::Done)?;
    workspace.task(
        Human,
        &CreateTask {
            description: Some("Use the numbers of the last three months.".to_owned()),
            ..task("OPS", StatusType::Backlog, "Estimate the cost of storage")
        },
    )?;
    workspace.task(
        Human,
        &CreateTask {
            priority: Some(Priority::Low),
            ..task("DOCS", StatusType::Backlog, "Translate the help pages")
        },
    )?;

    Ok(())
}

/// Work from start to end, in all lanes.
fn two_weeks_ago(workspace: &SampleWorkspace) -> Result<(), SampleError> {
    let work = [
        ("SHOP", "shop-1", "Sort products by price"),
        ("SHOP", "shop-1", "Show how many products are left"),
        ("SHOP", "shop-2", "Correct the total of a large order"),
        ("OPS", "ops-1", "Save a copy of the orders each night"),
        ("OPS", "ops-1", "Update the database"),
        ("DOCS", "docs-1", "List the countries of delivery"),
    ];
    let mut started = Vec::new();

    workspace.go_to(Span::days(14))?;

    for (lane, session, title) in work {
        let key = workspace.task(Human, &task(lane, StatusType::Todo, title))?;

        workspace.take(Agent(session), &key)?;
        workspace.move_to(Agent(session), &key, StatusType::Active)?;
        started.push((session, key));
    }

    workspace.go_to(Span::days(11))?;

    for (session, key) in &started {
        workspace.move_to(Agent(session), key, StatusType::Done)?;
    }

    Ok(())
}

/// Plans the payment by bank transfer, and gives the key of this task.
fn a_week_ago(workspace: &SampleWorkspace) -> Result<String, SampleError> {
    workspace.go_to(Span::days(7))?;

    workspace.project(&CreateProject {
        name: PROJECT.to_owned(),
        description: Some("A customer can pay without a card.".to_owned()),
        target_at: workspace.after_base(Span::days(12)),
    })?;

    let bank_transfer = workspace.task(
        Human,
        &CreateTask {
            priority: Some(Priority::High),
            project: Some(PROJECT.to_owned()),
            due_at: workspace.after_base(Span::days(5)),
            labels: labels(&["customer", "payment"]),
            ..task(
                "SHOP",
                StatusType::Active,
                "Accept payment by bank transfer",
            )
        },
    )?;
    let account = workspace.task(
        Human,
        &CreateTask {
            parent: Some(bank_transfer.clone()),
            project: Some(PROJECT.to_owned()),
            ..task("OPS", StatusType::Todo, "Open an account for transfers")
        },
    )?;

    workspace.file(
        Human,
        &bank_transfer,
        artifact(ArtifactUsage::Input, "How customers want to pay"),
        SampleFile {
            name: "answers.csv",
            media_type: "text/csv",
            contents: "way to pay,customers\ncard,61\nbank transfer,34\ncash,5\n",
        },
    )?;
    workspace.task(
        Human,
        &CreateTask {
            parent: Some(bank_transfer.clone()),
            labels: labels(&["payment"]),
            relations: related(RelationType::BlockedBy, &account),
            ..task(
                "SHOP",
                StatusType::Todo,
                "Show the account number after an order",
            )
        },
    )?;
    workspace.task(
        Human,
        &CreateTask {
            parent: Some(bank_transfer.clone()),
            labels: labels(&["payment"]),
            ..task(
                "SHOP",
                StatusType::Todo,
                "Send a reminder for an open transfer",
            )
        },
    )?;
    workspace.task(
        Agent("ops-1"),
        &CreateTask {
            priority: Some(Priority::High),
            due_at: workspace.after_base(Span::days(-1)),
            description: Some(
                "The last test of a backup is old.\n\n\
                 1. Restore the newest backup on an empty server.\n\
                 2. Compare the number of orders."
                    .to_owned(),
            ),
            ..task("OPS", StatusType::Todo, "Test the restore of a backup")
        },
    )?;

    Ok(bank_transfer)
}

fn five_days_ago(workspace: &SampleWorkspace) -> Result<(), SampleError> {
    workspace.go_to(Span::days(5))?;

    let plural = workspace.task(
        Agent("shop-1"),
        &CreateTask {
            description: Some("The search finds `shoe`, but not `shoes`.".to_owned()),
            labels: labels(&["bug"]),
            metadata: [
                ("ci.passed".to_owned(), true.into()),
                ("git.branch".to_owned(), "search-plural".into()),
            ]
            .into(),
            ..task("SHOP", StatusType::Review, "Find the plural of a word")
        },
    )?;

    workspace.task(
        Agent("shop-1"),
        &CreateTask {
            priority: Some(Priority::Low),
            relations: related(RelationType::SpawnedFrom, &plural),
            ..task(
                "SHOP",
                StatusType::Backlog,
                "Find a word with a typing mistake",
            )
        },
    )?;
    workspace.task(
        Human,
        &task("DOCS", StatusType::Review, "Correct the delivery times"),
    )?;

    let photos = workspace.task(
        Human,
        &task("DOCS", StatusType::Todo, "Replace the old photos"),
    )?;

    workspace.reserve_for_agent(&photos)?;
    ask_for_a_review(workspace, &plural)
}

fn ask_for_a_review(workspace: &SampleWorkspace, plural: &str) -> Result<(), SampleError> {
    let agent = Agent("shop-1");

    workspace.add_artifact(
        agent,
        plural,
        NewArtifact {
            uri: Some("https://git.example/shop/pull/87".to_owned()),
            kind: Some("pull_request".to_owned()),
            ..artifact(ArtifactUsage::Output, "Find the plural of a word")
        },
    )?;
    workspace.comment(
        agent,
        &comment(
            plural,
            &format!("@{HUMAN} The change is ready for a review."),
        ),
    )?;

    let brands = workspace.ask(
        agent,
        plural,
        HUMAN,
        "Must the search also find the plural of a brand?",
    )?;

    workspace.go_to(Span::days(4))?;
    // The agent found that no brand has a plural.
    workspace.withdraw(agent, brands)
}

fn three_days_ago(workspace: &SampleWorkspace, bank_transfer: &str) -> Result<(), SampleError> {
    workspace.go_to(Span::days(3))?;

    let logs = workspace.task(
        Agent("ops-1"),
        &task("OPS", StatusType::Todo, "Delete logs after 30 days"),
    )?;

    // Its agent stopped and never released it.
    workspace.take(Agent("ops-1"), &logs)?;
    workspace.move_to(Agent("ops-1"), &logs, StatusType::Active)?;

    workspace.task(
        Human,
        &CreateTask {
            due_at: workspace.after_base(Span::days(12)),
            relations: related(RelationType::BlockedBy, bank_transfer),
            ..task(
                "DOCS",
                StatusType::Todo,
                "Describe payment by bank transfer",
            )
        },
    )?;

    for (lane, title) in [
        ("OPS", "Send an alarm when a disk is almost full"),
        ("DOCS", "Explain the sizes of shoes"),
        ("SHOP", "Remember the last delivery address"),
    ] {
        workspace.task(Human, &task(lane, StatusType::Todo, title))?;
    }

    Ok(())
}

fn yesterday(workspace: &SampleWorkspace, bank_transfer: &str) -> Result<(), SampleError> {
    workspace.go_to(Span::hours(30))?;

    let print = workspace.task(
        Agent("docs-1"),
        &task("DOCS", StatusType::Todo, "Make the help pages printable"),
    )?;

    workspace.take(Agent("docs-1"), &print)?;

    let photos = workspace.ask(
        Agent("docs-1"),
        &print,
        HUMAN,
        "Must a printed page contain the photos?",
    )?;

    workspace.go_to(Span::hours(28))?;
    workspace.reply(Human, photos, "No, only the text.", true)?;

    workspace.go_to(Span::hours(26))?;
    workspace.move_to(Agent("docs-1"), &print, StatusType::Done)?;

    workspace.go_to(Span::hours(20))?;

    let second_payment = workspace.task(
        Human,
        &CreateTask {
            priority: Some(Priority::Urgent),
            labels: labels(&["bug", "payment"]),
            description: Some("Two customers paid the same order two times.".to_owned()),
            ..task(
                "SHOP",
                StatusType::Todo,
                "Refuse a second payment of an order",
            )
        },
    )?;

    workspace.ask(
        Human,
        &second_payment,
        "agent",
        "Did the payment service send its message two times?",
    )?;
    workspace.task(
        Human,
        &task(
            "SHOP",
            StatusType::Todo,
            "Show the delivery date in the cart",
        ),
    )?;
    workspace.task(
        Human,
        &CreateTask {
            priority: Some(Priority::High),
            description: Some(format!(
                "Look at these tasks before the meeting:\n\n\
                 - #{bank_transfer}\n\
                 - #{second_payment}"
            )),
            ..task("OPS", StatusType::Todo, "Prepare the meeting about payment")
        },
    )?;

    Ok(())
}

fn today(workspace: &SampleWorkspace, importer: SampleActor) -> Result<(), SampleError> {
    workspace.go_to(Span::hours(9))?;
    import_emails(workspace, importer)?;

    workspace.go_to(Span::hours(4))?;

    let slow_page = workspace.task(
        Agent("shop-2"),
        &CreateTask {
            labels: labels(&["bug"]),
            ..task(
                "SHOP",
                StatusType::Triage,
                "The page of an order is slow on a phone",
            )
        },
    )?;

    workspace.comment(
        Human,
        &AddComment {
            // A customer said this on the phone.
            origin: Some(ExternalOrigin::External),
            ..comment(&slow_page, "My order needs a minute to open on my phone.")
        },
    )?;
    workspace.task(
        Agent("shop-2"),
        &CreateTask {
            relations: related(RelationType::RelatesTo, &slow_page),
            ..task("OPS", StatusType::Triage, "Measure the time of each page")
        },
    )?;
    workspace.task(
        Agent("shop-2"),
        &CreateTask {
            relations: related(RelationType::Duplicates, &slow_page),
            ..task(
                "SHOP",
                StatusType::Canceled,
                "Orders load slowly on a phone",
            )
        },
    )?;

    let messages = workspace.task(
        Agent("shop-2"),
        &task(
            "OPS",
            StatusType::Triage,
            "The payment service sends each message two times",
        ),
    )?;

    workspace.go_to(Span::hours(1))?;
    // The fault is in the shop, and not in the payment service.
    workspace.move_lane(Human, &messages, "SHOP")?;

    let empty_cart = workspace.task(
        Human,
        &CreateTask {
            labels: labels(&["bug"]),
            ..task(
                "SHOP",
                StatusType::Todo,
                "Correct the text of an empty cart",
            )
        },
    )?;

    workspace.take(Agent("shop-2"), &empty_cart)?;
    workspace.move_to(Agent("shop-2"), &empty_cart, StatusType::Active)?;
    workspace.ask(
        Agent("shop-2"),
        &empty_cart,
        HUMAN,
        "Which of the two texts do you want?\n\n\
         1. Your cart is empty.\n\
         2. There is nothing here yet.",
    )?;

    Ok(())
}

/// The importer makes one task from each email.
fn import_emails(workspace: &SampleWorkspace, importer: SampleActor) -> Result<(), SampleError> {
    for (order, title, text) in [
        (
            1042,
            "Where is my order 1042?",
            "Hello,\n\nmy order 1042 is not here yet. When does it come?\n\nKim",
        ),
        (
            1038,
            "Wrong size in order 1038",
            "Hello,\n\nthe shoes are too small. Can I get a different size?\n\nSam",
        ),
    ] {
        workspace.task(
            importer,
            &CreateTask {
                description: Some(text.to_owned()),
                external_ref: Some(format!("<order-{order}@mail.example>")),
                metadata: [
                    ("mail.folder".to_owned(), "support".into()),
                    ("shop.order".to_owned(), order.into()),
                ]
                .into(),
                ..task("SHOP", StatusType::Triage, title)
            },
        )?;
    }

    Ok(())
}

pub(super) fn labels(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

pub(super) fn related(
    relation_type: RelationType,
    other: &str,
) -> BTreeMap<&'static str, Vec<String>> {
    [(relation_type.name(), vec![other.to_owned()])].into()
}
