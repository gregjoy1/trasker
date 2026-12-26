//! The steps that all operations share: open the store, check the token and
//! find the access of the caller.

use trasker_domain::{
    Name, Timestamp,
    access::{Access, Scope, Token, TokenInvalid},
    events::Cause,
};
use trasker_protocol::Operation;

use crate::{
    Clock, Identifiers, OperationError,
    access::SecretHash,
    store::{Changes, Position, Reader, Store, StoreError},
};

/// What an operation uses from outside.
#[expect(missing_debug_implementations, reason = "the traits do not have it")]
#[derive(Clone, Copy)]
pub struct Context<'a> {
    /// Holds the state and the events.
    pub store: &'a dyn Store,
    /// Gives the time of the command.
    pub clock: &'a dyn Clock,
    /// Gives the identifiers of new objects and events.
    pub ids: &'a dyn Identifiers,
}

/// What a request says about its sender. No one checked it yet.
#[derive(Clone, Debug)]
pub struct Credentials {
    /// The hash of the secret.
    pub token: SecretHash,
    /// The worker that sends the request. It proves nothing.
    pub session: Option<Name>,
}

/// The result of an operation, together with the facts that each reply gives.
#[derive(Debug)]
#[must_use]
pub struct Answer<T> {
    /// The reply, or the reason that there is none.
    pub result: Result<T, OperationError>,
    /// Says that the actor has no grants. It is false if the token is not
    /// valid.
    pub has_no_grants: bool,
    /// The state that a query read. A command has none.
    pub position: Option<Position>,
}

/// The actor that sent a request, in the transaction of its operation.
pub(crate) struct Caller {
    pub(crate) access: Access,
    token: Token,
    session: Option<Name>,
    now: Timestamp,
}

impl Context<'_> {
    /// Runs a command in one write transaction, and saves it.
    ///
    /// The steps only read. They return the changes, and a function that reads
    /// the reply from the state after these changes. That function runs before
    /// the commit, so an error always means that nothing is saved.
    pub(crate) fn command<T, R>(
        &self,
        credentials: &Credentials,
        steps: impl FnOnce(&dyn Reader, &Caller) -> Result<(Changes, R), OperationError>,
    ) -> Answer<T>
    where
        R: FnOnce(&dyn Reader) -> Result<T, StoreError>,
    {
        let opened = self.store.writer().map_err(OperationError::from);
        // After the transaction starts, so a wait does not make the time old.
        let now = self.clock.now();
        let started = opened.and_then(|writer| {
            let caller = Caller::find(&*writer, credentials, now)?;

            Ok((writer, caller))
        });

        match started {
            Ok((writer, caller)) => Answer {
                result: steps(&*writer, &caller).and_then(|(changes, read_reply)| {
                    let prepared = writer.prepare(changes)?;
                    let reply = read_reply(&*prepared)?;

                    prepared.commit()?;

                    Ok(reply)
                }),
                has_no_grants: caller.access.is_empty(),
                position: None,
            },
            Err(error) => Answer::failed(error),
        }
    }

    /// Runs the steps of a query on one fixed state.
    pub(crate) fn query<T>(
        &self,
        credentials: &Credentials,
        steps: impl FnOnce(&dyn Reader, &Caller) -> Result<T, OperationError>,
    ) -> Answer<T> {
        let started = self
            .store
            .reader()
            .map_err(OperationError::from)
            .and_then(|reader| {
                let caller = Caller::find(&*reader, credentials, self.clock.now())?;
                let position = reader.position()?;

                Ok((reader, caller, position))
            });

        match started {
            Ok((reader, caller, position)) => Answer {
                result: steps(&*reader, &caller),
                has_no_grants: caller.access.is_empty(),
                position: Some(position),
            },
            Err(error) => Answer::failed(error),
        }
    }
}

impl<T> Answer<T> {
    fn failed(error: OperationError) -> Self {
        Self {
            result: Err(error),
            has_no_grants: false,
            position: None,
        }
    }
}

impl Caller {
    fn find(
        reader: &dyn Reader,
        credentials: &Credentials,
        now: Timestamp,
    ) -> Result<Self, OperationError> {
        let token = reader
            .token_by_hash(&credentials.token)?
            .ok_or(TokenInvalid)?;
        let actor = reader
            .actor(token.actor())?
            .ok_or_else(|| StoreError::Damaged("a token has no actor".to_owned()))?;

        token.check(&actor, now)?;

        Ok(Self {
            access: Access::new(reader.grants(actor.id())?),
            token,
            session: credentials.session.clone(),
            now,
        })
    }

    /// Checks that the caller has the level of the operation in this scope.
    pub(crate) fn check(&self, operation: Operation, scope: Scope) -> Result<(), OperationError> {
        match operation.entry().level {
            Some(level) if !self.access.permits(level, scope) => {
                Err(OperationError::AccessDenied { level, scope })
            }
            _ => Ok(()),
        }
    }

    /// Starts the changes of the command. The caller is their cause.
    pub(crate) fn changes(&self) -> Changes {
        let cause = Cause {
            actor: self.token.actor(),
            session: self.session.clone(),
            token: Some((self.token.id(), self.token.kind())),
            caused_by: None,
            request_id: None,
        };

        Changes::new(cause, self.now)
    }
}
