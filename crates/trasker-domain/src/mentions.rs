use std::{collections::HashSet, hash::Hash, ops::Range};

use pulldown_cmark::{Event, Parser, Tag};

use crate::{LongText, access::Handle, work::TaskKey};

/// The tasks and the actors that a text names, such as `#EMAIL-12` and `@greg`.
///
/// It knows only the text. A name can belong to nothing in the workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mentions {
    tasks: Vec<TaskKey>,
    actors: Vec<Handle>,
}

impl Mentions {
    /// Finds the mentions in a Markdown text, but not those in its code.
    #[must_use]
    pub fn in_text(text: &LongText) -> Self {
        let text = text.as_str();
        let mut mentions = Self::default();

        // Most texts have no mention, and then no one needs the Markdown.
        if !text.contains(['#', '@']) {
            return mentions;
        }

        let mut code = code(text).into_iter().peekable();

        for (start, sign) in text.match_indices(['#', '@']) {
            while code.next_if(|code| code.end <= start).is_some() {}

            if code.peek().is_some_and(|code| code.contains(&start)) {
                continue;
            }

            let (before, after) = (&text[..start], &text[start + sign.len()..]);

            if before.ends_with(joins_a_sign) {
                continue;
            }

            let Some(name) = name_at_start(after) else {
                continue;
            };

            if sign == "#" {
                let key = TaskKey::parse(&name.to_ascii_uppercase());

                mentions.tasks.extend(key);
            } else {
                let handle = Handle::new(name.to_ascii_lowercase());

                mentions.actors.extend(handle);
            }
        }

        keep_first(&mut mentions.tasks);
        keep_first(&mut mentions.actors);

        mentions
    }

    /// The keys of the tasks, in the order of the text. Each one comes one time.
    #[must_use]
    pub fn tasks(&self) -> &[TaskKey] {
        &self.tasks
    }

    /// The handles of the actors, in the order of the text. Each one comes one
    /// time.
    #[must_use]
    pub fn actors(&self) -> &[Handle] {
        &self.actors
    }
}

/// The places of the code blocks and the code in lines, in order.
fn code(text: &str) -> Vec<Range<usize>> {
    Parser::new(text)
        .into_offset_iter()
        .filter(|(event, _)| matches!(event, Event::Code(_) | Event::Start(Tag::CodeBlock(_))))
        .map(|(_, place)| place)
        .collect()
}

/// Says that a `#` or `@` after this character is a part of something longer,
/// such as a web address.
fn joins_a_sign(character: char) -> bool {
    is_of_name(character) || matches!(character, '.' | '/' | '#' | '@')
}

fn is_of_name(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '-')
}

/// Gives the longest possible name. If the name of a mention ended earlier, a
/// character that cannot follow it would come next.
fn name_at_start(text: &str) -> Option<&str> {
    let end = text
        .find(|character| !is_of_name(character))
        .unwrap_or(text.len());
    let (name, rest) = text.split_at(end);
    let continues = rest
        .strip_prefix('.')
        .is_some_and(|rest| rest.starts_with(char::is_alphanumeric));

    (!continues).then_some(name)
}

fn keep_first<T: Clone + Eq + Hash>(names: &mut Vec<T>) {
    let mut found = HashSet::new();

    names.retain(|name| found.insert(name.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<String> {
        let mentions = Mentions::in_text(&LongText::new(text).unwrap());
        let tasks = mentions.tasks().iter().map(ToString::to_string);

        tasks
            .chain(mentions.actors().iter().map(ToString::to_string))
            .collect()
    }

    #[test]
    fn each_row_of_the_table_in_the_design_gives_its_result() {
        for (text, expected) in [
            ("(#email-12)", &["EMAIL-12"][..]),
            ("Ask @greg.", &["greg"]),
            ("page#email-12", &[]),
            ("#EMAIL-12abc", &[]),
            ("bob@greg.com", &[]),
            ("@greg.com", &[]),
        ] {
            assert_eq!(found(text), expected, "{text}");
        }
    }

    #[test]
    fn the_characters_around_a_name_decide_if_it_is_a_mention() {
        for text in [
            "#ENG-1",
            "#ENG-1.",
            "#ENG-1. Next",
            "#ENG-1...",
            "#ENG-1, or",
            "see:#eng-1",
            "**#Eng-1**",
            "x\n#ENG-1\r\ny",
            "[a](#ENG-1)",
            "#ENG-1#",
            "é #ENG-1!",
        ] {
            assert_eq!(found(text), ["ENG-1"], "{text}");
        }

        for text in [
            "1#ENG-1",
            "é#ENG-1",
            "_#ENG-1",
            "-#ENG-1",
            ".#ENG-1",
            "https://example.com/#ENG-1",
            "##ENG-1",
            "@#ENG-1",
            "#ENG-1_",
            "#ENG-1-",
            "#ENG-1-2",
            "#ENG-1é",
            "#ENG-1.5",
            "#ENG-1.é",
            "#ENG-0",
            "#ENG-01",
            "#ENG-99999999999",
            "#ENG",
            "# ENG-1",
            "#",
        ] {
            assert_eq!(found(text), [""; 0], "{text}");
        }

        for (text, expected) in [
            ("@Greg-Joy, and", &["greg-joy"][..]),
            ("@greg-", &[]),
            ("@greg_", &[]),
            ("@1greg", &[]),
            ("@@greg", &[]),
        ] {
            assert_eq!(found(text), expected, "{text}");
        }
    }

    #[test]
    fn code_has_no_mentions() {
        for code in [
            "`#ENG-1`",
            "`` ` #ENG-1 ``",
            "`two\nlines #ENG-1`",
            "```\n#ENG-1\n```",
            "~~~ #ENG-1\n#ENG-1\n~~~",
            "```\n#ENG-1 to the end",
            "    #ENG-1",
            "- a\n\n      #ENG-1",
            "> ```\n> #ENG-1\n> ```",
        ] {
            assert_eq!(found(code), [""; 0], "{code}");

            // The text around the code is not code.
            let mixed = format!("#ENG-2\n\n{code}");

            assert_eq!(found(&mixed), ["ENG-2"], "{mixed}");
        }

        for text in [
            "`a` #ENG-1 `b`",
            "\\`#ENG-1\\`",
            "`#ENG-1",
            "a\n    #ENG-1",
            "```\na\n```\n#ENG-1",
        ] {
            assert_eq!(found(text), ["ENG-1"], "{text}");
        }
    }

    #[test]
    fn many_mentions_of_one_name_count_one_time() {
        assert_eq!(
            found("#ENG-2 @greg #ENG-1 #eng-2 @Greg"),
            ["ENG-2", "ENG-1", "greg"]
        );
    }
}
