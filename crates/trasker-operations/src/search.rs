//! The search for objects by their words: `docs/design/queries.md`, "Search".

use serde_json::json;
use trasker_domain::{SearchText, access::Origin};
use trasker_protocol::{self as protocol, CommentedTask, FoundObject, Page, SearchRow};

use crate::{
    Answer, Context, PageRequest, Sender,
    access::reply_origin,
    collaboration::reply_parent,
    fields::{Fields, FromFields},
    page::ListIdentity,
    store::{ListedComment, Reader, SearchResult, SearchSelection, SearchedId, StoreError},
};

/// The maximum number of characters in an excerpt. A word can be very long.
const EXCERPT: usize = 200;

/// The checked form of [`protocol::Search`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct Search {
    pub text: SearchText,
    pub page: PageRequest,
}

impl FromFields for Search {
    type Call = protocol::Search;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let text = fields.required("text", SearchText::new);
        let page = PageRequest::from_fields(fields);

        Some(Self {
            text: text?,
            page: page?,
        })
    }
}

/// Finds the objects that have all words and that the caller can read.
pub fn search(context: Context<'_>, sender: &Sender, request: Search) -> Answer<Page<SearchRow>> {
    context.query(sender, request, |reader, caller, request| {
        let Search { text, page } = request;
        let words: Vec<_> = text.words().collect();
        let list = ListIdentity::new(caller.operation, &json!({"text": words}));
        let results = reader.search(&SearchSelection {
            text: &text,
            readable_lanes: &caller.readable_lanes(reader)?,
            readable_projects: &caller.readable_projects(reader)?,
            after: page.after(&list)?,
            limit: page.rows_to_load(),
        })?;
        let Page { items, next_cursor } = page.page(list, results, |result| result.place);
        let items: Result<_, StoreError> = items.iter().map(|result| row(reader, result)).collect();

        Ok(Page {
            items: items?,
            next_cursor,
        })
    })
}

fn row(reader: &dyn Reader, result: &SearchResult) -> Result<SearchRow, StoreError> {
    let (object, origin) = found_object(reader, result.object)?.ok_or_else(|| {
        StoreError::Damaged(format!(
            "the search index has an object that is missing: {}",
            result.place.id
        ))
    })?;

    Ok(SearchRow {
        object,
        excerpt: result.excerpt.as_deref().map(one_short_line),
        origin: reply_origin(origin),
    })
}

fn found_object(
    reader: &dyn Reader,
    object: SearchedId,
) -> Result<Option<(FoundObject, Origin)>, StoreError> {
    Ok(match object {
        SearchedId::Task(id) => reader.task(id)?.map(|saved| {
            let task = saved.task;
            let of_description = task.description().map(|description| description.origin);
            let object = FoundObject::Task {
                id: id.as_uuid(),
                key: task.key().to_string(),
                title: task.title().to_string(),
            };
            let origin = match of_description {
                Some(Origin::External) => Origin::External,
                _ => task.origin(),
            };

            (object, origin)
        }),
        SearchedId::Comment(id) => reader.comment(id)?.map(|listed| {
            let ListedComment { comment, task, .. } = listed;
            let id = id.as_uuid();
            let task = CommentedTask {
                id: comment.task().as_uuid(),
                key: task.to_string(),
            };
            let object = if comment.question().is_some() {
                FoundObject::Question { id, task }
            } else {
                FoundObject::Comment { id, task }
            };

            (object, comment.origin())
        }),
        SearchedId::Project(id) => reader.project(id)?.map(|project| {
            let object = FoundObject::Project {
                id: id.as_uuid(),
                name: project.name().to_string(),
                archived: project.is_archived(),
            };

            (object, Origin::Internal)
        }),
        SearchedId::Artifact(id) => reader.artifact(id)?.map(|listed| {
            let artifact = &listed.artifact;
            let object = FoundObject::Artifact {
                id: id.as_uuid(),
                title: artifact.title().to_string(),
                parent: reply_parent(artifact.parent().comment(), &listed.work),
                archived: artifact.is_archived(),
            };

            (object, artifact.origin())
        }),
    })
}

fn one_short_line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");

    match line.char_indices().nth(EXCERPT) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}
