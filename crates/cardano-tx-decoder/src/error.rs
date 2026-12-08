//! The error type shared by every decoder in this crate.

use std::borrow::Cow;
use std::fmt;

/// Result alias used throughout the crate.
pub type Result<T> = std::result::Result<T, DecodeError>;

/// A failure to decode transaction CBOR.
///
/// It records the byte offset at which decoding stopped and the chain of
/// structures that were being read, outermost first, so that a message reads
/// like `at byte 212 (body > outputs > value): expected unsigned integer, found map`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError {
    offset: usize,
    message: Cow<'static, str>,
    /// Innermost structure first; reversed when displayed.
    context: Vec<&'static str>,
}

impl DecodeError {
    pub(crate) fn new(offset: usize, message: impl Into<Cow<'static, str>>) -> Self {
        Self {
            offset,
            message: message.into(),
            context: Vec::new(),
        }
    }

    /// Names the structure that was being decoded when the error occurred.
    pub(crate) fn within(mut self, structure: &'static str) -> Self {
        self.context.push(structure);
        self
    }

    /// Byte offset into the input at which decoding stopped.
    pub fn offset(&self) -> usize {
        self.offset
    }

    /// The problem that was found, without position or context.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at byte {}", self.offset)?;
        if !self.context.is_empty() {
            f.write_str(" (")?;
            for (i, structure) in self.context.iter().rev().enumerate() {
                if i > 0 {
                    f.write_str(" > ")?;
                }
                f.write_str(structure)?;
            }
            f.write_str(")")?;
        }
        write!(f, ": {}", self.message)
    }
}

impl std::error::Error for DecodeError {}

/// Adds [`DecodeError::within`] to results, so decoders can label a field in passing.
pub(crate) trait Within<T> {
    fn within(self, structure: &'static str) -> Result<T>;
}

impl<T> Within<T> for Result<T> {
    fn within(self, structure: &'static str) -> Result<T> {
        self.map_err(|e| e.within(structure))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_lists_context_outermost_first() {
        let err = DecodeError::new(212, "expected unsigned integer, found map")
            .within("value")
            .within("outputs")
            .within("body");
        assert_eq!(
            err.to_string(),
            "at byte 212 (body > outputs > value): expected unsigned integer, found map"
        );
    }

    #[test]
    fn display_without_context() {
        let err = DecodeError::new(0, "unexpected end of input");
        assert_eq!(err.to_string(), "at byte 0: unexpected end of input");
    }
}
