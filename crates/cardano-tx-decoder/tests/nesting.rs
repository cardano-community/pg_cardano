//! Deep nesting must not use the call stack.
//!
//! A transaction can nest Plutus data, metadata and native scripts as many
//! levels deep as it has bytes, and the decoder runs inside database server
//! processes, where running out of stack ends the process. Each case here
//! nests one kind of value 20,000 levels deep, more than the 16,384 bytes of
//! a transaction on mainnet allow, and is decoded, written as JSON and
//! dropped on a thread with a small stack. A decoder that used one function
//! call for each level would need megabytes.

use std::thread;

use cardano_tx_decoder::{JsonOptions, MAX_NESTING_DEPTH, decode, to_json};

/// Levels of nesting in each case.
const LEVELS: usize = 20_000;

/// Stack of the thread that decodes. A debug build needs about 60 KB for a
/// transaction without any nesting.
const STACK_BYTES: usize = 256 * 1024;

/// The first bytes of a CBOR item of the given major type.
fn head(major: u8, argument: usize) -> Vec<u8> {
    let major = major << 5;
    match argument {
        0..=23 => vec![major | argument as u8],
        24..=0xff => vec![major | 24, argument as u8],
        0x100..=0xffff => [&[major | 25][..], &(argument as u16).to_be_bytes()].concat(),
        _ => [&[major | 26][..], &(argument as u32).to_be_bytes()].concat(),
    }
}

fn byte_string(bytes: &[u8]) -> Vec<u8> {
    [head(2, bytes.len()), bytes.to_vec()].concat()
}

/// `opening`, `LEVELS` times, then `innermost`, then `closing`, `LEVELS` times.
fn nested(opening: &[u8], innermost: &[u8], closing: &[u8]) -> Vec<u8> {
    [
        opening.repeat(LEVELS),
        innermost.to_vec(),
        closing.repeat(LEVELS),
    ]
    .concat()
}

/// A transaction in the form of Alonzo to Conway that carries the given values.
fn transaction(
    inline_datum: Option<&[u8]>,
    witness_datum: Option<&[u8]>,
    native_script: Option<&[u8]>,
    metadatum: Option<&[u8]>,
) -> Vec<u8> {
    let mut output = vec![
        [
            vec![0x00],
            byte_string(&[[0x61].as_slice(), &[0; 28]].concat()),
        ]
        .concat(),
        vec![0x01, 0x01],
    ];
    if let Some(datum) = inline_datum {
        // 2: [1, #6.24(bytes)]
        output.push([vec![0x02, 0x82, 0x01, 0xd8, 0x18], byte_string(datum)].concat());
    }
    let input = [vec![0x82], byte_string(&[0; 32]), vec![0x00]].concat();
    let body = [
        vec![0xa3, 0x00, 0x81],
        input,
        vec![0x01, 0x81],
        head(5, output.len()),
        output.concat(),
        vec![0x02, 0x00],
    ]
    .concat();

    let mut witnesses = Vec::new();
    if let Some(script) = native_script {
        witnesses.push([&[0x01, 0x81][..], script].concat());
    }
    if let Some(datum) = witness_datum {
        witnesses.push([&[0x04, 0x81][..], datum].concat());
        // 5: [[spend, 0, data, [0, 0]]]
        witnesses.push(
            [
                &[0x05, 0x81, 0x84, 0x00, 0x00][..],
                datum,
                &[0x82, 0x00, 0x00],
            ]
            .concat(),
        );
    }
    let witnesses = [head(5, witnesses.len()), witnesses.concat()].concat();

    let auxiliary = match metadatum {
        Some(value) => [&[0xa1, 0x01][..], value].concat(),
        None => vec![0xf6],
    };
    [vec![0x84], body, witnesses, vec![0xf5], auxiliary].concat()
}

/// The deepest nesting of arrays and objects in JSON text, counted without
/// parsing so that no parser limit applies.
fn nesting_of(json: &str) -> usize {
    let (mut depth, mut deepest, mut in_string, mut escaped) = (0usize, 0usize, false, false);
    for byte in json.bytes() {
        if in_string {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'[' | b'{' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b']' | b'}' => depth -= 1,
            _ => {}
        }
    }
    deepest
}

/// Decodes, writes and drops a transaction on a thread with a small stack,
/// and returns its JSON.
fn decode_on_a_small_stack(name: &str, cbor: Vec<u8>) -> String {
    thread::Builder::new()
        .name(name.to_string())
        .stack_size(STACK_BYTES)
        .spawn(move || {
            let tx = decode(&cbor).unwrap();
            to_json(&tx, &JsonOptions::default())
        })
        .unwrap()
        .join()
        .unwrap_or_else(|_| panic!("{name}: the thread did not finish"))
}

#[test]
fn deep_plutus_data_does_not_use_the_stack() {
    let cases: [(&str, Vec<u8>); 5] = [
        ("list", nested(&[0x81], &[0x00], &[])),
        ("constructor", nested(&[0xd8, 0x79, 0x81], &[0x00], &[])),
        (
            "constructor in the general form",
            nested(&[0xd8, 0x66, 0x82, 0x00, 0x81], &[0x00], &[]),
        ),
        ("map in the value", nested(&[0xa1, 0x00], &[0x00], &[])),
        ("map in the key", nested(&[0xa1], &[0x00], &[0x00])),
    ];
    for (name, data) in cases {
        for (place, cbor) in [
            ("inline datum", transaction(Some(&data), None, None, None)),
            (
                "witness datum and redeemer",
                transaction(None, Some(&data), None, None),
            ),
        ] {
            let json = decode_on_a_small_stack(name, cbor);
            let nesting = nesting_of(&json);
            assert!(
                nesting > MAX_NESTING_DEPTH && nesting <= 8 + 3 * MAX_NESTING_DEPTH,
                "{name} as {place}: {nesting} levels of JSON"
            );
            assert!(json.contains(r#"{"cbor":""#), "{name} as {place}");
        }
    }
}

#[test]
fn deep_metadata_does_not_use_the_stack() {
    let cases: [(&str, Vec<u8>); 3] = [
        ("list", nested(&[0x81], &[0x00], &[])),
        ("map in the value", nested(&[0xa1, 0x00], &[0x00], &[])),
        ("map in the key", nested(&[0xa1], &[0x00], &[0x00])),
    ];
    for (name, metadatum) in cases {
        let cbor = transaction(None, None, None, Some(&metadatum));
        let size = cbor.len();
        let json = decode_on_a_small_stack(name, cbor);
        assert!(nesting_of(&json) <= 8 + MAX_NESTING_DEPTH, "{name}");
        assert!(json.contains("cbor"), "{name}");
        // The JSON is not much longer than the transaction.
        assert!(
            json.len() < 8 * size,
            "{name}: {} bytes of JSON",
            json.len()
        );
    }
}

#[test]
fn deep_native_scripts_do_not_use_the_stack() {
    let signature = [[0x82, 0x00].as_slice(), &byte_string(&[0; 28])].concat();
    let cases: [(&str, Vec<u8>); 2] = [
        ("all", nested(&[0x82, 0x01, 0x81], &signature, &[])),
        (
            "at least",
            nested(&[0x83, 0x03, 0x01, 0x81], &signature, &[]),
        ),
    ];
    for (name, script) in cases {
        let json = decode_on_a_small_stack(name, transaction(None, None, Some(&script), None));
        let nesting = nesting_of(&json);
        assert!(
            nesting > MAX_NESTING_DEPTH && nesting <= 8 + 2 * MAX_NESTING_DEPTH,
            "{name}: {nesting} levels of JSON"
        );
        assert!(json.contains(r#""type":"cbor""#), "{name}");
    }
}
