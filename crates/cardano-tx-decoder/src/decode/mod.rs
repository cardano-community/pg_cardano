//! Decoding of transaction CBOR into the [`crate::model`].
//!
//! The decoder is structural: it tells the eras apart by the shape of what it
//! reads, never by being told the era. That works because the ledger only ever
//! added field numbers and certificate numbers, and because the forms that did
//! change (outputs, redeemers, auxiliary data) differ in their CBOR type.

mod auxiliary;
mod body;
mod byron;
mod certificate;
mod governance;
mod nested;
mod output;
mod params;
mod plutus;
mod repeats;
mod script;
mod witness;

use crate::cbor::{Kind, Reader, Seq};
use crate::error::{DecodeError, Result, Within};
use crate::hash::blake2b_256;
use crate::model::{Anchor, Bytes, Credential, Envelope, Input, Rational, Transaction};
use repeats::{Identity, Keep, drop_repeats};

/// Tag that may wrap the array of a set (Conway onwards).
const SET_TAG: u64 = 258;
/// Tag for a byte string that holds encoded CBOR.
const EMBEDDED_CBOR_TAG: u64 = 24;
/// Tag for a rational number written as `[numerator, denominator]`.
const RATIONAL_TAG: u64 = 30;

/// Whether a transaction stands on its own or is carried inside another.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Level {
    Top,
    Sub,
}

/// Decodes one transaction that must occupy the whole input.
pub fn transaction(input: &[u8]) -> Result<Transaction<'_>> {
    let mut r = Reader::new(input);
    let tx = envelope(&mut r, Level::Top)?;
    if !r.is_at_end() {
        return Err(r.error("unexpected bytes after the transaction"));
    }
    Ok(tx)
}

/// Computes the transaction id without decoding more than the envelope.
pub fn transaction_hash(input: &[u8]) -> Result<[u8; 32]> {
    let mut r = Reader::new(input);
    let mut seq = r.array().within("transaction")?;
    r.expect_next(&mut seq, "transaction body")
        .within("transaction")?;
    match r.peek_kind().within("transaction")? {
        // A Byron transaction is hashed whole.
        Kind::Array => {
            let mut whole = Reader::new(input);
            let raw = whole.raw_item()?;
            if !whole.is_at_end() {
                return Err(whole.error("unexpected bytes after the transaction"));
            }
            Ok(blake2b_256(raw))
        }
        Kind::Map => Ok(blake2b_256(r.raw_item().within("body")?)),
        kind => Err(r.error(format!(
            "expected a transaction body, found {}",
            kind.name()
        ))),
    }
}

pub(crate) fn envelope<'a>(r: &mut Reader<'a>, level: Level) -> Result<Transaction<'a>> {
    let start = r.position();
    let mut seq = r.array().within("transaction")?;
    r.expect_next(&mut seq, "transaction body")
        .within("transaction")?;
    match r.peek_kind().within("transaction")? {
        Kind::Array if level == Level::Top => byron::transaction(r, seq, start),
        Kind::Map => shelley_based(r, seq, start, level),
        kind => Err(r.error(format!(
            "expected a transaction body, found {}",
            kind.name()
        ))),
    }
}

/// Reads `[body, witnesses, ...]` after the array has been entered.
///
/// What follows the witness set is one of three forms, told apart by where
/// the boolean sits: `aux`, `is_valid, aux` or `aux, is_valid`. Auxiliary data
/// is never a boolean, so the forms cannot be confused.
fn shelley_based<'a>(
    r: &mut Reader<'a>,
    mut seq: Seq,
    start: usize,
    level: Level,
) -> Result<Transaction<'a>> {
    let body = body::decode(r, level).within("body")?;
    r.expect_next(&mut seq, "witness set")
        .within("transaction")?;
    let witnesses = witness::decode(r).within("witness set")?;
    r.expect_next(&mut seq, "auxiliary data")
        .within("transaction")?;

    let envelope;
    let is_valid;
    let auxiliary_data;
    if r.peek_kind().within("transaction")? == Kind::Bool {
        is_valid = Some(r.bool()?);
        r.expect_next(&mut seq, "auxiliary data")
            .within("transaction")?;
        auxiliary_data = nullable(r, auxiliary::decode).within("auxiliary data")?;
        envelope = Envelope::ValidityThird;
    } else {
        auxiliary_data = nullable(r, auxiliary::decode).within("auxiliary data")?;
        if r.has_next(&mut seq).within("transaction")? {
            is_valid = Some(r.bool().within("validity flag")?);
            envelope = Envelope::ValidityLast;
        } else {
            is_valid = None;
            envelope = Envelope::Plain;
        }
    }
    r.expect_end(&mut seq).within("transaction")?;

    Ok(Transaction {
        raw: r.span_from(start),
        hash: blake2b_256(body.raw),
        envelope,
        is_valid,
        body,
        witnesses: Some(witnesses),
        auxiliary_data,
    })
}

/// Enters a set: an array, optionally wrapped in tag 258.
fn set(r: &mut Reader<'_>) -> Result<Seq> {
    if r.peek_kind()? == Kind::Tag {
        let position = r.position();
        let tag = r.tag()?;
        if tag != SET_TAG {
            return Err(DecodeError::new(
                position,
                format!("expected a set, found tag {tag}"),
            ));
        }
    }
    r.array()
}

fn collect<'a, T>(
    r: &mut Reader<'a>,
    seq: &mut Seq,
    item: &mut impl FnMut(&mut Reader<'a>) -> Result<T>,
) -> Result<Vec<T>> {
    let mut items = Vec::new();
    while r.has_next(seq)? {
        items.push(item(r)?);
    }
    Ok(items)
}

/// Reads an array of items.
fn list<'a, T>(
    r: &mut Reader<'a>,
    mut item: impl FnMut(&mut Reader<'a>) -> Result<T>,
) -> Result<Vec<T>> {
    let mut seq = r.array()?;
    collect(r, &mut seq, &mut item)
}

/// Reads a set of items, in encoded order.
fn set_of<'a, T>(
    r: &mut Reader<'a>,
    mut item: impl FnMut(&mut Reader<'a>) -> Result<T>,
) -> Result<Vec<T>> {
    let mut seq = set(r)?;
    collect(r, &mut seq, &mut item)
}

/// Reads a set the ledger holds as a set: a member written more than once
/// counts once. See [`repeats`].
fn unique_set_of<'a, T: Identity>(
    r: &mut Reader<'a>,
    item: impl FnMut(&mut Reader<'a>) -> Result<T>,
) -> Result<Vec<T>> {
    let mut items = set_of(r, item)?;
    drop_repeats(&mut items, Keep::First);
    Ok(items)
}

/// Reads a map, in encoded order. `entry` reads one key and its value.
fn map_of<'a, T>(
    r: &mut Reader<'a>,
    mut entry: impl FnMut(&mut Reader<'a>) -> Result<T>,
) -> Result<Vec<T>> {
    let mut seq = r.map()?;
    collect(r, &mut seq, &mut entry)
}

/// Reads a map the ledger holds as a map: a key written more than once has
/// the value written last. See [`repeats`].
fn unique_map_of<'a, T: Identity>(
    r: &mut Reader<'a>,
    entry: impl FnMut(&mut Reader<'a>) -> Result<T>,
) -> Result<Vec<T>> {
    let mut entries = map_of(r, entry)?;
    drop_repeats(&mut entries, Keep::Last);
    Ok(entries)
}

/// Reads a value that may be written as nil.
fn nullable<'a, T>(
    r: &mut Reader<'a>,
    value: impl FnOnce(&mut Reader<'a>) -> Result<T>,
) -> Result<Option<T>> {
    if r.try_null()? {
        Ok(None)
    } else {
        value(r).map(Some)
    }
}

/// Reads a byte string that holds encoded CBOR: tag 24 around a byte string.
fn embedded<'a>(r: &mut Reader<'a>) -> Result<Bytes<'a>> {
    let position = r.position();
    let tag = r.tag()?;
    if tag != EMBEDDED_CBOR_TAG {
        return Err(DecodeError::new(
            position,
            format!("expected embedded CBOR (tag 24), found tag {tag}"),
        ));
    }
    r.bytes()
}

fn input<'a>(r: &mut Reader<'a>) -> Result<Input<'a>> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "transaction id")?;
    let tx_hash = r.bytes()?;
    r.expect_next(&mut seq, "output index")?;
    let index = r.uint()?;
    r.expect_end(&mut seq)?;
    Ok(Input { tx_hash, index })
}

/// Reads `[0, key hash]` or `[1, script hash]`.
fn credential<'a>(r: &mut Reader<'a>) -> Result<Credential<'a>> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "credential type")?;
    let position = r.position();
    let is_script = match r.uint()? {
        0 => false,
        1 => true,
        other => {
            return Err(DecodeError::new(
                position,
                format!("unknown credential type {other}"),
            ));
        }
    };
    r.expect_next(&mut seq, "credential hash")?;
    let hash = r.bytes()?;
    r.expect_end(&mut seq)?;
    Ok(Credential { is_script, hash })
}

/// Reads `[numerator, denominator]`, with or without tag 30.
fn rational(r: &mut Reader<'_>) -> Result<Rational> {
    if r.peek_kind()? == Kind::Tag {
        let position = r.position();
        let tag = r.tag()?;
        if tag != RATIONAL_TAG {
            return Err(DecodeError::new(
                position,
                format!("expected a rational number (tag 30), found tag {tag}"),
            ));
        }
    }
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "numerator")?;
    let numerator = r.uint()?;
    r.expect_next(&mut seq, "denominator")?;
    let denominator = r.uint()?;
    r.expect_end(&mut seq)?;
    Ok(Rational {
        numerator,
        denominator,
    })
}

fn anchor<'a>(r: &mut Reader<'a>) -> Result<Anchor<'a>> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "anchor URL")?;
    let url = r.text()?;
    r.expect_next(&mut seq, "anchor data hash")?;
    let data_hash = r.bytes()?;
    r.expect_end(&mut seq)?;
    Ok(Anchor { url, data_hash })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Envelope;
    use crate::testing::*;

    /// `{0: [], 1: [], 2: fee}`
    fn body(fee: u64) -> Cbor {
        map(vec![
            (uint(0), array(vec![])),
            (uint(1), array(vec![])),
            (uint(2), uint(fee)),
        ])
    }

    fn witnesses() -> Cbor {
        map(vec![])
    }

    fn metadata() -> Cbor {
        map(vec![(uint(1), uint(2))])
    }

    #[test]
    fn envelope_forms_of_the_shelley_based_eras() {
        let cases = [
            (
                array(vec![body(1), witnesses(), Cbor::Null]),
                Envelope::Plain,
                None,
                false,
            ),
            (
                array(vec![body(1), witnesses(), metadata()]),
                Envelope::Plain,
                None,
                true,
            ),
            (
                array(vec![body(1), witnesses(), Cbor::Bool(true), Cbor::Null]),
                Envelope::ValidityThird,
                Some(true),
                false,
            ),
            (
                array(vec![body(1), witnesses(), Cbor::Bool(false), metadata()]),
                Envelope::ValidityThird,
                Some(false),
                true,
            ),
            (
                array(vec![body(1), witnesses(), Cbor::Null, Cbor::Bool(false)]),
                Envelope::ValidityLast,
                Some(false),
                false,
            ),
            (
                array(vec![body(1), witnesses(), metadata(), Cbor::Bool(true)]),
                Envelope::ValidityLast,
                Some(true),
                true,
            ),
            (
                Cbor::IndefiniteArray(vec![body(1), witnesses(), Cbor::Bool(true), Cbor::Null]),
                Envelope::ValidityThird,
                Some(true),
                false,
            ),
        ];
        let body_hash = blake2b_256(&body(1).encode());
        for (value, envelope, is_valid, has_auxiliary_data) in cases {
            let bytes = value.encode();
            let tx = transaction(&bytes).unwrap_or_else(|e| panic!("{value:?}: {e}"));
            assert_eq!(tx.envelope, envelope, "{value:?}");
            assert_eq!(tx.is_valid, is_valid, "{value:?}");
            assert_eq!(tx.auxiliary_data.is_some(), has_auxiliary_data, "{value:?}");
            assert_eq!(tx.body.fee, Some(1));
            assert_eq!(tx.raw, bytes);
            // The id covers the body only, whatever surrounds it.
            assert_eq!(tx.hash, body_hash, "{value:?}");
            assert_eq!(transaction_hash(&bytes).unwrap(), body_hash, "{value:?}");
        }
    }

    #[test]
    fn byron_transaction() {
        let address = array(vec![
            embedded_cbor(array(vec![hash(0xaa, 28), map(vec![]), uint(0)])),
            uint(123),
        ]);
        let value = array(vec![
            Cbor::IndefiniteArray(vec![array(vec![
                uint(0),
                embedded_cbor(array(vec![hash(0x11, 32), uint(3)])),
            ])]),
            Cbor::IndefiniteArray(vec![array(vec![address.clone(), uint(42)])]),
            map(vec![]),
        ]);
        let bytes = value.encode();
        let tx = transaction(&bytes).unwrap();
        assert_eq!(tx.envelope, Envelope::Byron);
        assert_eq!(tx.is_valid, None);
        assert!(tx.witnesses.is_none());
        assert_eq!(tx.body.inputs.len(), 1);
        assert_eq!(tx.body.inputs[0].tx_hash.as_ref(), [0x11; 32]);
        assert_eq!(tx.body.inputs[0].index, 3);
        assert_eq!(tx.body.outputs.len(), 1);
        // The address is kept as the bytes it was written in.
        assert_eq!(tx.body.outputs[0].address.as_ref(), address.encode());
        assert_eq!(tx.body.outputs[0].coin, 42);
        assert_eq!(tx.body.fee, None);
        // A Byron transaction is hashed whole.
        assert_eq!(tx.hash, blake2b_256(&bytes));
        assert_eq!(transaction_hash(&bytes).unwrap(), blake2b_256(&bytes));
    }

    #[test]
    fn byron_input_of_another_type_is_refused() {
        let value = array(vec![
            array(vec![array(vec![uint(1), embedded_cbor(uint(0))])]),
            array(vec![]),
            map(vec![]),
        ]);
        let error = transaction(&value.encode()).unwrap_err();
        assert_eq!(error.message(), "unsupported Byron input type 1");
    }

    #[test]
    fn sub_transactions_have_their_own_ids_and_do_not_nest() {
        let sub_body = map(vec![(uint(0), array(vec![])), (uint(1), array(vec![]))]);
        let sub = array(vec![sub_body.clone(), witnesses(), Cbor::Null]);
        let parent_body = map(vec![
            (uint(0), array(vec![])),
            (uint(1), array(vec![])),
            (uint(2), uint(9)),
            (uint(23), tagged_set(vec![sub.clone()])),
        ]);
        let bytes = array(vec![parent_body.clone(), witnesses(), Cbor::Null]).encode();
        let tx = transaction(&bytes).unwrap();
        assert_eq!(tx.hash, blake2b_256(&parent_body.encode()));
        let subs = tx.body.sub_transactions.as_ref().unwrap();
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].hash, blake2b_256(&sub_body.encode()));
        assert_eq!(subs[0].raw, sub.encode());
        assert_eq!(subs[0].envelope, Envelope::Plain);
        assert_eq!(subs[0].body.fee, None);

        // A sub-transaction on its own is decoded like any other.
        assert_eq!(transaction(&sub.encode()).unwrap().hash, subs[0].hash);

        let nested_body = map(vec![
            (uint(0), array(vec![])),
            (uint(1), array(vec![])),
            (uint(23), tagged_set(vec![sub])),
        ]);
        let nested = array(vec![nested_body, witnesses(), Cbor::Null]);
        let parent = array(vec![
            map(vec![
                (uint(0), array(vec![])),
                (uint(1), array(vec![])),
                (uint(23), tagged_set(vec![nested])),
            ]),
            witnesses(),
            Cbor::Null,
        ]);
        let error = transaction(&parent.encode()).unwrap_err();
        assert_eq!(
            error.message(),
            "a sub-transaction cannot carry sub-transactions"
        );
    }

    #[test]
    fn malformed_envelopes_are_refused() {
        let cases = [
            (array(vec![]), "missing transaction body"),
            (uint(0), "expected array, found unsigned integer"),
            (
                array(vec![uint(0)]),
                "expected a transaction body, found unsigned integer",
            ),
            (array(vec![body(1)]), "missing witness set"),
            (array(vec![body(1), witnesses()]), "missing auxiliary data"),
            (
                array(vec![body(1), witnesses(), Cbor::Bool(true)]),
                "missing auxiliary data",
            ),
            (
                array(vec![body(1), witnesses(), Cbor::Null, Cbor::Null]),
                "expected boolean, found null",
            ),
            (
                array(vec![
                    body(1),
                    witnesses(),
                    Cbor::Null,
                    Cbor::Bool(true),
                    uint(0),
                ]),
                "unexpected extra element",
            ),
            (
                array(vec![
                    body(1),
                    witnesses(),
                    Cbor::Bool(true),
                    Cbor::Null,
                    uint(0),
                ]),
                "unexpected extra element",
            ),
        ];
        for (value, message) in cases {
            let error = transaction(&value.encode()).unwrap_err();
            assert_eq!(error.message(), message, "{value:?}");
        }
    }

    #[test]
    fn bytes_after_the_transaction_are_refused() {
        let mut bytes = array(vec![body(1), witnesses(), Cbor::Null]).encode();
        let len = bytes.len();
        bytes.push(0x00);
        let error = transaction(&bytes).unwrap_err();
        assert_eq!(error.offset(), len);
        assert_eq!(error.message(), "unexpected bytes after the transaction");
    }

    #[test]
    fn sets_accept_the_tag_or_a_plain_array() {
        for inputs in [
            array(vec![array(vec![hash(1, 32), uint(0)])]),
            tagged_set(vec![array(vec![hash(1, 32), uint(0)])]),
            tag(
                258,
                Cbor::IndefiniteArray(vec![array(vec![hash(1, 32), uint(0)])]),
            ),
        ] {
            let value = array(vec![
                map(vec![
                    (uint(0), inputs),
                    (uint(1), array(vec![])),
                    (uint(2), uint(0)),
                ]),
                witnesses(),
                Cbor::Null,
            ]);
            let bytes = value.encode();
            assert_eq!(
                transaction(&bytes).unwrap().body.inputs.len(),
                1,
                "{value:?}"
            );
        }
        // Another tag is not a set.
        let value = array(vec![
            map(vec![(uint(0), tag(259, array(vec![])))]),
            witnesses(),
            Cbor::Null,
        ]);
        assert_eq!(
            transaction(&value.encode()).unwrap_err().message(),
            "expected a set, found tag 259"
        );
    }

    #[test]
    fn chunked_byte_strings_are_joined() {
        let input = array(vec![
            Cbor::ChunkedBytes(vec![vec![7; 16], vec![7; 16]]),
            uint(0),
        ]);
        let value = array(vec![
            map(vec![
                (uint(0), array(vec![input])),
                (uint(1), array(vec![])),
                (uint(2), uint(0)),
            ]),
            witnesses(),
            Cbor::Null,
        ]);
        let bytes = value.encode();
        let tx = transaction(&bytes).unwrap();
        assert_eq!(tx.body.inputs[0].tx_hash.as_ref(), [7; 32]);
    }
}
