use crate::{error::ClientError, output::print_text};

const GUIDE: &str = include_str!("guide.md");

/// Reads no configuration, so that the guide also helps with a broken setup.
pub(super) fn run() -> Result<(), ClientError> {
    print_text(GUIDE)
}

#[cfg(test)]
mod tests {
    use clap::{Parser, error::ErrorKind};
    use pulldown_cmark::{Event, Tag, TagEnd};

    use super::*;
    use crate::arguments::Arguments;

    const SKILL: &str = include_str!("../../../../skills/trasker/SKILL.md");
    const DESIGN: &str = include_str!("../../../../docs/design/guide.md");

    /// Gives the text of each code block.
    fn code_blocks(markdown: &str) -> Vec<String> {
        let mut blocks = Vec::new();
        let mut in_block = false;

        for event in pulldown_cmark::Parser::new(markdown) {
            match event {
                Event::Start(Tag::CodeBlock(_)) => {
                    in_block = true;
                    blocks.push(String::new());
                }
                Event::End(TagEnd::CodeBlock) => in_block = false,
                Event::Text(text) if in_block => blocks.last_mut().unwrap().push_str(&text),
                _ => {}
            }
        }

        blocks
    }

    /// Gives each `trasker` command in the code of a text. The name alone and
    /// the commands of `trasker-server` do not count.
    fn commands(markdown: &str) -> Vec<String> {
        let lines = code_blocks(markdown).into_iter().flat_map(|block| {
            block
                .replace("\\\n", " ")
                .lines()
                .map(|line| line.trim().to_owned())
                .collect::<Vec<_>>()
        });
        let spans = pulldown_cmark::Parser::new(markdown).filter_map(|event| match event {
            Event::Code(text) => Some(text.to_string()),
            _ => None,
        });

        lines
            .chain(spans)
            .filter(|code| code.starts_with("trasker "))
            .collect()
    }

    fn is_accepted(command: &str) -> bool {
        let Some(words) = shlex::split(command) else {
            return false;
        };

        match Arguments::try_parse_from(words) {
            Ok(_) => true,
            Err(error) => error.kind() == ErrorKind::DisplayHelp,
        }
    }

    fn refused_commands(markdown: &str) -> Vec<String> {
        commands(markdown)
            .into_iter()
            .filter(|command| !is_accepted(command))
            .collect()
    }

    #[test]
    fn the_test_finds_each_command_in_a_text() {
        let text = "Run `trasker guide` or `trasker-server list` with `trasker`.\n\n\
                    1. Then:\n\n   ```sh\n   trasker task show A-1 \\\n     --json\n   \
                    trasker lane list\n   ls\n   ```\n";

        assert_eq!(
            commands(text),
            [
                "trasker task show A-1    --json",
                "trasker lane list",
                "trasker guide"
            ]
        );
    }

    #[test]
    fn the_parser_accepts_each_command_in_the_guide_and_the_skill() {
        assert_eq!(refused_commands(GUIDE), [""; 0]);
        assert_eq!(refused_commands(SKILL), [""; 0]);
        assert_eq!(commands(SKILL), ["trasker guide"]);
    }

    /// Gives the place of the command in the guide. Code blocks come first.
    fn place_of(command: &str) -> Option<usize> {
        commands(GUIDE)
            .iter()
            .position(|found| found.starts_with(command))
    }

    #[test]
    fn the_guide_starts_with_the_summary() {
        assert_eq!(place_of("trasker summary"), Some(0));
    }

    #[test]
    fn an_agent_leaves_a_comment_before_it_moves_and_releases_the_task() {
        let comment = place_of("trasker comment add").unwrap();
        let release = place_of("trasker task release").unwrap();
        let steps = &commands(GUIDE)[comment..=release];

        assert_eq!(steps.len(), 3);
        assert!(steps[1].contains("--type todo"));
    }

    #[test]
    fn the_guide_teaches_how_to_ask_and_how_to_find_the_reply() {
        let ask = place_of("trasker question ask").unwrap();
        let show = place_of("trasker question show").unwrap();

        assert!(ask < show);
    }

    #[test]
    fn a_wrong_flag_in_any_command_is_found() {
        for command in commands(GUIDE) {
            let wrong = format!("```sh\n{command} --wrong-flag\n```\n");

            // The parser stops at `--help`, before it reads the next flag.
            if !command.ends_with("--help") {
                assert_eq!(refused_commands(&wrong).len(), 1, "{command}");
            }
        }

        let guide = GUIDE.replace("--expected-taken-at", "--expected-start");

        assert_eq!(refused_commands(&guide).len(), 1);
    }

    #[test]
    fn the_skill_has_the_text_in_the_design() {
        assert!(code_blocks(DESIGN).contains(&SKILL.to_owned()));
    }
}
