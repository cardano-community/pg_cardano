//! A small CBOR builder for tests, so that test inputs read as structure
//! rather than as hexadecimal.

/// A CBOR value to encode.
#[derive(Clone, Debug)]
pub(crate) enum Cbor {
    Uint(u64),
    /// A negative integer, given as the value itself.
    Negative(i128),
    Bytes(Vec<u8>),
    /// A byte string written in chunks, with indefinite length.
    ChunkedBytes(Vec<Vec<u8>>),
    Text(String),
    Array(Vec<Cbor>),
    /// An array of indefinite length.
    IndefiniteArray(Vec<Cbor>),
    Map(Vec<(Cbor, Cbor)>),
    /// A map of indefinite length.
    IndefiniteMap(Vec<(Cbor, Cbor)>),
    Tag(u64, Box<Cbor>),
    Bool(bool),
    Null,
}

pub(crate) fn uint(value: u64) -> Cbor {
    Cbor::Uint(value)
}

pub(crate) fn int(value: i128) -> Cbor {
    if value >= 0 {
        Cbor::Uint(value as u64)
    } else {
        Cbor::Negative(value)
    }
}

pub(crate) fn bytes(value: &[u8]) -> Cbor {
    Cbor::Bytes(value.to_vec())
}

/// A byte string of `len` bytes, each equal to `fill`.
pub(crate) fn hash(fill: u8, len: usize) -> Cbor {
    Cbor::Bytes(vec![fill; len])
}

pub(crate) fn text(value: &str) -> Cbor {
    Cbor::Text(value.to_string())
}

pub(crate) fn array(items: Vec<Cbor>) -> Cbor {
    Cbor::Array(items)
}

pub(crate) fn map(entries: Vec<(Cbor, Cbor)>) -> Cbor {
    Cbor::Map(entries)
}

pub(crate) fn tag(number: u64, value: Cbor) -> Cbor {
    Cbor::Tag(number, Box::new(value))
}

/// A set written with tag 258, as from Conway onwards.
pub(crate) fn tagged_set(items: Vec<Cbor>) -> Cbor {
    tag(258, array(items))
}

/// `#6.24(bytes .cbor value)`
pub(crate) fn embedded_cbor(value: Cbor) -> Cbor {
    tag(24, Cbor::Bytes(value.encode()))
}

/// `#6.30([numerator, denominator])`
pub(crate) fn tagged_rational(numerator: u64, denominator: u64) -> Cbor {
    tag(30, array(vec![uint(numerator), uint(denominator)]))
}

/// `[0, key hash]` with a 28-byte hash of `fill`.
pub(crate) fn key_credential(fill: u8) -> Cbor {
    array(vec![uint(0), hash(fill, 28)])
}

/// `[1, script hash]` with a 28-byte hash of `fill`.
pub(crate) fn script_credential(fill: u8) -> Cbor {
    array(vec![uint(1), hash(fill, 28)])
}

impl Cbor {
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Cbor::Uint(value) => head(out, 0, *value),
            Cbor::Negative(value) => head(out, 1, (-1 - *value) as u64),
            Cbor::Bytes(value) => {
                head(out, 2, value.len() as u64);
                out.extend_from_slice(value);
            }
            Cbor::ChunkedBytes(chunks) => {
                out.push(0x5f);
                for chunk in chunks {
                    head(out, 2, chunk.len() as u64);
                    out.extend_from_slice(chunk);
                }
                out.push(0xff);
            }
            Cbor::Text(value) => {
                head(out, 3, value.len() as u64);
                out.extend_from_slice(value.as_bytes());
            }
            Cbor::Array(items) => {
                head(out, 4, items.len() as u64);
                items.iter().for_each(|item| item.write(out));
            }
            Cbor::IndefiniteArray(items) => {
                out.push(0x9f);
                items.iter().for_each(|item| item.write(out));
                out.push(0xff);
            }
            Cbor::Map(entries) => {
                head(out, 5, entries.len() as u64);
                for (key, value) in entries {
                    key.write(out);
                    value.write(out);
                }
            }
            Cbor::IndefiniteMap(entries) => {
                out.push(0xbf);
                for (key, value) in entries {
                    key.write(out);
                    value.write(out);
                }
                out.push(0xff);
            }
            Cbor::Tag(number, value) => {
                head(out, 6, *number);
                value.write(out);
            }
            Cbor::Bool(value) => out.push(if *value { 0xf5 } else { 0xf4 }),
            Cbor::Null => out.push(0xf6),
        }
    }
}

/// Writes the head of an item in its shortest form.
fn head(out: &mut Vec<u8>, major: u8, argument: u64) {
    let major = major << 5;
    match argument {
        0..=23 => out.push(major | argument as u8),
        24..=0xff => out.extend_from_slice(&[major | 24, argument as u8]),
        0x100..=0xffff => {
            out.push(major | 25);
            out.extend_from_slice(&(argument as u16).to_be_bytes());
        }
        0x1_0000..=0xffff_ffff => {
            out.push(major | 26);
            out.extend_from_slice(&(argument as u32).to_be_bytes());
        }
        _ => {
            out.push(major | 27);
            out.extend_from_slice(&argument.to_be_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_writes_the_rfc_examples() {
        // Examples from RFC 8949, Appendix A.
        let cases: Vec<(Cbor, &[u8])> = vec![
            (uint(1000), &[0x19, 0x03, 0xe8]),
            (int(-1000), &[0x39, 0x03, 0xe7]),
            (bytes(&[1, 2, 3, 4]), &[0x44, 1, 2, 3, 4]),
            (text("IETF"), &[0x64, b'I', b'E', b'T', b'F']),
            (
                array(vec![uint(1), array(vec![uint(2), uint(3)])]),
                &[0x82, 0x01, 0x82, 0x02, 0x03],
            ),
            (
                map(vec![(uint(1), uint(2)), (uint(3), uint(4))]),
                &[0xa2, 0x01, 0x02, 0x03, 0x04],
            ),
            (
                tag(1, uint(1363896240)),
                &[0xc1, 0x1a, 0x51, 0x4b, 0x67, 0xb0],
            ),
            (Cbor::IndefiniteArray(vec![uint(1)]), &[0x9f, 0x01, 0xff]),
            (
                Cbor::ChunkedBytes(vec![vec![1, 2], vec![3, 4, 5]]),
                &[0x5f, 0x42, 1, 2, 0x43, 3, 4, 5, 0xff],
            ),
            (
                array(vec![Cbor::Bool(true), Cbor::Null]),
                &[0x82, 0xf5, 0xf6],
            ),
        ];
        for (value, expected) in cases {
            assert_eq!(value.encode(), expected, "{value:?}");
        }
    }
}
