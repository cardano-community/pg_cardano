//! Auxiliary data: transaction metadata and the scripts carried beside it.

use super::nested::{self, Container, Item};
use super::{list, script, set_of, unique_map_of};
use crate::cbor::{Kind, Reader, Seq};
use crate::error::{DecodeError, Result, Within};
use crate::model::{AuxiliaryData, Metadatum};
use crate::{MAX_KEY_NESTING, MAX_NESTING_DEPTH};

/// Tag of the map form of auxiliary data (Alonzo onwards).
const AUXILIARY_DATA_MAP_TAG: u64 = 259;

/// Reads auxiliary data in any of its three forms: the bare metadata map of
/// Shelley, the `[metadata, scripts]` array of Allegra, or the tagged map of
/// Alonzo and later.
pub(super) fn decode<'a>(r: &mut Reader<'a>) -> Result<AuxiliaryData<'a>> {
    let start = r.position();
    let mut auxiliary = AuxiliaryData::default();
    match r.peek_kind()? {
        Kind::Map => auxiliary.metadata = metadata(r).within("metadata")?,
        Kind::Array => {
            let mut seq = r.array()?;
            r.expect_next(&mut seq, "metadata")?;
            auxiliary.metadata = metadata(r).within("metadata")?;
            r.expect_next(&mut seq, "auxiliary scripts")?;
            auxiliary.scripts = list(r, script::native).within("auxiliary scripts")?;
            r.expect_end(&mut seq)?;
        }
        Kind::Tag => tagged_map(r, &mut auxiliary)?,
        kind => {
            return Err(r.error(format!("expected auxiliary data, found {}", kind.name())));
        }
    }
    auxiliary.raw = r.span_from(start);
    Ok(auxiliary)
}

/// `#6.259({? 0: metadata, ? 1: [* native_script], ? 2..5: [* plutus script]})`
fn tagged_map(r: &mut Reader<'_>, auxiliary: &mut AuxiliaryData<'_>) -> Result<()> {
    let position = r.position();
    let tag = r.tag()?;
    if tag != AUXILIARY_DATA_MAP_TAG {
        return Err(DecodeError::new(
            position,
            format!("expected auxiliary data (tag 259), found tag {tag}"),
        ));
    }
    let mut seen: Vec<u64> = Vec::new();
    let mut seq = r.map()?;
    while r.has_next(&mut seq)? {
        let position = r.position();
        let key = r.uint()?;
        if seen.contains(&key) {
            return Err(DecodeError::new(
                position,
                format!("duplicate auxiliary data field {key}"),
            ));
        }
        seen.push(key);
        match key {
            0 => auxiliary.metadata = metadata(r).within("metadata")?,
            1 => auxiliary
                .scripts
                .extend(set_of(r, script::native).within("native scripts")?),
            2..=5 => {
                let version = (key - 1) as u8;
                auxiliary
                    .scripts
                    .extend(set_of(r, |r| script::plutus(r, version)).within("Plutus scripts")?);
            }
            other => {
                return Err(DecodeError::new(
                    position,
                    format!("unknown auxiliary data field {other}"),
                ));
            }
        }
    }
    Ok(())
}

/// `{* label => metadatum}`
fn metadata(r: &mut Reader<'_>) -> Result<Vec<(u64, Metadatum)>> {
    unique_map_of(r, |r| {
        let label = r.uint().within("label")?;
        let value = metadatum(r)?;
        Ok((label, value))
    })
}

/// Reads one metadata value: an integer, byte string, text string, list or map.
///
/// A list or map inside [`MAX_NESTING_DEPTH`] others is returned as raw CBOR,
/// and so is one that is a map key inside [`MAX_KEY_NESTING`] other keys.
fn metadatum(r: &mut Reader<'_>) -> Result<Metadatum> {
    nested::read(r, begin)
}

/// A list or map that is being read.
enum OpenMetadatum {
    List {
        seq: Seq,
        items: Vec<Metadatum>,
        /// How many lists and maps that are map keys are around this one,
        /// counting itself.
        keys: usize,
    },
    Map {
        seq: Seq,
        entries: Vec<(Metadatum, Metadatum)>,
        /// The key of the entry whose value is read next.
        key: Option<Metadatum>,
        keys: usize,
    },
}

impl Container for OpenMetadatum {
    type Value = Metadatum;

    fn has_next(&mut self, r: &mut Reader<'_>) -> Result<bool> {
        match self {
            // The value of an entry follows its key.
            Self::Map { key: Some(_), .. } => Ok(true),
            Self::List { seq, .. } | Self::Map { seq, .. } => r.has_next(seq),
        }
    }

    fn add(&mut self, value: Metadatum) {
        match self {
            Self::List { items, .. } => items.push(value),
            Self::Map { entries, key, .. } => match key.take() {
                Some(key) => entries.push((key, value)),
                None => *key = Some(value),
            },
        }
    }

    fn close(self, _: &mut Reader<'_>) -> Result<Metadatum> {
        Ok(match self {
            Self::List { items, .. } => Metadatum::List(items),
            Self::Map { entries, .. } => Metadatum::Map(entries),
        })
    }
}

/// Reads an integer or string, or the start of a list or map that has `open`
/// around it.
fn begin(r: &mut Reader<'_>, open: &[OpenMetadatum]) -> Result<Item<OpenMetadatum>> {
    let kind = r.peek_kind()?;
    let value = match kind {
        Kind::Unsigned | Kind::Negative => Metadatum::Int(r.int()?),
        Kind::Bytes => Metadatum::Bytes(r.bytes()?.into_owned()),
        Kind::Text => Metadatum::Text(r.text()?.into_owned()),
        Kind::Array | Kind::Map => {
            // The keys around the list or map, and whether it is a key itself.
            let (keys, is_key) = match open.last() {
                None => (0, false),
                Some(OpenMetadatum::List { keys, .. }) => (*keys, false),
                Some(OpenMetadatum::Map { keys, key, .. }) => (*keys, key.is_none()),
            };
            if open.len() >= MAX_NESTING_DEPTH || (is_key && keys >= MAX_KEY_NESTING) {
                Metadatum::Opaque(r.raw_item()?.to_vec())
            } else {
                let keys = keys + usize::from(is_key);
                return Ok(Item::Open(if kind == Kind::Array {
                    OpenMetadatum::List {
                        seq: r.array()?,
                        items: Vec::new(),
                        keys,
                    }
                } else {
                    OpenMetadatum::Map {
                        seq: r.map()?,
                        entries: Vec::new(),
                        key: None,
                        keys,
                    }
                }));
            }
        }
        kind => return Err(r.error(format!("expected metadata, found {}", kind.name()))),
    };
    Ok(Item::Value(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelley_metadata_map() {
        // {674: {"msg": ["hi"]}}
        let bytes = [
            0xa1, 0x19, 0x02, 0xa2, 0xa1, 0x63, b'm', b's', b'g', 0x81, 0x62, b'h', b'i',
        ];
        let mut r = Reader::new(&bytes);
        let auxiliary = decode(&mut r).unwrap();
        assert!(r.is_at_end());
        assert_eq!(auxiliary.raw, bytes);
        assert!(auxiliary.scripts.is_empty());
        assert_eq!(
            auxiliary.metadata,
            vec![(
                674,
                Metadatum::Map(vec![(
                    Metadatum::Text("msg".into()),
                    Metadatum::List(vec![Metadatum::Text("hi".into())])
                )])
            )]
        );
    }

    #[test]
    fn a_repeated_label_takes_the_value_written_last() {
        // {1: 2, 7: 0, 1: 3}
        let bytes = [0xa3, 0x01, 0x02, 0x07, 0x00, 0x01, 0x03];
        let auxiliary = decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(
            auxiliary.metadata,
            vec![(7, Metadatum::Int(0)), (1, Metadatum::Int(3))]
        );
    }

    #[test]
    fn allegra_array_form() {
        // [{1: 2}, [[0, h'aa']]]
        let bytes = [0x82, 0xa1, 0x01, 0x02, 0x81, 0x82, 0x00, 0x41, 0xaa];
        let auxiliary = decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(auxiliary.metadata, vec![(1, Metadatum::Int(2))]);
        assert_eq!(auxiliary.scripts.len(), 1);
    }

    #[test]
    fn alonzo_tagged_map_form() {
        // 259({0: {1: -3}, 1: [[0, h'aa']], 3: [h'01', h'02'], 5: [h'04']})
        let bytes = [
            0xd9, 0x01, 0x03, 0xa4, 0x00, 0xa1, 0x01, 0x22, 0x01, 0x81, 0x82, 0x00, 0x41, 0xaa,
            0x03, 0x82, 0x41, 0x01, 0x41, 0x02, 0x05, 0x81, 0x41, 0x04,
        ];
        let auxiliary = decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(auxiliary.metadata, vec![(1, Metadatum::Int(-3))]);
        let versions: Vec<u8> = auxiliary
            .scripts
            .iter()
            .map(|script| match script {
                crate::model::Script::Native { .. } => 0,
                crate::model::Script::Plutus { version, .. } => *version,
            })
            .collect();
        assert_eq!(versions, [0, 2, 2, 4]);
    }

    #[test]
    fn nesting_beyond_the_limit_is_kept_raw() {
        let extra = 7;
        let mut bytes = vec![0xa1, 0x00];
        bytes.extend(std::iter::repeat_n(0x81, MAX_NESTING_DEPTH + extra));
        bytes.push(0x00);
        let auxiliary = decode(&mut Reader::new(&bytes)).unwrap();
        let mut value = &auxiliary.metadata[0].1;
        for _ in 0..MAX_NESTING_DEPTH {
            match value {
                Metadatum::List(items) => value = &items[0],
                other => panic!("expected a list, found {other:?}"),
            }
        }
        assert!(matches!(value, Metadatum::Opaque(raw) if raw.len() == extra + 1));
    }

    #[test]
    fn a_key_inside_too_many_keys_is_kept_raw() {
        // {0: {K: 0}} where K is a map whose key is a map, and so on:
        // two more maps as keys than are followed.
        let levels = MAX_KEY_NESTING + 2;
        let mut bytes = vec![0xa1, 0x00];
        bytes.extend(std::iter::repeat_n(0xa1, levels + 1));
        bytes.extend(std::iter::repeat_n(0x00, levels + 2));
        let auxiliary = decode(&mut Reader::new(&bytes)).unwrap();
        let mut value = &auxiliary.metadata[0].1;
        for _ in 0..MAX_KEY_NESTING {
            match value {
                Metadatum::Map(entries) => value = &entries[0].0,
                other => panic!("expected a map, found {other:?}"),
            }
        }
        // The last key that is followed holds the next one as raw CBOR: {{0: 0}: 0}.
        assert_eq!(
            value,
            &Metadatum::Map(vec![(
                Metadatum::Opaque(vec![0xa1, 0xa1, 0x00, 0x00, 0x00]),
                Metadatum::Int(0)
            )])
        );
    }

    #[test]
    fn simple_keys_and_values_are_read_at_any_key_nesting() {
        // A key inside the last key that is followed may itself be a number,
        // and its value may be a list.
        let mut bytes = vec![0xa1, 0x00];
        bytes.extend(std::iter::repeat_n(0xa1, MAX_KEY_NESTING + 1));
        bytes.extend([0x07, 0x81, 0x08]);
        bytes.extend(std::iter::repeat_n(0x00, MAX_KEY_NESTING));
        let auxiliary = decode(&mut Reader::new(&bytes)).unwrap();
        let mut value = &auxiliary.metadata[0].1;
        for _ in 0..MAX_KEY_NESTING {
            match value {
                Metadatum::Map(entries) => value = &entries[0].0,
                other => panic!("expected a map, found {other:?}"),
            }
        }
        assert_eq!(
            value,
            &Metadatum::Map(vec![(
                Metadatum::Int(7),
                Metadatum::List(vec![Metadatum::Int(8)])
            )])
        );
    }
}
