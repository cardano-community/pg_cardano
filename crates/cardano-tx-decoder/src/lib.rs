//! Decoding of Cardano transactions from CBOR, for every era from Byron to
//! Dijkstra.
//!
//! The decoder reads a transaction as a node or `cardano-db-sync` stores it
//! and produces either a typed [`model::Transaction`] or its JSON form. It
//! does not need to be told the era: see [`decode`] for how the eras are told
//! apart.
//!
//! The input is taken to be a transaction that a ledger has already accepted.
//! The decoder checks structure, not validity, and it is lenient where a
//! ledger is: it accepts indefinite lengths, chunked strings, integers that
//! are not in their shortest form, and sets with or without their tag.
//! Anything it cannot place it reports as an error with the byte offset, or
//! keeps as raw CBOR when it is a field or variant that a later protocol
//! version may have added.
//!
//! ```
//! // A Shelley transaction with no inputs and no outputs.
//! let cbor = [0x83, 0xa3, 0x00, 0x80, 0x01, 0x80, 0x02, 0x00, 0xa0, 0xf6];
//! let tx = cardano_tx_decoder::decode(&cbor).unwrap();
//! assert_eq!(tx.body.fee, Some(0));
//! let json = cardano_tx_decoder::to_json(&tx, &Default::default());
//! assert!(json.starts_with(r#"{"hash":""#));
//! ```

pub mod address;
mod cbor;
mod decode;
mod error;
pub mod hash;
mod json;
pub mod model;
#[cfg(test)]
mod testing;

pub use error::{DecodeError, Result};
pub use json::JsonOptions;

use model::Transaction;

/// How many lists, maps or constructors may enclose one another in Plutus
/// data. The same limit holds for metadata and for native scripts.
///
/// Data on public networks nests further than one would guess: datums that
/// look like real use go 153 levels deep on preview, and transactions made to
/// test the limits reach 16,053 levels, as many as fit in a transaction. The
/// decoder keeps no level on the call stack, so depth is no danger to it. The
/// limit is there for whoever reads the result: PostgreSQL parses JSON to
/// about 16,000 levels with its default stack depth, and one level of Plutus
/// data is up to three levels of JSON.
///
/// A list, map or constructor inside this many others is kept as raw CBOR
/// instead of being read into. Its enclosing datum or script still hashes
/// correctly, because hashes are taken over the original bytes.
///
/// With this limit the JSON form of a transaction never nests more than
/// 3,080 levels. The deepest path is a redeemer of a sub-transaction: its
/// data starts at level 8, and each level of Plutus data adds at most three
/// levels of JSON, so 8 + 3 * 1,024.
pub const MAX_NESTING_DEPTH: usize = 1024;

/// How many lists or maps used as map keys may enclose one another in
/// metadata.
///
/// JSON only allows strings as object keys, so a list or map that is a key is
/// written as its own JSON text. A list or map that is a key inside this many
/// others is kept as raw CBOR.
pub const MAX_KEY_NESTING: usize = 4;

/// Decodes one transaction, which must occupy the whole input.
///
/// Accepted forms:
///
/// * Byron: `[inputs, outputs, attributes]`
/// * Shelley, Allegra, Mary: `[body, witnesses, auxiliary_data / nil]`
/// * Alonzo to Conway: `[body, witnesses, is_valid, auxiliary_data / nil]`
/// * Dijkstra: `[body, witnesses, auxiliary_data / nil]`, the same with `true`
///   in third place, or `[body, witnesses, auxiliary_data / nil, is_valid]`
///   as in a block; and a sub-transaction on its own.
pub fn decode(cbor: &[u8]) -> Result<Transaction<'_>> {
    decode::transaction(cbor)
}

/// Renders a decoded transaction as JSON text.
pub fn to_json(tx: &Transaction<'_>, options: &JsonOptions) -> String {
    json::transaction(tx, options)
}

/// Decodes a transaction and renders it as JSON text.
pub fn decode_to_json(cbor: &[u8], options: &JsonOptions) -> Result<String> {
    decode(cbor).map(|tx| to_json(&tx, options))
}

/// Decodes a transaction and renders one of its outputs as JSON text.
///
/// The index after the last output is the collateral return, where the
/// ledger places it when a transaction fails phase-2 validation. Returns
/// `None` when the transaction has no output at `index`.
pub fn output_to_json(cbor: &[u8], index: usize, options: &JsonOptions) -> Result<Option<String>> {
    decode(cbor).map(|tx| json::output(&tx, index, options))
}

/// Computes the id of a transaction: the Blake2b-256 hash of its body, or of
/// the whole transaction for Byron. Only the envelope is decoded.
pub fn transaction_hash(cbor: &[u8]) -> Result<[u8; 32]> {
    decode::transaction_hash(cbor)
}
