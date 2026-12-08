//! A minimal JSON text writer.
//!
//! The decoded transaction is written straight to JSON text. That keeps
//! integers of any size exact, which a tree of JSON values with 64-bit numbers
//! would not, and it avoids building a second tree only to serialise it.

/// Writes JSON text, placing commas and colons as values are added.
pub(crate) struct JsonWriter {
    out: String,
    /// One entry per open array or object: whether it already has a member.
    has_members: Vec<bool>,
    /// Set after a key, so that the next value does not get a comma.
    after_key: bool,
}

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

impl JsonWriter {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            out: String::with_capacity(capacity),
            has_members: Vec::new(),
            after_key: false,
        }
    }

    pub(crate) fn finish(self) -> String {
        debug_assert!(self.has_members.is_empty(), "unclosed array or object");
        self.out
    }

    /// Writes the separator a value needs in its position.
    fn before_value(&mut self) {
        if self.after_key {
            self.after_key = false;
        } else if let Some(has_members) = self.has_members.last_mut() {
            if *has_members {
                self.out.push(',');
            }
            *has_members = true;
        }
    }

    pub(crate) fn begin_object(&mut self) {
        self.before_value();
        self.out.push('{');
        self.has_members.push(false);
    }

    pub(crate) fn end_object(&mut self) {
        self.has_members.pop();
        self.out.push('}');
    }

    pub(crate) fn begin_array(&mut self) {
        self.before_value();
        self.out.push('[');
        self.has_members.push(false);
    }

    pub(crate) fn end_array(&mut self) {
        self.has_members.pop();
        self.out.push(']');
    }

    /// Writes an object key. The value must follow.
    pub(crate) fn key(&mut self, key: &str) {
        self.before_value();
        self.push_string(key);
        self.out.push(':');
        self.after_key = true;
    }

    pub(crate) fn null(&mut self) {
        self.before_value();
        self.out.push_str("null");
    }

    pub(crate) fn bool(&mut self, value: bool) {
        self.before_value();
        self.out.push_str(if value { "true" } else { "false" });
    }

    pub(crate) fn string(&mut self, value: &str) {
        self.before_value();
        self.push_string(value);
    }

    /// Writes an integer as a JSON number.
    pub(crate) fn number(&mut self, value: impl itoa::Integer) {
        self.before_value();
        self.out.push_str(itoa::Buffer::new().format(value));
    }

    /// Writes a JSON number from its decimal digits, for integers wider than
    /// any machine type.
    pub(crate) fn number_from_digits(&mut self, digits: &str) {
        debug_assert!(
            digits
                .trim_start_matches('-')
                .bytes()
                .all(|b| b.is_ascii_digit()),
            "not a decimal integer: {digits}"
        );
        self.before_value();
        self.out.push_str(digits);
    }

    /// Writes an integer as a string, for amounts that can exceed what a JSON
    /// number holds exactly in common parsers.
    pub(crate) fn number_string(&mut self, value: impl itoa::Integer) {
        self.before_value();
        self.out.push('"');
        self.out.push_str(itoa::Buffer::new().format(value));
        self.out.push('"');
    }

    /// Writes bytes as a string of lower-case hexadecimal digits.
    pub(crate) fn hex(&mut self, bytes: &[u8]) {
        self.prefixed_hex("", bytes);
    }

    /// Writes bytes as hexadecimal digits after a prefix such as `0x`.
    pub(crate) fn prefixed_hex(&mut self, prefix: &str, bytes: &[u8]) {
        self.before_value();
        self.out.reserve(prefix.len() + bytes.len() * 2 + 2);
        self.out.push('"');
        self.out.push_str(prefix);
        push_hex(&mut self.out, bytes);
        self.out.push('"');
    }

    /// Writes a string if there is one, and null otherwise.
    pub(crate) fn optional_string(&mut self, value: Option<&str>) {
        match value {
            Some(value) => self.string(value),
            None => self.null(),
        }
    }

    /// Writes an escaped JSON string.
    ///
    /// The NUL character is left out: PostgreSQL cannot store it in `jsonb`,
    /// and one such character would otherwise make a whole transaction
    /// unreadable there.
    fn push_string(&mut self, value: &str) {
        self.out.push('"');
        let mut unescaped_from = 0;
        for (i, byte) in value.bytes().enumerate() {
            let escape: &str = match byte {
                b'"' => "\\\"",
                b'\\' => "\\\\",
                b'\n' => "\\n",
                b'\r' => "\\r",
                b'\t' => "\\t",
                0x08 => "\\b",
                0x0c => "\\f",
                0x00 => "",
                0x01..=0x1f => {
                    self.out.push_str(&value[unescaped_from..i]);
                    self.out.push_str("\\u00");
                    self.out.push(HEX_DIGITS[usize::from(byte >> 4)] as char);
                    self.out.push(HEX_DIGITS[usize::from(byte & 0x0f)] as char);
                    unescaped_from = i + 1;
                    continue;
                }
                _ => continue,
            };
            self.out.push_str(&value[unescaped_from..i]);
            self.out.push_str(escape);
            unescaped_from = i + 1;
        }
        self.out.push_str(&value[unescaped_from..]);
        self.out.push('"');
    }
}

/// Appends lower-case hexadecimal digits.
pub(crate) fn push_hex(out: &mut String, bytes: &[u8]) {
    for byte in bytes {
        out.push(HEX_DIGITS[usize::from(byte >> 4)] as char);
        out.push(HEX_DIGITS[usize::from(byte & 0x0f)] as char);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_structures_get_their_separators() {
        let mut w = JsonWriter::with_capacity(0);
        w.begin_object();
        w.key("a");
        w.number(1u64);
        w.key("b");
        w.begin_array();
        w.number(-2i128);
        w.begin_object();
        w.end_object();
        w.begin_array();
        w.end_array();
        w.null();
        w.bool(true);
        w.end_array();
        w.key("c");
        w.begin_object();
        w.key("d");
        w.hex(&[0xca, 0xfe]);
        w.key("e");
        w.prefixed_hex("0x", &[0x01]);
        w.end_object();
        w.end_object();
        assert_eq!(
            w.finish(),
            r#"{"a":1,"b":[-2,{},[],null,true],"c":{"d":"cafe","e":"0x01"}}"#
        );
    }

    #[test]
    fn integers_of_every_width_are_exact() {
        let mut w = JsonWriter::with_capacity(0);
        w.begin_array();
        w.number(u64::MAX);
        w.number(i128::MIN);
        w.number_string(u64::MAX);
        w.number_from_digits("-340282366920938463463374607431768211457");
        w.end_array();
        assert_eq!(
            w.finish(),
            r#"[18446744073709551615,-170141183460469231731687303715884105728,"18446744073709551615",-340282366920938463463374607431768211457]"#
        );
    }

    #[test]
    fn strings_are_escaped() {
        let mut w = JsonWriter::with_capacity(0);
        w.string("quote \" backslash \\ newline \n tab \t bell \u{07} é 日本 😀");
        let json = w.finish();
        assert_eq!(
            json,
            r#""quote \" backslash \\ newline \n tab \t bell \u0007 é 日本 😀""#
        );
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            parsed,
            "quote \" backslash \\ newline \n tab \t bell \u{07} é 日本 😀"
        );
    }

    #[test]
    fn nul_characters_are_left_out() {
        let mut w = JsonWriter::with_capacity(0);
        w.string("a\u{0}b\u{0}");
        assert_eq!(w.finish(), r#""ab""#);
    }

    #[test]
    fn keys_are_escaped_like_strings() {
        let mut w = JsonWriter::with_capacity(0);
        w.begin_object();
        w.key("a\"b");
        w.optional_string(None);
        w.key("c");
        w.optional_string(Some("d"));
        w.end_object();
        assert_eq!(w.finish(), r#"{"a\"b":null,"c":"d"}"#);
    }
}
