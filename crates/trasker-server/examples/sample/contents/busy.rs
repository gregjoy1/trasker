//! A small company with a web shop. Its steps are in the order of their times.
//! Each build step adds its own objects.

use trasker_protocol::{CreateTask, ExternalOrigin, Priority, StatusType};

use super::{
    SampleError,
    past::Span,
    workspace::{
        SampleWorkspace,
        Sender::{Agent, Human},
        task,
    },
};

pub(crate) const STARTED: Span = Span::days(45);

pub(crate) fn fill(workspace: &SampleWorkspace) -> Result<(), SampleError> {
    make_lanes(workspace)?;
    first_weeks(workspace)?;
    last_week(workspace)?;
    today(workspace)
}

fn make_lanes(workspace: &SampleWorkspace) -> Result<(), SampleError> {
    workspace.lane("SHOP", "Web shop", "The shop that customers see.")?;
    workspace.lane("OPS", "Operations", "Servers, payments and backups.")?;

    workspace.go_to(Span::days(40))?;
    workspace.lane("DOCS", "Documentation", "Help pages for customers.")
}

fn first_weeks(workspace: &SampleWorkspace) -> Result<(), SampleError> {
    workspace.go_to(Span::days(38))?;
    workspace.task(
        Human,
        &CreateTask {
            priority: Some(Priority::High),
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

    workspace.go_to(Span::days(19))?;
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
    )
}

fn last_week(workspace: &SampleWorkspace) -> Result<(), SampleError> {
    workspace.go_to(Span::days(7))?;
    workspace.task(
        Human,
        &CreateTask {
            priority: Some(Priority::High),
            due_at: workspace.after_base(Span::days(5)),
            ..task(
                "SHOP",
                StatusType::Active,
                "Accept payment by bank transfer",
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

    workspace.go_to(Span::days(5))?;
    workspace.task(
        Agent("shop-1"),
        &CreateTask {
            description: Some("The search finds `shoe`, but not `shoes`.".to_owned()),
            ..task("SHOP", StatusType::Review, "Find the plural of a word")
        },
    )?;
    workspace.task(
        Human,
        &task("DOCS", StatusType::Review, "Correct the delivery times"),
    )?;

    workspace.go_to(Span::days(3))?;
    workspace.task(
        Agent("ops-1"),
        &task("OPS", StatusType::Active, "Delete logs after 30 days"),
    )?;
    workspace.task(
        Human,
        &CreateTask {
            due_at: workspace.after_base(Span::days(12)),
            ..task(
                "DOCS",
                StatusType::Todo,
                "Describe payment by bank transfer",
            )
        },
    )
}

fn today(workspace: &SampleWorkspace) -> Result<(), SampleError> {
    workspace.go_to(Span::hours(20))?;
    workspace.task(
        Human,
        &CreateTask {
            priority: Some(Priority::Urgent),
            description: Some("Two customers paid the same order two times.".to_owned()),
            ..task(
                "SHOP",
                StatusType::Todo,
                "Refuse a second payment of an order",
            )
        },
    )?;
    workspace.task(
        Human,
        &task(
            "SHOP",
            StatusType::Todo,
            "Show the delivery date in the cart",
        ),
    )?;

    workspace.go_to(Span::hours(9))?;
    workspace.task(
        Agent("mail-1"),
        &CreateTask {
            description: Some(
                "Hello,\n\nmy order 1042 is not here yet. When does it come?\n\nKim".to_owned(),
            ),
            origin: Some(ExternalOrigin::External),
            external_ref: Some("<order-1042@mail.example>".to_owned()),
            metadata: [
                ("mail.folder".to_owned(), "support".into()),
                ("shop.order".to_owned(), 1042.into()),
            ]
            .into(),
            ..task("SHOP", StatusType::Triage, "Where is my order 1042?")
        },
    )?;

    workspace.go_to(Span::hours(4))?;
    workspace.task(
        Agent("shop-2"),
        &task(
            "SHOP",
            StatusType::Triage,
            "The page of an order is slow on a phone",
        ),
    )?;
    workspace.task(
        Agent("shop-2"),
        &task(
            "OPS",
            StatusType::Triage,
            "The payment service sends each message two times",
        ),
    )
}
