/// The start of a text on one line. The result has a maximum of `limit`
/// characters, and the last one is `…` if a part of the text is missing.
pub(crate) fn short_line(text: &str, limit: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");

    if line.chars().count() <= limit {
        return line;
    }

    line.chars()
        .take(limit.saturating_sub(1))
        .chain(['…'])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_becomes_one_line_with_a_maximum() {
        for (text, expected) in [("a\n\n b", "a b"), ("éééé", "éééé"), ("ééééé", "ééé…")]
        {
            assert_eq!(short_line(text, 4), expected);
        }
    }
}
