//! Byron transactions: `[[+ txin], [+ txout], attributes]`.
//!
//! This is the form db-sync stores, without witnesses. Its Blake2b-256 hash is
//! the transaction id.

use std::borrow::Cow;

use super::{embedded, list};
use crate::cbor::{Kind, Reader, Seq};
use crate::error::{DecodeError, Result, Within};
use crate::hash::blake2b_256;
use crate::model::{Body, Envelope, Input, Output, Transaction};

/// Reads a Byron transaction whose outer array has been entered and whose
/// first element, the inputs, is next.
pub(super) fn transaction<'a>(
    r: &mut Reader<'a>,
    mut seq: Seq,
    start: usize,
) -> Result<Transaction<'a>> {
    let inputs = list(r, input).within("inputs")?;
    r.expect_next(&mut seq, "outputs")?;
    let outputs = list(r, output).within("outputs")?;
    r.expect_next(&mut seq, "attributes")?;
    if r.peek_kind()? != Kind::Map {
        return Err(r.error("expected the attributes map"));
    }
    r.skip().within("attributes")?;
    r.expect_end(&mut seq).within("transaction")?;

    let raw = r.span_from(start);
    Ok(Transaction {
        raw,
        hash: blake2b_256(raw),
        envelope: Envelope::Byron,
        is_valid: None,
        body: Body {
            raw,
            inputs,
            outputs,
            ..Body::default()
        },
        witnesses: None,
        auxiliary_data: None,
    })
}

/// `[0, #6.24(bytes .cbor [txid, u32])]`. Other input types are defined by the
/// specification but were never used on any network.
fn input<'a>(r: &mut Reader<'a>) -> Result<Input<'a>> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "input type")?;
    let position = r.position();
    let kind = r.uint()?;
    if kind != 0 {
        return Err(DecodeError::new(
            position,
            format!("unsupported Byron input type {kind}"),
        ));
    }
    r.expect_next(&mut seq, "input reference")?;
    let reference = embedded(r)?;
    r.expect_end(&mut seq)?;

    let mut inner = Reader::new(&reference);
    let mut inner_seq = inner.array().within("input reference")?;
    inner.expect_next(&mut inner_seq, "transaction id")?;
    let tx_hash = inner.bytes()?.into_owned();
    inner.expect_next(&mut inner_seq, "output index")?;
    let index = inner.uint()?;
    inner.expect_end(&mut inner_seq)?;
    Ok(Input {
        tx_hash: Cow::Owned(tx_hash),
        index,
    })
}

/// `[address, u64]`, where the address is itself a CBOR structure. Its bytes
/// as written are what later eras carry in a byte string, and what Base58
/// encodes to the familiar text form.
fn output<'a>(r: &mut Reader<'a>) -> Result<Output<'a>> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "address")?;
    if r.peek_kind()? != Kind::Array {
        return Err(r.error("expected a Byron address"));
    }
    let address = r.raw_item().within("address")?;
    r.expect_next(&mut seq, "amount")?;
    let coin = r.uint()?;
    r.expect_end(&mut seq)?;
    Ok(Output {
        address: Cow::Borrowed(address),
        coin,
        assets: Vec::new(),
        datum: None,
        script_ref: None,
    })
}
