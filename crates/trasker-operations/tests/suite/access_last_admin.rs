//! The commands that can end the access of the last workspace admin.

use std::{
    sync::{Barrier, Mutex},
    thread,
};

use serde_json::{Value, json};
use trasker_domain::{
    Timestamp,
    access::{Handle, Level, Scope},
};
use trasker_operations::{
    Answer, Context, RandomIdentifiers, Sender, SystemClock,
    access::{deactivate_actor, list_tokens, revoke_grant, revoke_token, update_workspace},
    store::Store,
};
use trasker_protocol::{ErrorBody, ErrorClass};

use crate::common::{NOW, TestWorkspace, all_events, read};

/// A command that can end the access of an admin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Grant,
    Actor,
    Token,
}

impl End {
    const ALL: [Self; 3] = [Self::Grant, Self::Actor, Self::Token];

    /// The type of the object that the command ends.
    fn object(self) -> &'static str {
        match self {
            Self::Grant => "grant",
            Self::Actor => "actor",
            Self::Token => "token",
        }
    }

    /// The request that ends the access of this actor. It has one token.
    fn request(self, workspace: &TestWorkspace, actor: &str) -> Value {
        match self {
            Self::Grant => json!({"grant": admin_grant(workspace, actor)}),
            Self::Actor => json!({"actor": actor}),
            Self::Token => json!({"token": only_token(workspace, actor)}),
        }
    }

    fn send(self, context: Context<'_>, sender: &Sender, request: &Value) -> Result<(), ErrorBody> {
        match self {
            Self::Grant => done(revoke_grant(context, sender, read(request).unwrap())),
            Self::Actor => done(deactivate_actor(context, sender, read(request).unwrap())),
            Self::Token => done(revoke_token(context, sender, read(request).unwrap())),
        }
    }
}

fn done<T>(answer: Answer<T>) -> Result<(), ErrorBody> {
    answer.result.map(|_| ()).map_err(|error| error.body())
}

fn admin_grant(workspace: &TestWorkspace, actor: &str) -> String {
    let actor = workspace.actor(&Handle::new(actor).unwrap());
    let grants = workspace.test.store.reader().unwrap().grants(actor);

    grants
        .unwrap()
        .iter()
        .find(|grant| (grant.level(), grant.scope()) == (Level::Admin, Scope::Workspace))
        .unwrap()
        .id()
        .to_string()
}

fn only_token(workspace: &TestWorkspace, actor: &str) -> String {
    let request = read(&json!({})).unwrap();
    let tokens = list_tokens(workspace.context(), &workspace.human(), request);
    let tokens = tokens.result.unwrap().items;
    let mut ids = tokens
        .iter()
        .filter(|token| token.actor.handle == actor)
        .map(|token| token.id.to_string());
    let id = ids.next().unwrap();

    assert_eq!(ids.next(), None);

    id
}

/// Says if the sender still has the access of a workspace admin.
fn is_admin(workspace: &TestWorkspace, sender: &Sender) -> bool {
    let request = read(&json!({"name": "personal"})).unwrap();

    done(update_workspace(workspace.context(), sender, request)).is_ok()
}

/// What the actor `agent` is, beside the admin `greg`.
#[derive(Clone, Copy, Debug)]
enum Other {
    NoAdmin,
    AdminBefore,
    Deactivated,
    WithRevokedToken,
    WithExpiredToken,
    Usable,
}

fn with_other(other: Other) -> TestWorkspace {
    let mut workspace = TestWorkspace::new();

    if !matches!(other, Other::NoAdmin) {
        workspace.give_agent(Level::Admin, Scope::Workspace);
    }

    match other {
        Other::NoAdmin | Other::Usable => {}
        Other::AdminBefore => workspace.revoke_all_of_agent(),
        Other::Deactivated => workspace.deactivate("agent"),
        Other::WithRevokedToken => workspace.revoke_token(&only_token(&workspace, "agent")),
        Other::WithExpiredToken => {
            workspace.revoke_token(&only_token(&workspace, "agent"));
            workspace.add_token("agent", &json!({"expires_at": "2027-01-15T08:00:00.001Z"}));
            workspace.set_time(Timestamp::from_unix_millis(NOW.unix_millis() + 1));
        }
    }

    workspace
}

#[test]
fn no_command_ends_the_access_of_the_last_usable_admin() {
    for end in End::ALL {
        for other in [
            Other::NoAdmin,
            Other::AdminBefore,
            Other::Deactivated,
            Other::WithRevokedToken,
            Other::WithExpiredToken,
        ] {
            let workspace = with_other(other);
            let human = workspace.human();
            let request = end.request(&workspace, "greg");
            let before = all_events(&workspace);
            let refused = end.send(workspace.context(), &human, &request).unwrap_err();

            assert_eq!(
                (refused.class, refused.code.as_str()),
                (ErrorClass::Refused, "last_one"),
                "{end:?} {other:?}"
            );
            assert_eq!(refused.details["object"], end.object());
            assert_eq!(all_events(&workspace), before);
            assert!(is_admin(&workspace, &human));
        }

        let workspace = with_other(Other::Usable);
        let human = workspace.human();
        let request = end.request(&workspace, "greg");

        end.send(workspace.context(), &human, &request).unwrap();
        assert!(!is_admin(&workspace, &human), "{end:?}");
        assert!(is_admin(&workspace, &workspace.agent()), "{end:?}");
    }
}

#[test]
fn two_parallel_commands_cannot_remove_the_last_two_admins() {
    for first in End::ALL {
        for second in End::ALL {
            // Each one ends its own access, or that of the other one.
            for own in [true, false] {
                for _ in 0..3 {
                    end_in_parallel(first, second, own);
                }
            }
        }
    }
}

fn end_in_parallel(first: End, second: End, own: bool) {
    let workspace = with_other(Other::Usable);
    let senders = [workspace.agent(), workspace.human()];
    let targets = if own {
        ["agent", "greg"]
    } else {
        ["greg", "agent"]
    };
    let requests = [
        first.request(&workspace, targets[0]),
        second.request(&workspace, targets[1]),
    ];
    let store: &dyn Store = &workspace.test.store;
    let artifacts = &workspace.test.artifacts;
    let start = Barrier::new(2);
    let results = Mutex::new(Vec::new());

    thread::scope(|scope| {
        for ((end, sender), request) in [first, second].into_iter().zip(&senders).zip(&requests) {
            let (start, results) = (&start, &results);

            scope.spawn(move || {
                let context = Context {
                    store,
                    clock: &SystemClock,
                    ids: &RandomIdentifiers,
                    artifacts,
                };

                start.wait();

                let result = end.send(context, sender, request);
                let code = result.map_or_else(|error| error.code, |()| "done".to_owned());

                results.lock().unwrap().push(code);
            });
        }
    });

    let results = results.into_inner().unwrap();
    let refused: Vec<_> = results.iter().filter(|code| *code != "done").collect();
    // If the first one ended the access of the second one, the second one has no
    // access to the object, or no token.
    let expected: &[&str] = if own {
        &["last_one"]
    } else {
        &["access_denied", "not_found", "token_invalid"]
    };

    assert!(
        refused.len() == 1 && expected.contains(&refused[0].as_str()),
        "{first:?} {second:?} own {own}: {results:?}"
    );

    let admins = senders.iter().filter(|sender| is_admin(&workspace, sender));

    assert_eq!(admins.count(), 1, "{first:?} {second:?} own {own}");
}
