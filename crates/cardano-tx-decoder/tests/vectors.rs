//! Regression vectors: transactions with the JSON this decoder produced for
//! them when that output was checked against an independent reading.
//!
//! Each file under `tests/vectors` holds the CBOR of one transaction, where
//! it comes from, and the expected JSON. See `tests/vectors/README.md`.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

use cardano_tx_decoder::{JsonOptions, decode_to_json, transaction_hash};
use serde::Deserialize;
use serde_json::Value;

/// Runs a test on a thread with a large stack.
///
/// Two vectors nest a native script and metadata to the decoder's limit,
/// which gives JSON about 2,000 levels deep. The decoder does not use the
/// call stack for that, but `serde_json` does, to parse, compare and drop
/// the values these tests work with.
fn on_a_large_stack(test: fn()) {
    thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
}

/// Parses JSON of any depth.
fn parse(text: &str) -> serde_json::Result<Value> {
    let mut deserializer = serde_json::Deserializer::from_str(text);
    deserializer.disable_recursion_limit();
    let value = Value::deserialize(&mut deserializer)?;
    deserializer.end()?;
    Ok(value)
}

fn read_vector(path: &Path) -> Value {
    parse(&fs::read_to_string(path).unwrap()).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn vector_files() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    files.sort();
    files
}

fn from_hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn vectors_decode_to_their_recorded_json() {
    on_a_large_stack(|| {
        let files = vector_files();
        assert!(
            files.len() >= 20,
            "expected the vector set, found {} files",
            files.len()
        );
        for path in files {
            let name = path.display();
            let vector = read_vector(&path);
            let cbor = from_hex(vector["cbor"].as_str().unwrap());

            let json = decode_to_json(&cbor, &JsonOptions::default())
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let actual = parse(&json).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(
                actual == vector["expected"],
                "{name}: not the recorded JSON"
            );

            // The id is the one the chain knows the transaction by, and the
            // envelope-only path computes the same.
            assert_eq!(actual["hash"], vector["tx_hash"], "{name}");
            assert_eq!(
                to_hex(&transaction_hash(&cbor).unwrap()),
                vector["tx_hash"].as_str().unwrap(),
                "{name}"
            );
        }
    });
}

#[test]
fn leaving_out_bytes_only_removes_bytes() {
    on_a_large_stack(|| {
        let options = JsonOptions {
            include_bytes: false,
        };
        for path in vector_files() {
            let name = path.display();
            let vector = read_vector(&path);
            let cbor = from_hex(vector["cbor"].as_str().unwrap());
            let json = decode_to_json(&cbor, &options).unwrap_or_else(|e| panic!("{name}: {e}"));
            let actual = parse(&json).unwrap_or_else(|e| panic!("{name}: {e}"));

            let mut expected = vector["expected"].clone();
            remove_bytes(&mut expected);
            assert!(
                actual == expected,
                "{name}: not the recorded JSON without bytes"
            );
        }
    });
}

/// Removes the `bytes` member from every script, datum and redeemer object:
/// those are the objects that also carry a `hash`.
fn remove_bytes(value: &mut Value) {
    match value {
        Value::Object(members) => {
            if members.contains_key("hash") {
                members.remove("bytes");
            }
            members.values_mut().for_each(remove_bytes);
        }
        Value::Array(items) => items.iter_mut().for_each(remove_bytes),
        _ => {}
    }
}

#[test]
fn truncating_a_vector_never_panics() {
    on_a_large_stack(|| {
        // Every prefix of a valid transaction is invalid input of a realistic
        // kind; decoding must return, with an error for all but the whole.
        for path in vector_files().into_iter().take(12) {
            let vector = read_vector(&path);
            let cbor = from_hex(vector["cbor"].as_str().unwrap());
            for len in 0..cbor.len() {
                assert!(
                    cardano_tx_decoder::decode(&cbor[..len]).is_err(),
                    "{}: prefix of {len} bytes decoded",
                    path.display()
                );
            }
        }
    });
}

#[test]
fn flipping_bytes_of_a_vector_never_panics() {
    on_a_large_stack(|| {
        // Single-byte corruptions must be handled, whether refused or decoded.
        for path in vector_files().into_iter().take(12) {
            let vector = read_vector(&path);
            let cbor = from_hex(vector["cbor"].as_str().unwrap());
            let mut corrupted = cbor.clone();
            for position in 0..cbor.len() {
                for mask in [0x01u8, 0x80, 0xff] {
                    corrupted[position] = cbor[position] ^ mask;
                    if let Ok(tx) = cardano_tx_decoder::decode(&corrupted) {
                        let _ = cardano_tx_decoder::to_json(&tx, &JsonOptions::default());
                    }
                }
                corrupted[position] = cbor[position];
            }
        }
    });
}
