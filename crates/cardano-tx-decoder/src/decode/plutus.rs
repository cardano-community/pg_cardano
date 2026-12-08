//! Plutus data.

use super::embedded;
use super::nested::{self, Container, Item};
use crate::MAX_NESTING_DEPTH;
use crate::cbor::{Kind, Reader, Seq};
use crate::error::{DecodeError, Result, Within};
use crate::model::{PlutusData, PlutusDatum};

/// Reads Plutus data written in place, keeping the bytes it occupied.
pub(super) fn datum(r: &mut Reader<'_>) -> Result<PlutusDatum> {
    let start = r.position();
    let data = data(r)?;
    Ok(PlutusDatum {
        raw: r.span_from(start).to_vec(),
        data,
    })
}

/// Reads Plutus data wrapped as `#6.24(bytes .cbor plutus_data)`.
///
/// Offsets in errors from inside the wrapper count from its first byte.
pub(super) fn embedded_datum(r: &mut Reader<'_>) -> Result<PlutusDatum> {
    let raw = embedded(r)?.into_owned();
    let mut inner = Reader::new(&raw);
    let data = data(&mut inner).within("embedded data")?;
    if !inner.is_at_end() {
        return Err(inner
            .error("unexpected bytes after the Plutus data")
            .within("embedded data"));
    }
    Ok(PlutusDatum { raw, data })
}

/// Reads one Plutus data value.
///
/// A list, map or constructor inside [`MAX_NESTING_DEPTH`] others is not
/// read into: it is returned as raw CBOR, which bounds the nesting of
/// anything written from the result.
fn data(r: &mut Reader<'_>) -> Result<PlutusData> {
    nested::read(r, |r, open: &[OpenData]| begin(r, open.len()))
}

/// A list, map or constructor that is being read.
enum OpenData {
    List {
        seq: Seq,
        items: Vec<PlutusData>,
    },
    Map {
        seq: Seq,
        entries: Vec<(PlutusData, PlutusData)>,
        /// The key of the entry whose value is read next.
        key: Option<PlutusData>,
    },
    Constr {
        alternative: u64,
        seq: Seq,
        fields: Vec<PlutusData>,
        /// The `[alternative, fields]` array around a constructor written
        /// with tag 102, which ends after the fields.
        general_form: Option<Seq>,
    },
}

impl Container for OpenData {
    type Value = PlutusData;

    fn has_next(&mut self, r: &mut Reader<'_>) -> Result<bool> {
        match self {
            // The value of an entry follows its key.
            Self::Map { key: Some(_), .. } => Ok(true),
            Self::List { seq, .. } | Self::Map { seq, .. } | Self::Constr { seq, .. } => {
                r.has_next(seq)
            }
        }
    }

    fn add(&mut self, value: PlutusData) {
        match self {
            Self::List { items, .. } | Self::Constr { fields: items, .. } => items.push(value),
            Self::Map { entries, key, .. } => match key.take() {
                Some(key) => entries.push((key, value)),
                None => *key = Some(value),
            },
        }
    }

    fn close(self, r: &mut Reader<'_>) -> Result<PlutusData> {
        match self {
            Self::List { items, .. } => Ok(PlutusData::List(items)),
            Self::Map { entries, .. } => Ok(PlutusData::Map(entries)),
            Self::Constr {
                alternative,
                fields,
                general_form,
                ..
            } => {
                if let Some(mut wrapper) = general_form {
                    r.expect_end(&mut wrapper)?;
                }
                Ok(PlutusData::Constr {
                    alternative,
                    fields,
                })
            }
        }
    }
}

/// Reads an integer or byte string, or the start of a list, map or
/// constructor that has `depth` others around it.
///
/// Constructor alternatives 0 to 6 use tags 121 to 127, alternatives 7 to 127
/// use tags 1280 to 1400, and any alternative can be written with tag 102 as
/// `[alternative, fields]`. Tags 2 and 3 are big integers.
fn begin(r: &mut Reader<'_>, depth: usize) -> Result<Item<OpenData>> {
    let kind = r.peek_kind()?;
    let position = r.position();
    let tag = match kind {
        Kind::Unsigned | Kind::Negative => return Ok(Item::Value(PlutusData::Int(r.int()?))),
        Kind::Bytes => return Ok(Item::Value(PlutusData::Bytes(r.bytes()?.into_owned()))),
        Kind::Tag => Some(r.clone().tag()?),
        Kind::Array | Kind::Map => None,
        kind => return Err(r.error(format!("expected Plutus data, found {}", kind.name()))),
    };
    if let Some(tag @ (2 | 3)) = tag {
        r.tag()?;
        return Ok(Item::Value(PlutusData::BigInt {
            negative: tag == 3,
            magnitude: r.bytes()?.into_owned(),
        }));
    }
    if depth >= MAX_NESTING_DEPTH {
        return Ok(Item::Value(PlutusData::Opaque(r.raw_item()?.to_vec())));
    }
    let Some(tag) = tag else {
        return Ok(Item::Open(if kind == Kind::Array {
            OpenData::List {
                seq: r.array()?,
                items: Vec::new(),
            }
        } else {
            OpenData::Map {
                seq: r.map()?,
                entries: Vec::new(),
                key: None,
            }
        }));
    };
    r.tag()?;
    let (alternative, general_form) = match tag {
        121..=127 => (tag - 121, None),
        1280..=1400 => (tag - 1280 + 7, None),
        102 => {
            let mut wrapper = r.array()?;
            r.expect_next(&mut wrapper, "constructor alternative")?;
            let alternative = r.uint()?;
            r.expect_next(&mut wrapper, "constructor fields")?;
            (alternative, Some(wrapper))
        }
        other => {
            return Err(DecodeError::new(
                position,
                format!("tag {other} is not valid in Plutus data"),
            ));
        }
    };
    Ok(Item::Open(OpenData::Constr {
        alternative,
        seq: r.array()?,
        fields: Vec::new(),
        general_form,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8]) -> PlutusData {
        let mut r = Reader::new(bytes);
        let value = data(&mut r).unwrap();
        assert!(r.is_at_end());
        value
    }

    #[test]
    fn constructor_tags() {
        assert_eq!(
            decode(&[0xd8, 0x79, 0x80]),
            PlutusData::Constr {
                alternative: 0,
                fields: vec![]
            }
        );
        assert_eq!(
            decode(&[0xd8, 0x7f, 0x81, 0x01]),
            PlutusData::Constr {
                alternative: 6,
                fields: vec![PlutusData::Int(1)]
            }
        );
        // Tag 1280 is alternative 7, tag 1400 is alternative 127.
        assert_eq!(
            decode(&[0xd9, 0x05, 0x00, 0x80]),
            PlutusData::Constr {
                alternative: 7,
                fields: vec![]
            }
        );
        assert_eq!(
            decode(&[0xd9, 0x05, 0x78, 0x80]),
            PlutusData::Constr {
                alternative: 127,
                fields: vec![]
            }
        );
        // Tag 102 carries the alternative explicitly.
        assert_eq!(
            decode(&[0xd8, 0x66, 0x82, 0x19, 0x03, 0xe8, 0x81, 0x20]),
            PlutusData::Constr {
                alternative: 1000,
                fields: vec![PlutusData::Int(-1)]
            }
        );
    }

    #[test]
    fn integers_bytes_lists_and_maps() {
        assert_eq!(
            decode(&[0x9f, 0x01, 0x42, 0xca, 0xfe, 0xa1, 0x01, 0x02, 0xff]),
            PlutusData::List(vec![
                PlutusData::Int(1),
                PlutusData::Bytes(vec![0xca, 0xfe]),
                PlutusData::Map(vec![(PlutusData::Int(1), PlutusData::Int(2))]),
            ])
        );
        assert_eq!(
            decode(&[0xc2, 0x49, 1, 0, 0, 0, 0, 0, 0, 0, 0]),
            PlutusData::BigInt {
                negative: false,
                magnitude: vec![1, 0, 0, 0, 0, 0, 0, 0, 0]
            }
        );
    }

    #[test]
    fn other_tags_and_types_are_rejected() {
        for bytes in [&[0xc1, 0x00][..], &[0x61, 0x61], &[0xf5], &[0xf6]] {
            let mut r = Reader::new(bytes);
            assert!(data(&mut r).is_err(), "{bytes:02x?}");
        }
    }

    #[test]
    fn nesting_beyond_the_limit_is_kept_raw() {
        let extra = 10;
        let mut bytes = vec![0x81; MAX_NESTING_DEPTH + extra];
        bytes.push(0x00);
        let mut value = &decode(&bytes);
        for _ in 0..MAX_NESTING_DEPTH {
            match value {
                PlutusData::List(items) => value = &items[0],
                other => panic!("expected a list, found {other:?}"),
            }
        }
        let mut expected = vec![0x81; extra];
        expected.push(0x00);
        assert_eq!(value, &PlutusData::Opaque(expected));
    }

    #[test]
    fn integers_and_bytes_are_read_at_the_limit() {
        // Only what would nest further is kept raw.
        for (innermost, expected) in [
            (&[0x07][..], PlutusData::Int(7)),
            (&[0x41, 0xaa], PlutusData::Bytes(vec![0xaa])),
            (
                &[0xc3, 0x41, 0x05],
                PlutusData::BigInt {
                    negative: true,
                    magnitude: vec![5],
                },
            ),
        ] {
            let mut bytes = vec![0x81; MAX_NESTING_DEPTH];
            bytes.extend_from_slice(innermost);
            let mut value = &decode(&bytes);
            for _ in 0..MAX_NESTING_DEPTH {
                match value {
                    PlutusData::List(items) => value = &items[0],
                    other => panic!("expected a list, found {other:?}"),
                }
            }
            assert_eq!(value, &expected);
        }
    }

    #[test]
    fn containers_inside_containers() {
        // {[1]: {2: []}, {}: 102([5, [_ 121([]), 3]])}, with the outer map of indefinite length.
        let bytes = [
            0xbf, 0x81, 0x01, 0xa1, 0x02, 0x80, 0xa0, 0xd8, 0x66, 0x82, 0x05, 0x9f, 0xd8, 0x79,
            0x80, 0x03, 0xff, 0xff,
        ];
        assert_eq!(
            decode(&bytes),
            PlutusData::Map(vec![
                (
                    PlutusData::List(vec![PlutusData::Int(1)]),
                    PlutusData::Map(vec![(PlutusData::Int(2), PlutusData::List(vec![]))]),
                ),
                (
                    PlutusData::Map(vec![]),
                    PlutusData::Constr {
                        alternative: 5,
                        fields: vec![
                            PlutusData::Constr {
                                alternative: 0,
                                fields: vec![]
                            },
                            PlutusData::Int(3),
                        ],
                    },
                ),
            ])
        );
    }

    #[test]
    fn malformed_containers_are_rejected() {
        for (bytes, message) in [
            // 102([0]): the fields are missing.
            (&[0xd8, 0x66, 0x81, 0x00][..], "missing constructor fields"),
            // 102([0, [], 0]): something follows the fields.
            (
                &[0xd8, 0x66, 0x83, 0x00, 0x80, 0x00],
                "unexpected extra element",
            ),
            // [_ {1: break: the list ends where the value of the entry belongs.
            (&[0x9f, 0xa1, 0x01, 0xff], "found break"),
        ] {
            let error = data(&mut Reader::new(bytes)).unwrap_err().to_string();
            assert!(error.contains(message), "{bytes:02x?}: {error}");
        }
        // A list that is cut short.
        assert!(data(&mut Reader::new(&[0x82, 0x01])).is_err());
    }
}
