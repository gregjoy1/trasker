//! The SQL for a text search.

use trasker_domain::SearchText;

/// A text in the form of the index. In quotes, no character and no word of the
/// caller is an operator. The index ignores a word without a letter or a digit.
pub(super) struct Words {
    /// Finds the objects that have all words.
    pub(super) anywhere: String,
    /// Finds those that have all words in the title.
    pub(super) in_title: String,
}

impl Words {
    /// Gives `None` if the text has no word.
    pub(super) fn of(text: &SearchText) -> Option<Self> {
        let words: Vec<_> = text
            .words()
            .map(|word| format!("\"{}\"", word.replace('"', "\"\"")))
            .collect();

        if words.is_empty() {
            return None;
        }

        let anywhere = words.join(" ");

        Some(Self {
            in_title: format!("title : ({anywhere})"),
            anywhere,
        })
    }
}

/// The parameters are `anywhere`, `in_title`, the readable lanes and projects, the
/// two values of the place before the page, and the limit.
///
/// It makes the excerpts last, because each one reads the full text of its object.
/// `CROSS JOIN` makes the index the first table.
pub(super) const QUERY: &str = "WITH page AS MATERIALIZED (
        SELECT entries.number, entries.object, entries.object_id,
            entries.number IN (SELECT rowid FROM search WHERE search MATCH ?2) AS is_in_title
        FROM search
        CROSS JOIN search_entries AS entries ON entries.number = search.rowid
        LEFT JOIN tasks ON tasks.id = entries.task_id
        WHERE search MATCH ?1
            AND (tasks.lane_id IN (SELECT value FROM json_each(?3))
                OR entries.project_id IN (SELECT value FROM json_each(?4)))
            AND (?5 IS NULL OR (is_in_title, entries.object_id) < (?5, ?6))
        ORDER BY is_in_title DESC, entries.object_id DESC LIMIT ?7
     )
     SELECT object, object_id, is_in_title,
        (SELECT snippet(search, 1, '', '', '…', 16) FROM search
         WHERE search MATCH ?1 AND rowid = page.number) AS excerpt
     FROM page
     ORDER BY is_in_title DESC, object_id DESC";
