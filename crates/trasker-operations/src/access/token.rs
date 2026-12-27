use std::collections::{BTreeMap, btree_map::Entry};

use serde_json::json;
use trasker_domain::{
    ActorId, Name, Timestamp, TokenId,
    access::{Actor, NewToken, Readable, Scope, Token, TokenKind, WorkspaceAdmins},
    events::ObjectType,
};
use trasker_protocol::{self as protocol, LinkedActor, NewSecret, Page, time_from_text};
use uuid::Uuid;

use super::{Secret, actor::find_actor};
use crate::{
    ActorReference, Answer, Context, PageRequest, Sender,
    caller::Caller,
    fields::{Fields, FromFields, Mistakes, Problem},
    page::ListIdentity,
    reply::Reply,
    store::{Change, Reader, StoreError, TokenSelection},
    work::time_text,
};

/// The checked form of [`protocol::CreateToken`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct CreateToken {
    pub actor: ActorReference,
    pub name: Option<Name>,
    pub kind: Option<TokenKind>,
    pub expires_at: Option<Timestamp>,
}

impl FromFields for CreateToken {
    type Call = protocol::CreateToken;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let actor = fields.required("actor", ActorReference::of_actor);
        let name = fields.optional("name", Name::new);
        let kind = fields.one_of("kind");
        let expires_at = fields.optional("expires_at", |text| time_from_text(&text));

        Some(Self {
            actor: actor?,
            name: name?,
            kind: kind?.map(requested_kind),
            expires_at: expires_at?,
        })
    }
}

/// Makes a token. The answer is the only place that ever contains its secret.
pub fn create_token(
    context: Context<'_>,
    sender: &Sender,
    request: CreateToken,
) -> Answer<protocol::CreatedToken> {
    let secret = Secret::generate();
    let answer = context.command_for(sender, request, |reader, caller, request| {
        let CreateToken {
            actor,
            name,
            kind,
            expires_at,
        } = request;

        let actor = find_actor(reader, &actor)?;
        let permit = caller.check(reader, Scope::Workspace)?;
        let hash = secret.as_ref().map_err(|error| *error)?.hash();

        let id = TokenId::new(context.ids.next());
        let new = NewToken {
            id,
            name,
            kind,
            created_at: caller.now,
            expires_at,
        };
        let token = Token::create(new, &actor)
            .map_err(|error| Mistakes::one("actor", Problem::new(error.to_string())))?;
        let mut changes = permit.changes();

        changes.add(context.ids, Change::NewToken(token, hash));

        Ok((changes, id))
    });

    answer.and_then(|token: protocol::Token| {
        Ok(protocol::CreatedToken {
            token,
            secret: NewSecret::new(secret?.expose()),
        })
    })
}

/// The checked form of [`protocol::RevokeToken`].
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct RevokeToken {
    pub token: TokenId,
}

impl FromFields for RevokeToken {
    type Call = protocol::RevokeToken;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let token = fields.required("token", |text| {
            Uuid::try_parse(&text)
                .map(TokenId::new)
                .map_err(|_| Problem::new("must be the identifier of a token"))
        });

        Some(Self { token: token? })
    }
}

/// Stops a token, from the next command.
pub fn revoke_token(
    context: Context<'_>,
    sender: &Sender,
    request: RevokeToken,
) -> Answer<protocol::Token> {
    context.command(sender, request, |reader, caller, request| {
        let (token, permit) = caller.token(reader, request.token)?;
        let revoked = token.revoke(&workspace_admins(reader)?, caller.now)?;
        let mut changes = permit.changes();

        changes.add(context.ids, Change::RevokedToken(revoked));

        Ok((changes, token.id()))
    })
}

/// Loads what each command needs that can end the access of an admin.
pub(super) fn workspace_admins(reader: &dyn Reader) -> Result<WorkspaceAdmins, StoreError> {
    let mut actors = Actors::new(reader);
    let tokens: Result<_, StoreError> = reader
        .admin_tokens()?
        .into_iter()
        .map(|token| Ok((actors.of(&token)?.clone(), token)))
        .collect();

    tokens.map(WorkspaceAdmins::new)
}

/// The checked form of [`protocol::ListTokens`].
#[derive(Clone, Debug, Default)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ListTokens {
    pub page: PageRequest,
}

impl FromFields for ListTokens {
    type Call = protocol::ListTokens;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            page: PageRequest::from_fields(fields)?,
        })
    }
}

/// Lists the tokens that the caller can read, from the oldest to the newest.
pub fn list_tokens(
    context: Context<'_>,
    sender: &Sender,
    request: ListTokens,
) -> Answer<Page<protocol::Token>> {
    context.query(sender, request, |reader, caller, ListTokens { page }| {
        let list = ListIdentity::new(caller.operation, &json!({}));
        let after = page
            .after(&list)?
            .map(|(time, id)| (Timestamp::from_unix_millis(time), TokenId::new(id)));
        let readable = caller
            .access
            .readable(ObjectType::Token, caller.actor(), &[]);
        let tokens = reader.tokens(&TokenSelection {
            actor: (readable != Readable::All).then(|| caller.actor()),
            after,
            limit: page.rows_to_load(),
        })?;
        let Page { items, next_cursor } = page.page(list, tokens, |token| {
            (token.created_at().unix_millis(), token.id().as_uuid())
        });
        let mut actors = Actors::new(reader);
        let items: Result<_, StoreError> = items
            .iter()
            .map(|token| reply(token, actors.of(token)?, caller.now))
            .collect();

        Ok(Page {
            items: items?,
            next_cursor,
        })
    })
}

impl Reply for protocol::Token {
    type Id = TokenId;

    const OBJECT: &'static str = "token";

    fn read(reader: &dyn Reader, caller: &Caller, id: TokenId) -> Result<Option<Self>, StoreError> {
        let token = reader.token(id)?.filter(|token| caller.can_read(token));

        token
            .map(|token| reply(&token, Actors::new(reader).of(&token)?, caller.now))
            .transpose()
    }
}

/// The actors of a list of tokens. It loads each one only one time.
struct Actors<'a> {
    reader: &'a dyn Reader,
    loaded: BTreeMap<Uuid, Actor>,
}

impl<'a> Actors<'a> {
    fn new(reader: &'a dyn Reader) -> Self {
        Self {
            reader,
            loaded: BTreeMap::new(),
        }
    }

    fn of(&mut self, token: &Token) -> Result<&Actor, StoreError> {
        let id: ActorId = token.actor();

        match self.loaded.entry(id.as_uuid()) {
            Entry::Occupied(found) => Ok(found.into_mut()),
            Entry::Vacant(missing) => {
                let actor = self
                    .reader
                    .actor(id)?
                    .ok_or_else(|| StoreError::Damaged("a token has no actor".to_owned()))?;

                Ok(missing.insert(actor))
            }
        }
    }
}

fn reply(token: &Token, actor: &Actor, now: Timestamp) -> Result<protocol::Token, StoreError> {
    Ok(protocol::Token {
        id: token.id().as_uuid(),
        name: token.name().to_string(),
        actor: LinkedActor {
            id: actor.id().as_uuid(),
            handle: actor.handle().to_string(),
        },
        kind: reply_kind(token.kind()),
        created_at: time_text(token.created_at())?,
        expires_at: token.expires_at().map(time_text).transpose()?,
        revoked_at: token.revoked_at().map(time_text).transpose()?,
        is_usable: token.check(actor, now).is_ok(),
    })
}

fn reply_kind(kind: TokenKind) -> protocol::TokenKind {
    match kind {
        TokenKind::Human => protocol::TokenKind::Human,
        TokenKind::Agent => protocol::TokenKind::Agent,
    }
}

fn requested_kind(kind: protocol::TokenKind) -> TokenKind {
    match kind {
        protocol::TokenKind::Human => TokenKind::Human,
        protocol::TokenKind::Agent => TokenKind::Agent,
    }
}
