//! The pages of all lists: `docs/design/queries.md`, "Pages".

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use trasker_protocol::{MAX_PAGE_ROWS, Operation, Page, USUAL_PAGE_ROWS};

use crate::{
    OperationError,
    fields::{Fields, Problem},
};

/// The checked form of [`trasker_protocol::PageRequest`].
#[derive(Clone, Debug)]
pub struct PageRequest {
    rows: u32,
    after: Option<Cursor>,
}

/// Names one list, with its filters and its order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ListIdentity(String);

/// A place in one list. The caller gets it as one text.
#[derive(Clone, Debug)]
struct Cursor {
    list: ListIdentity,
    /// The sort values of the last row. Each list has its own form.
    place: Value,
}

impl Default for PageRequest {
    fn default() -> Self {
        Self {
            rows: USUAL_PAGE_ROWS,
            after: None,
        }
    }
}

impl PageRequest {
    pub(crate) fn from_fields(fields: &mut Fields) -> Option<Self> {
        let rows = fields.number("limit", 1..=MAX_PAGE_ROWS);
        let after = fields.optional("after", |text| {
            Cursor::parse(&text)
                .ok_or_else(|| Problem::new("is not a cursor. Copy the full next_cursor of a page"))
        });

        Some(Self {
            rows: rows?.unwrap_or(USUAL_PAGE_ROWS),
            after: after?,
        })
    }

    /// The sort values of the row before the page. On the first page, there are
    /// none.
    pub(crate) fn after<P: DeserializeOwned>(
        &self,
        list: &ListIdentity,
    ) -> Result<Option<P>, OperationError> {
        let Some(cursor) = &self.after else {
            return Ok(None);
        };

        if cursor.list != *list {
            return Err(OperationError::CursorMismatch);
        }

        P::deserialize(&cursor.place)
            .map(Some)
            .map_err(|_| OperationError::CursorMismatch)
    }

    /// The number of rows to load. The row after the page shows that there are
    /// more, and the caller does not get it.
    pub(crate) fn rows_to_load(&self) -> u32 {
        self.rows + 1
    }

    /// Makes the page from the loaded rows. `place` gives the sort values of a
    /// row, in the form that `after` reads.
    pub(crate) fn page<T, P: Serialize>(
        &self,
        list: ListIdentity,
        rows: impl IntoIterator<Item = T>,
        place: impl FnOnce(&T) -> P,
    ) -> Page<T> {
        let mut rows = rows.into_iter();
        let items: Vec<T> = rows.by_ref().take(self.rows as usize).collect();
        let has_more = rows.next().is_some();
        let next_cursor = items.last().filter(|_| has_more).map(|row| {
            let cursor = Cursor {
                list,
                place: json!(place(row)),
            };

            cursor.to_text()
        });

        Page { items, next_cursor }
    }
}

impl ListIdentity {
    /// `filters` has each filter that the caller used, and the order if it is
    /// not the usual one. Leave out what the caller did not use: a new filter
    /// then does not change the cursors of a list without it.
    pub(crate) fn new(operation: Operation, filters: &Value) -> Self {
        let text = json!([operation.entry().path, filters]).to_string();
        let hash = Sha256::digest(text.as_bytes());

        // It finds mistakes and not attacks: a false cursor gives no access.
        Self(BASE64_URL_SAFE_NO_PAD.encode(&hash[..9]))
    }
}

impl Cursor {
    /// The text needs no quotes in a shell or a URL, and never starts with a
    /// hyphen.
    fn to_text(&self) -> String {
        BASE64_URL_SAFE_NO_PAD.encode(json!([self.list.0, self.place]).to_string())
    }

    fn parse(text: &str) -> Option<Self> {
        let bytes = BASE64_URL_SAFE_NO_PAD.decode(text).ok()?;
        let (list, place) = serde_json::from_slice(&bytes).ok()?;

        Some(Self {
            list: ListIdentity(list),
            place,
        })
    }
}
