use std::fmt;

use thiserror::Error;

/// A color that a client can show with an object, such as `#d73a4a`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Color(String);

/// The text is not a color.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("must be # and 6 hexadecimal digits, such as #d73a4a")]
pub struct ColorError;

impl Color {
    /// Accepts a color in the correct format.
    ///
    /// # Errors
    ///
    /// Refuses each other form, such as a name or 3 digits.
    pub fn new(text: impl Into<String>) -> Result<Self, ColorError> {
        let text = text.into();
        let digits = text.strip_prefix('#').ok_or(ColorError)?;

        if digits.len() != 6 || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return Err(ColorError);
        }

        Ok(Self(text))
    }

    /// The color, as the caller wrote it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Color {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_has_six_hexadecimal_digits() {
        for text in ["#d73a4a", "#D73A4A", "#000000"] {
            assert_eq!(Color::new(text).unwrap().as_str(), text);
        }

        for text in [
            "", "#", "d73a4a", "#d73", "#d73a4a0", "#d73a4g", "red", "#äää",
        ] {
            assert_eq!(Color::new(text), Err(ColorError), "{text}");
        }
    }
}
