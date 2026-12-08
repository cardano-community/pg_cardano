//! JSON forms of the recursive data types: Plutus data, metadata and native
//! scripts.
//!
//! Each follows the format that `cardano-cli` and `cardano-db-sync` already
//! use, so existing consumers read the same shapes: the "detailed schema" for
//! Plutus data, the "no schema" form for metadata, and the script file format
//! for native scripts.
//!
//! Where a value was nested too deeply to decode, an object holding its raw
//! bytes stands in for it: `{"cbor": "<hex>"}`.
//!
//! The values are written by loops that keep a list of what is still to be
//! written, not by functions that call themselves, so that deep nesting does
//! not use the call stack.

use super::writer::JsonWriter;
use crate::model::{Metadatum, NativeScript, PlutusData};

/// Writes Plutus data in the detailed schema.
pub(crate) fn plutus_data(w: &mut JsonWriter, data: &PlutusData) {
    /// What is still to be written, the next thing last.
    enum Step<'a> {
        Data(&'a PlutusData),
        /// One entry of a map: `{"k": key, "v": value}`.
        Entry(&'a PlutusData, &'a PlutusData),
        Key(&'static str),
        EndArray,
        EndObject,
    }

    let mut pending = vec![Step::Data(data)];
    while let Some(step) = pending.pop() {
        let data = match step {
            Step::Data(data) => data,
            Step::Entry(key, value) => {
                w.begin_object();
                pending.extend([
                    Step::EndObject,
                    Step::Data(value),
                    Step::Key("v"),
                    Step::Data(key),
                    Step::Key("k"),
                ]);
                continue;
            }
            Step::Key(name) => {
                w.key(name);
                continue;
            }
            Step::EndArray => {
                w.end_array();
                continue;
            }
            Step::EndObject => {
                w.end_object();
                continue;
            }
        };
        w.begin_object();
        pending.push(Step::EndObject);
        match data {
            PlutusData::Constr {
                alternative,
                fields,
            } => {
                w.key("constructor");
                w.number(*alternative);
                w.key("fields");
                w.begin_array();
                pending.push(Step::EndArray);
                pending.extend(fields.iter().rev().map(Step::Data));
            }
            PlutusData::Map(entries) => {
                w.key("map");
                w.begin_array();
                pending.push(Step::EndArray);
                pending.extend(
                    entries
                        .iter()
                        .rev()
                        .map(|(key, value)| Step::Entry(key, value)),
                );
            }
            PlutusData::List(items) => {
                w.key("list");
                w.begin_array();
                pending.push(Step::EndArray);
                pending.extend(items.iter().rev().map(Step::Data));
            }
            PlutusData::Int(value) => {
                w.key("int");
                w.number(*value);
            }
            PlutusData::BigInt {
                negative,
                magnitude,
            } => {
                w.key("int");
                w.number_from_digits(&bignum_to_decimal(*negative, magnitude));
            }
            PlutusData::Bytes(bytes) => {
                w.key("bytes");
                w.hex(bytes);
            }
            PlutusData::Opaque(raw) => {
                w.key("cbor");
                w.hex(raw);
            }
        }
    }
}

/// Writes a metadata value in the "no schema" form.
///
/// Integers become numbers, text becomes strings, byte strings become strings
/// of hexadecimal digits after `0x`, lists become arrays and maps become
/// objects. JSON only allows strings as object keys, so a key that is not text
/// is written as a string: an integer in decimal, bytes as above, and a list
/// or map as its own JSON text.
pub(crate) fn metadatum(w: &mut JsonWriter, value: &Metadatum) {
    /// What is still to be written, the next thing last.
    enum Step<'a> {
        Value(&'a Metadatum),
        /// One entry of a map: its key, then its value.
        Entry(&'a Metadatum, &'a Metadatum),
        EndArray,
        EndObject,
    }

    let mut pending = vec![Step::Value(value)];
    while let Some(step) = pending.pop() {
        match step {
            Step::Value(Metadatum::Int(value)) => w.number(*value),
            Step::Value(Metadatum::Bytes(bytes)) => w.prefixed_hex("0x", bytes),
            Step::Value(Metadatum::Text(text)) => w.string(text),
            Step::Value(Metadatum::List(items)) => {
                w.begin_array();
                pending.push(Step::EndArray);
                pending.extend(items.iter().rev().map(Step::Value));
            }
            Step::Value(Metadatum::Map(entries)) => {
                w.begin_object();
                pending.push(Step::EndObject);
                pending.extend(
                    entries
                        .iter()
                        .rev()
                        .map(|(key, value)| Step::Entry(key, value)),
                );
            }
            Step::Value(Metadatum::Opaque(raw)) => {
                w.begin_object();
                w.key("cbor");
                w.hex(raw);
                w.end_object();
            }
            Step::Entry(key, value) => {
                metadatum_key(w, key);
                pending.push(Step::Value(value));
            }
            Step::EndArray => w.end_array(),
            Step::EndObject => w.end_object(),
        }
    }
}

/// Writes a metadata value as the key of an object.
fn metadatum_key(w: &mut JsonWriter, key: &Metadatum) {
    match key {
        Metadatum::Text(text) => w.key(text),
        Metadatum::Int(number) => w.key(itoa::Buffer::new().format(*number)),
        Metadatum::Bytes(bytes) => {
            let mut text = String::with_capacity(2 + bytes.len() * 2);
            text.push_str("0x");
            super::writer::push_hex(&mut text, bytes);
            w.key(&text);
        }
        // The one place where writing calls itself: once for each list or map
        // that is a key inside another, which the decoder limits to
        // `MAX_KEY_NESTING`.
        structured => {
            let mut nested = JsonWriter::with_capacity(64);
            metadatum(&mut nested, structured);
            w.key(&nested.finish());
        }
    }
}

/// Writes a native script in the script file format of `cardano-cli`.
pub(crate) fn native_script(w: &mut JsonWriter, script: &NativeScript) {
    /// What is still to be written, the next thing last.
    enum Step<'a> {
        Script(&'a NativeScript),
        /// The end of a script that holds others.
        End,
    }

    let mut pending = vec![Step::Script(script)];
    while let Some(step) = pending.pop() {
        let script = match step {
            Step::Script(script) => script,
            Step::End => {
                w.end_array();
                w.end_object();
                continue;
            }
        };
        w.begin_object();
        w.key("type");
        let scripts = match script {
            NativeScript::Signature(key_hash) => {
                w.string("sig");
                w.key("keyHash");
                w.hex(key_hash);
                None
            }
            NativeScript::All(scripts) => {
                w.string("all");
                Some(scripts)
            }
            NativeScript::Any(scripts) => {
                w.string("any");
                Some(scripts)
            }
            NativeScript::AtLeast(required, scripts) => {
                w.string("atLeast");
                w.key("required");
                w.number(*required);
                Some(scripts)
            }
            NativeScript::InvalidBefore(slot) => {
                w.string("after");
                w.key("slot");
                w.number(*slot);
                None
            }
            NativeScript::InvalidHereafter(slot) => {
                w.string("before");
                w.key("slot");
                w.number(*slot);
                None
            }
            NativeScript::Guard { is_script, hash } => {
                w.string("guard");
                w.key(if *is_script { "scriptHash" } else { "keyHash" });
                w.hex(hash);
                None
            }
            NativeScript::Opaque(raw) => {
                w.string("cbor");
                w.key("cbor");
                w.hex(raw);
                None
            }
        };
        match scripts {
            Some(scripts) => {
                w.key("scripts");
                w.begin_array();
                pending.push(Step::End);
                pending.extend(scripts.iter().rev().map(Step::Script));
            }
            None => w.end_object(),
        }
    }
}

/// The decimal digits of a CBOR bignum: `n` for tag 2, `-1 - n` for tag 3,
/// where `n` is the big-endian magnitude.
pub(crate) fn bignum_to_decimal(negative: bool, magnitude: &[u8]) -> String {
    const BASE: u64 = 1_000_000_000;

    // Little-endian 32-bit limbs.
    let mut limbs: Vec<u32> = magnitude
        .rchunks(4)
        .map(|chunk| chunk.iter().fold(0u32, |acc, b| (acc << 8) | u32::from(*b)))
        .collect();
    if negative {
        // -1 - n has the magnitude n + 1.
        let mut carry = true;
        for limb in &mut limbs {
            let (sum, overflow) = limb.overflowing_add(u32::from(carry));
            *limb = sum;
            carry = overflow;
            if !carry {
                break;
            }
        }
        if carry {
            limbs.push(1);
        }
    }
    while limbs.last() == Some(&0) {
        limbs.pop();
    }
    if limbs.is_empty() {
        return "0".to_string();
    }

    // Divide by 10^9 repeatedly, collecting the remainders as groups of nine digits.
    let mut groups: Vec<u32> = Vec::new();
    while !limbs.is_empty() {
        let mut remainder: u64 = 0;
        for limb in limbs.iter_mut().rev() {
            let current = (remainder << 32) | u64::from(*limb);
            *limb = (current / BASE) as u32;
            remainder = current % BASE;
        }
        groups.push(remainder as u32);
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
    }

    let mut digits = String::with_capacity(groups.len() * 9 + 1);
    if negative {
        digits.push('-');
    }
    let mut groups = groups.iter().rev();
    if let Some(first) = groups.next() {
        digits.push_str(itoa::Buffer::new().format(*first));
    }
    for group in groups {
        let text = itoa::Buffer::new().format(*group).to_owned();
        for _ in text.len()..9 {
            digits.push('0');
        }
        digits.push_str(&text);
    }
    digits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(write: impl FnOnce(&mut JsonWriter)) -> String {
        let mut w = JsonWriter::with_capacity(0);
        write(&mut w);
        w.finish()
    }

    #[test]
    fn bignum_values() {
        assert_eq!(bignum_to_decimal(false, &[]), "0");
        assert_eq!(bignum_to_decimal(false, &[0, 0, 0]), "0");
        assert_eq!(bignum_to_decimal(true, &[]), "-1");
        assert_eq!(bignum_to_decimal(false, &[0xff]), "255");
        assert_eq!(bignum_to_decimal(true, &[0xff]), "-256");
        // 2^64 and -2^64 - 1, the examples of RFC 8949, Appendix A.
        let two_pow_64 = [1, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            bignum_to_decimal(false, &two_pow_64),
            "18446744073709551616"
        );
        assert_eq!(
            bignum_to_decimal(true, &two_pow_64),
            "-18446744073709551617"
        );
        // A carry that runs through every limb: -1 - (2^64 - 1) = -2^64.
        assert_eq!(bignum_to_decimal(true, &[0xff; 8]), "-18446744073709551616");
        // Groups of nine digits keep their leading zeros: 10^18 + 1.
        assert_eq!(
            bignum_to_decimal(false, &1_000_000_000_000_000_001u64.to_be_bytes()),
            "1000000000000000001"
        );
        // 2^256 - 1.
        assert_eq!(
            bignum_to_decimal(false, &[0xff; 32]),
            "115792089237316195423570985008687907853269984665640564039457584007913129639935"
        );
    }

    #[test]
    fn plutus_data_detailed_schema() {
        let data = PlutusData::Constr {
            alternative: 1,
            fields: vec![
                PlutusData::Int(-5),
                PlutusData::Bytes(vec![0xca, 0xfe]),
                PlutusData::List(vec![]),
                PlutusData::Map(vec![(PlutusData::Int(1), PlutusData::Bytes(vec![]))]),
                PlutusData::BigInt {
                    negative: false,
                    magnitude: vec![1, 0, 0, 0, 0, 0, 0, 0, 0],
                },
            ],
        };
        assert_eq!(
            render(|w| plutus_data(w, &data)),
            concat!(
                r#"{"constructor":1,"fields":[{"int":-5},{"bytes":"cafe"},{"list":[]},"#,
                r#"{"map":[{"k":{"int":1},"v":{"bytes":""}}]},{"int":18446744073709551616}]}"#
            )
        );
    }

    #[test]
    fn metadata_no_schema_form() {
        let value = Metadatum::Map(vec![
            (
                Metadatum::Text("msg".into()),
                Metadatum::List(vec![Metadatum::Text("hi".into())]),
            ),
            (Metadatum::Int(-7), Metadatum::Bytes(vec![0xab])),
            (Metadatum::Bytes(vec![0x01, 0x02]), Metadatum::Int(3)),
            (
                Metadatum::List(vec![Metadatum::Int(1), Metadatum::Text("a".into())]),
                Metadatum::Map(vec![]),
            ),
        ]);
        assert_eq!(
            render(|w| metadatum(w, &value)),
            r#"{"msg":["hi"],"-7":"0xab","0x0102":3,"[1,\"a\"]":{}}"#
        );
    }

    #[test]
    fn a_key_inside_a_key_is_json_text_in_json_text() {
        // {{{"a": 1}: 2}: 3}
        let inner = Metadatum::Map(vec![(Metadatum::Text("a".into()), Metadatum::Int(1))]);
        let middle = Metadatum::Map(vec![(inner, Metadatum::Int(2))]);
        let outer = Metadatum::Map(vec![(middle, Metadatum::Int(3))]);
        assert_eq!(
            render(|w| metadatum(w, &outer)),
            r#"{"{\"{\\\"a\\\":1}\":2}":3}"#
        );
    }

    #[test]
    fn native_script_file_format() {
        let script = NativeScript::All(vec![
            NativeScript::Signature(vec![0xaa]),
            NativeScript::Any(vec![
                NativeScript::InvalidBefore(5),
                NativeScript::InvalidHereafter(9),
            ]),
            NativeScript::AtLeast(
                1,
                vec![NativeScript::Guard {
                    is_script: true,
                    hash: vec![0xbb],
                }],
            ),
        ]);
        assert_eq!(
            render(|w| native_script(w, &script)),
            concat!(
                r#"{"type":"all","scripts":[{"type":"sig","keyHash":"aa"},"#,
                r#"{"type":"any","scripts":[{"type":"after","slot":5},{"type":"before","slot":9}]},"#,
                r#"{"type":"atLeast","required":1,"scripts":[{"type":"guard","scriptHash":"bb"}]}]}"#
            )
        );
    }

    #[test]
    fn opaque_values_carry_their_bytes() {
        assert_eq!(
            render(|w| plutus_data(w, &PlutusData::Opaque(vec![0x81, 0x00]))),
            r#"{"cbor":"8100"}"#
        );
        assert_eq!(
            render(|w| metadatum(w, &Metadatum::Opaque(vec![0x80]))),
            r#"{"cbor":"80"}"#
        );
        assert_eq!(
            render(|w| native_script(w, &NativeScript::Opaque(vec![0x80]))),
            r#"{"type":"cbor","cbor":"80"}"#
        );
    }
}
