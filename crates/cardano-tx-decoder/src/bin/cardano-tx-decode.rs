//! Decodes transactions given as hexadecimal CBOR, one per line on standard
//! input or one per argument, and prints one line of JSON for each.
//!
//! A transaction that cannot be decoded prints `{"error": "..."}` and makes
//! the exit status 1. `--hash` prints only the transaction id; `--no-bytes`
//! leaves out the bytes of scripts, datums and redeemers.

use std::io::{self, BufRead, Write};
use std::process::ExitCode;

use cardano_tx_decoder::{JsonOptions, decode_to_json, transaction_hash};

fn main() -> ExitCode {
    let mut hash_only = false;
    let mut options = JsonOptions::default();
    let mut inputs = Vec::new();
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--hash" => hash_only = true,
            "--no-bytes" => options.include_bytes = false,
            "-h" | "--help" => {
                println!("usage: cardano-tx-decode [--hash] [--no-bytes] [HEX ...]");
                println!(
                    "Reads one transaction per line from standard input when no HEX is given."
                );
                return ExitCode::SUCCESS;
            }
            _ => inputs.push(argument),
        }
    }

    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    let mut all_decoded = true;
    let mut handle = |line: &str| {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        let result = parse_hex(line).and_then(|cbor| {
            if hash_only {
                transaction_hash(&cbor)
                    .map(|hash| hash.iter().map(|b| format!("{b:02x}")).collect())
                    .map_err(|e| e.to_string())
            } else {
                decode_to_json(&cbor, &options).map_err(|e| e.to_string())
            }
        });
        let line = match result {
            Ok(line) => line,
            Err(message) => {
                all_decoded = false;
                format!("{{\"error\":{message:?}}}")
            }
        };
        // A closed pipe ends the run quietly.
        if writeln!(out, "{line}").is_err() {
            std::process::exit(0);
        }
    };

    if inputs.is_empty() {
        for line in io::stdin().lock().lines() {
            match line {
                Ok(line) => handle(&line),
                Err(e) => {
                    eprintln!("cardano-tx-decode: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
    } else {
        for input in &inputs {
            handle(input);
        }
    }

    if all_decoded {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn parse_hex(text: &str) -> Result<Vec<u8>, String> {
    let text = text.strip_prefix("\\x").unwrap_or(text);
    if !text.len().is_multiple_of(2) {
        return Err("hexadecimal input has an odd number of digits".to_string());
    }
    text.as_bytes()
        .chunks(2)
        .map(|pair| {
            std::str::from_utf8(pair)
                .ok()
                .and_then(|digits| u8::from_str_radix(digits, 16).ok())
                .ok_or_else(|| "input is not hexadecimal".to_string())
        })
        .collect()
}
