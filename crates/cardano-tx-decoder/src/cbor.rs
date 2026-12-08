//! A small CBOR pull reader (RFC 8949) that tracks byte positions exactly.
//!
//! Transaction decoding needs three things that general purpose CBOR
//! libraries do not offer together:
//!
//! * the exact byte range of an item, because transaction ids, datum hashes
//!   and script hashes are computed over the bytes as they were written;
//! * every encoding the ledger accepts, including indefinite lengths,
//!   chunked strings and integers that are not in their shortest form;
//! * skipping an item of any nesting depth without recursion, because
//!   transactions on public networks nest thousands of levels deep.
//!
//! The reader never interprets floating point numbers: they do not occur in
//! transactions, and only their length matters when skipping.

use std::borrow::Cow;

use crate::error::{DecodeError, Result};

/// The break byte that ends an indefinite-length item.
const BREAK: u8 = 0xff;
/// Additional information value that marks an indefinite length.
const INDEFINITE: u8 = 31;

/// What the next data item is, as far as its first byte tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Unsigned,
    Negative,
    Bytes,
    Text,
    Array,
    Map,
    Tag,
    Bool,
    Null,
    Undefined,
    Float,
    Simple,
    Break,
}

impl Kind {
    /// A lower-case name for error messages.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Unsigned => "unsigned integer",
            Kind::Negative => "negative integer",
            Kind::Bytes => "byte string",
            Kind::Text => "text string",
            Kind::Array => "array",
            Kind::Map => "map",
            Kind::Tag => "tag",
            Kind::Bool => "boolean",
            Kind::Null => "null",
            Kind::Undefined => "undefined",
            Kind::Float => "floating point number",
            Kind::Simple => "simple value",
            Kind::Break => "break",
        }
    }
}

/// An array or map that is being read, entered with [`Reader::array`] or
/// [`Reader::map`] and advanced with [`Reader::has_next`].
#[derive(Debug)]
pub struct Seq {
    /// Elements (or key-value pairs) still to read; `None` when the length is
    /// indefinite and a break ends the item.
    remaining: Option<u64>,
}

/// The decoded first bytes of a data item.
struct Head {
    major: u8,
    info: u8,
    argument: u64,
}

impl Head {
    fn is_indefinite(&self) -> bool {
        self.info == INDEFINITE
    }
}

/// A cursor over CBOR bytes.
#[derive(Clone)]
pub struct Reader<'a> {
    input: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(input: &'a [u8]) -> Self {
        Self { input, pos: 0 }
    }

    /// Offset of the next unread byte.
    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn is_at_end(&self) -> bool {
        self.pos >= self.input.len()
    }

    /// The bytes read since `start`, a value earlier returned by [`Reader::position`].
    pub fn span_from(&self, start: usize) -> &'a [u8] {
        &self.input[start..self.pos]
    }

    /// An error located at the next unread byte.
    pub fn error(&self, message: impl Into<Cow<'static, str>>) -> DecodeError {
        DecodeError::new(self.pos, message)
    }

    fn unexpected(&self, expected: &'static str) -> DecodeError {
        match self.peek_kind() {
            Ok(kind) => self.error(format!("expected {expected}, found {}", kind.name())),
            Err(e) => e,
        }
    }

    fn peek_byte(&self) -> Result<u8> {
        self.input
            .get(self.pos)
            .copied()
            .ok_or_else(|| self.error("unexpected end of input"))
    }

    /// The kind of the next data item, without consuming it.
    pub fn peek_kind(&self) -> Result<Kind> {
        let byte = self.peek_byte()?;
        Ok(match byte >> 5 {
            0 => Kind::Unsigned,
            1 => Kind::Negative,
            2 => Kind::Bytes,
            3 => Kind::Text,
            4 => Kind::Array,
            5 => Kind::Map,
            6 => Kind::Tag,
            _ => match byte & 0x1f {
                20 | 21 => Kind::Bool,
                22 => Kind::Null,
                23 => Kind::Undefined,
                25..=27 => Kind::Float,
                INDEFINITE => Kind::Break,
                _ => Kind::Simple,
            },
        })
    }

    fn take(&mut self, len: u64) -> Result<&'a [u8]> {
        let available = (self.input.len() - self.pos) as u64;
        if len > available {
            return Err(self.error("unexpected end of input"));
        }
        let start = self.pos;
        self.pos += len as usize;
        Ok(&self.input[start..self.pos])
    }

    fn read_head(&mut self) -> Result<Head> {
        let start = self.pos;
        let byte = self.peek_byte()?;
        self.pos += 1;
        let major = byte >> 5;
        let info = byte & 0x1f;
        let argument = match info {
            0..=23 => u64::from(info),
            24..=27 => {
                let width = 1u64 << (info - 24);
                self.take(width)?
                    .iter()
                    .fold(0u64, |acc, b| (acc << 8) | u64::from(*b))
            }
            INDEFINITE if matches!(major, 2 | 3 | 4 | 5 | 7) => 0,
            _ => {
                return Err(DecodeError::new(
                    start,
                    "reserved additional information value",
                ));
            }
        };
        Ok(Head {
            major,
            info,
            argument,
        })
    }

    /// Reads an unsigned integer (major type 0).
    pub fn uint(&mut self) -> Result<u64> {
        if self.peek_kind()? != Kind::Unsigned {
            return Err(self.unexpected("unsigned integer"));
        }
        Ok(self.read_head()?.argument)
    }

    /// Reads an integer of either sign (major type 0 or 1).
    ///
    /// CBOR integers span -2^64 to 2^64 - 1, which always fits an `i128`.
    pub fn int(&mut self) -> Result<i128> {
        match self.peek_kind()? {
            Kind::Unsigned => Ok(i128::from(self.read_head()?.argument)),
            Kind::Negative => Ok(-1 - i128::from(self.read_head()?.argument)),
            _ => Err(self.unexpected("integer")),
        }
    }

    /// Reads a byte string. A definite-length string borrows from the input;
    /// a chunked one is joined into an owned buffer.
    pub fn bytes(&mut self) -> Result<Cow<'a, [u8]>> {
        if self.peek_kind()? != Kind::Bytes {
            return Err(self.unexpected("byte string"));
        }
        self.string_body(2)
    }

    /// Reads a text string and checks that it is valid UTF-8.
    pub fn text(&mut self) -> Result<Cow<'a, str>> {
        if self.peek_kind()? != Kind::Text {
            return Err(self.unexpected("text string"));
        }
        let start = self.pos;
        let invalid = || DecodeError::new(start, "text string is not valid UTF-8");
        match self.string_body(3)? {
            Cow::Borrowed(bytes) => std::str::from_utf8(bytes)
                .map(Cow::Borrowed)
                .map_err(|_| invalid()),
            Cow::Owned(bytes) => String::from_utf8(bytes)
                .map(Cow::Owned)
                .map_err(|_| invalid()),
        }
    }

    /// Reads the content of a byte or text string whose head is next.
    fn string_body(&mut self, major: u8) -> Result<Cow<'a, [u8]>> {
        let head = self.read_head()?;
        if !head.is_indefinite() {
            return self.take(head.argument).map(Cow::Borrowed);
        }
        let mut joined = Vec::new();
        loop {
            if self.peek_byte()? == BREAK {
                self.pos += 1;
                return Ok(Cow::Owned(joined));
            }
            let chunk_start = self.pos;
            let chunk = self.read_head()?;
            if chunk.major != major || chunk.is_indefinite() {
                return Err(DecodeError::new(
                    chunk_start,
                    "chunk of an indefinite-length string must be a definite-length string of the same type",
                ));
            }
            joined.extend_from_slice(self.take(chunk.argument)?);
        }
    }

    /// Enters an array.
    pub fn array(&mut self) -> Result<Seq> {
        if self.peek_kind()? != Kind::Array {
            return Err(self.unexpected("array"));
        }
        let head = self.read_head()?;
        Ok(Seq {
            remaining: (!head.is_indefinite()).then_some(head.argument),
        })
    }

    /// Enters a map. Each [`Reader::has_next`] then stands for one key-value pair.
    pub fn map(&mut self) -> Result<Seq> {
        if self.peek_kind()? != Kind::Map {
            return Err(self.unexpected("map"));
        }
        let head = self.read_head()?;
        Ok(Seq {
            remaining: (!head.is_indefinite()).then_some(head.argument),
        })
    }

    /// Whether another element (or pair) follows in `seq`. At the end of an
    /// indefinite-length item this consumes the break, once: asking again
    /// after the end keeps answering no.
    pub fn has_next(&mut self, seq: &mut Seq) -> Result<bool> {
        match &mut seq.remaining {
            Some(0) => Ok(false),
            Some(n) => {
                *n -= 1;
                Ok(true)
            }
            None => {
                if self.peek_byte()? == BREAK {
                    self.pos += 1;
                    seq.remaining = Some(0);
                    Ok(false)
                } else {
                    Ok(true)
                }
            }
        }
    }

    /// Requires another element in `seq`, naming what was expected if there is none.
    pub fn expect_next(&mut self, seq: &mut Seq, what: &'static str) -> Result<()> {
        if self.has_next(seq)? {
            Ok(())
        } else {
            Err(self.error(format!("missing {what}")))
        }
    }

    /// Requires that `seq` has no further elements.
    pub fn expect_end(&mut self, seq: &mut Seq) -> Result<()> {
        if self.has_next(seq)? {
            Err(self.error("unexpected extra element"))
        } else {
            Ok(())
        }
    }

    /// Reads a tag number (major type 6). The tagged item follows.
    pub fn tag(&mut self) -> Result<u64> {
        if self.peek_kind()? != Kind::Tag {
            return Err(self.unexpected("tag"));
        }
        Ok(self.read_head()?.argument)
    }

    pub fn bool(&mut self) -> Result<bool> {
        if self.peek_kind()? != Kind::Bool {
            return Err(self.unexpected("boolean"));
        }
        Ok(self.read_head()?.info == 21)
    }

    /// Consumes a null if one is next and reports whether it did.
    pub fn try_null(&mut self) -> Result<bool> {
        if self.peek_kind()? == Kind::Null {
            self.pos += 1;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Skips one complete data item of any depth, without recursion.
    pub fn skip(&mut self) -> Result<()> {
        // Items still owed at each open nesting level; `None` runs to a break.
        let mut open: Vec<Option<u64>> = vec![Some(1)];
        while let Some(level) = open.last_mut() {
            match level {
                Some(0) => {
                    open.pop();
                    continue;
                }
                Some(n) => *n -= 1,
                None => {
                    if self.peek_byte()? == BREAK {
                        self.pos += 1;
                        open.pop();
                        continue;
                    }
                }
            }
            let start = self.pos;
            let head = self.read_head()?;
            match head.major {
                0 | 1 => {}
                2 | 3 => {
                    self.pos = start;
                    self.string_body(head.major)?;
                }
                4 => open.push((!head.is_indefinite()).then_some(head.argument)),
                5 => {
                    let items =
                        if head.is_indefinite() {
                            None
                        } else {
                            Some(head.argument.checked_mul(2).ok_or_else(|| {
                                DecodeError::new(start, "map length is out of range")
                            })?)
                        };
                    open.push(items);
                }
                6 => open.push(Some(1)),
                _ => {
                    if head.is_indefinite() {
                        return Err(DecodeError::new(start, "unexpected break"));
                    }
                }
            }
        }
        Ok(())
    }

    /// Skips one data item and returns the bytes it occupied.
    pub fn raw_item(&mut self) -> Result<&'a [u8]> {
        let start = self.pos;
        self.skip()?;
        Ok(self.span_from(start))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// Integer examples from RFC 8949, Appendix A.
    #[test]
    fn integers_from_rfc_examples() {
        let cases: &[(&str, i128)] = &[
            ("00", 0),
            ("01", 1),
            ("0a", 10),
            ("17", 23),
            ("1818", 24),
            ("1819", 25),
            ("1864", 100),
            ("1903e8", 1000),
            ("1a000f4240", 1_000_000),
            ("1b000000e8d4a51000", 1_000_000_000_000),
            ("1bffffffffffffffff", 18_446_744_073_709_551_615),
            ("3bffffffffffffffff", -18_446_744_073_709_551_616),
            ("20", -1),
            ("29", -10),
            ("3863", -100),
            ("3903e7", -1000),
        ];
        for (encoded, expected) in cases {
            let bytes = hex(encoded);
            let mut r = Reader::new(&bytes);
            assert_eq!(r.int().unwrap(), *expected, "{encoded}");
            assert!(r.is_at_end());
        }
    }

    #[test]
    fn integers_need_not_be_in_shortest_form() {
        let bytes = hex("1b0000000000000005");
        assert_eq!(Reader::new(&bytes).uint().unwrap(), 5);
    }

    #[test]
    fn uint_rejects_other_kinds() {
        let bytes = hex("20");
        let err = Reader::new(&bytes).uint().unwrap_err();
        assert_eq!(
            err.message(),
            "expected unsigned integer, found negative integer"
        );
    }

    #[test]
    fn definite_strings_borrow_and_chunked_strings_join() {
        let bytes = hex("4401020304");
        let mut r = Reader::new(&bytes);
        assert!(matches!(r.bytes().unwrap(), Cow::Borrowed(b) if b == [1, 2, 3, 4]));

        // (_ h'0102', h'030405') from RFC 8949, Appendix A.
        let bytes = hex("5f42010243030405ff");
        let mut r = Reader::new(&bytes);
        assert!(matches!(r.bytes().unwrap(), Cow::Owned(b) if b == [1, 2, 3, 4, 5]));
        assert!(r.is_at_end());

        // (_ "strea", "ming")
        let bytes = hex("7f657374726561646d696e67ff");
        assert_eq!(Reader::new(&bytes).text().unwrap(), "streaming");
    }

    #[test]
    fn chunk_of_another_type_is_rejected() {
        let bytes = hex("5f6161ff");
        assert!(Reader::new(&bytes).bytes().is_err());
    }

    #[test]
    fn text_must_be_utf8() {
        let bytes = hex("62c328");
        assert_eq!(
            Reader::new(&bytes).text().unwrap_err().message(),
            "text string is not valid UTF-8"
        );
    }

    #[test]
    fn arrays_of_both_length_forms() {
        for encoded in ["83010203", "9f010203ff"] {
            let bytes = hex(encoded);
            let mut r = Reader::new(&bytes);
            let mut seq = r.array().unwrap();
            let mut items = Vec::new();
            while r.has_next(&mut seq).unwrap() {
                items.push(r.uint().unwrap());
            }
            assert_eq!(items, [1, 2, 3], "{encoded}");
            assert!(r.is_at_end());
        }
    }

    #[test]
    fn maps_of_both_length_forms() {
        for encoded in ["a201020304", "bf01020304ff"] {
            let bytes = hex(encoded);
            let mut r = Reader::new(&bytes);
            let mut seq = r.map().unwrap();
            let mut pairs = Vec::new();
            while r.has_next(&mut seq).unwrap() {
                pairs.push((r.uint().unwrap(), r.uint().unwrap()));
            }
            assert_eq!(pairs, [(1, 2), (3, 4)], "{encoded}");
            assert!(r.is_at_end());
        }
    }

    #[test]
    fn end_of_an_indefinite_array_is_remembered() {
        // [_ 1] followed by 2: the break must be consumed exactly once.
        let bytes = hex("9f01ff02");
        let mut r = Reader::new(&bytes);
        let mut seq = r.array().unwrap();
        assert!(r.has_next(&mut seq).unwrap());
        assert_eq!(r.uint().unwrap(), 1);
        assert!(!r.has_next(&mut seq).unwrap());
        assert!(!r.has_next(&mut seq).unwrap());
        r.expect_end(&mut seq).unwrap();
        assert_eq!(r.uint().unwrap(), 2);
        assert!(r.is_at_end());
    }

    #[test]
    fn expect_end_reports_extra_elements() {
        let bytes = hex("820102");
        let mut r = Reader::new(&bytes);
        let mut seq = r.array().unwrap();
        r.expect_next(&mut seq, "first").unwrap();
        r.uint().unwrap();
        assert_eq!(
            r.expect_end(&mut seq).unwrap_err().message(),
            "unexpected extra element"
        );
    }

    #[test]
    fn tags_booleans_and_null() {
        let bytes = hex("d9010280");
        let mut r = Reader::new(&bytes);
        assert_eq!(r.tag().unwrap(), 258);
        assert_eq!(r.peek_kind().unwrap(), Kind::Array);

        let bytes = hex("f4f5f6");
        let mut r = Reader::new(&bytes);
        assert!(!r.bool().unwrap());
        assert!(r.bool().unwrap());
        assert!(r.try_null().unwrap());
        assert!(r.is_at_end());
    }

    #[test]
    fn skip_covers_every_major_type() {
        // Examples from RFC 8949, Appendix A, each one complete item.
        for encoded in [
            "00",
            "3903e7",
            "4401020304",
            "6449455446",
            "83010203",
            "8301820203820405",
            "a26161016162820203",
            "bf61610161629f0203ffff",
            "826161bf61626163ff",
            "c11a514b67b0",
            "d82076687474703a2f2f7777772e6578616d706c652e636f6d",
            "f97e00",
            "fa47c35000",
            "fb7ff0000000000000",
            "f4",
            "f6",
            "f7",
            "f0",
            "f8ff",
            "5f42010243030405ff",
        ] {
            let mut bytes = hex(encoded);
            let item_len = bytes.len();
            bytes.push(0x01); // a following item must be left untouched
            let mut r = Reader::new(&bytes);
            assert_eq!(r.raw_item().unwrap().len(), item_len, "{encoded}");
            assert_eq!(r.uint().unwrap(), 1);
        }
    }

    #[test]
    fn skip_handles_deep_nesting_without_recursion() {
        let depth = 200_000;
        let mut bytes = vec![0x81; depth];
        bytes.push(0x00);
        let mut r = Reader::new(&bytes);
        r.skip().unwrap();
        assert!(r.is_at_end());
    }

    #[test]
    fn truncated_input_is_an_error() {
        for encoded in ["18", "1903", "44010203", "8301", "9f01", "a101", "d8"] {
            let bytes = hex(encoded);
            assert!(Reader::new(&bytes).skip().is_err(), "{encoded}");
        }
    }

    #[test]
    fn reserved_and_stray_break_are_errors() {
        for encoded in ["1c", "1f", "ff"] {
            let bytes = hex(encoded);
            assert!(Reader::new(&bytes).skip().is_err(), "{encoded}");
        }
    }

    #[test]
    fn huge_declared_lengths_do_not_allocate() {
        // An array claiming 2^64 - 1 elements, and a byte string claiming the same length.
        for encoded in ["9bffffffffffffffff", "5bffffffffffffffff"] {
            let bytes = hex(encoded);
            assert!(Reader::new(&bytes).skip().is_err(), "{encoded}");
        }
    }
}
