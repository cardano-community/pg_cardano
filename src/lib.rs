mod helpers;
mod cip88_types;

mod tests;

use bech32::{self, decode, encode, Bech32, Hrp};
use bs58;
use hex;
use pgrx::prelude::*;
use pgrx::*;

use serde_json::Value as JsonValue;

use ciborium::de::from_reader;
use ciborium::ser::into_writer;
use ciborium::value::Value as CborValue;

use std::io::Cursor;

use blake2::digest::block_api::{Buffer, UpdateCore, VariableOutputCore};
use blake2::digest::Output;
use blake2::Blake2bVarCore;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};

use cardano_tx_decoder::JsonOptions;

use cip88_types::*;
use helpers::*;

pg_module_magic!();

/// Raises the PostgreSQL error for transaction bytes that cannot be decoded.
fn invalid_transaction(error: cardano_tx_decoder::DecodeError) -> ! {
    ereport!(
        ERROR,
        PgSqlErrorCode::ERRCODE_INVALID_BINARY_REPRESENTATION,
        format!("invalid transaction CBOR {error}")
    );
}

#[pg_schema]
mod cardano {
    use super::*;
    //Base58
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn base58_encode(input: &[u8]) -> String {
        bs58::encode(input).into_string()
    }

    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn base58_decode(input: &str) -> Vec<u8> {
        bs58::decode(input)
            .into_vec()
            .expect("Failed to decode Base58 string")
    }

    // Bech32
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn bech32_encode(hrp: &str, input: &[u8]) -> String {
        let hrp = Hrp::parse(hrp).expect("Failed to parse HRP");
        encode::<Bech32>(hrp, input).expect("Failed to encode Bech32")
    }

    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn bech32_decode_prefix(bech32_str: &str) -> String {
        let (hrp, _) = decode(bech32_str).expect("Failed to decode Bech32 string");
        hrp.to_string()
    }

    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn bech32_decode_data(bech32_str: &str) -> Vec<u8> {
        let (_, data) = decode(bech32_str).expect("Failed to decode Bech32 string");
        data
    }

    //Cbor
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn cbor_encode_jsonb(input: JsonB) -> Vec<u8> {
        let json: JsonValue = serde_json::from_value(input.0).expect("Failed to parse JsonB");
        let cbor: CborValue = json_to_cbor(&json);
        let mut buf = Vec::new();
        into_writer(&cbor, &mut buf)
            .expect("Failed to serialize CBOR");
        buf
    }


    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn cbor_decode_jsonb(
        cbor_bytes: &[u8], aggressive: bool
    ) -> JsonB {
        let cbor: CborValue = from_reader(Cursor::new(cbor_bytes)).expect("Failed to decode CBOR");
        JsonB(cbor_to_json(&cbor, false, aggressive))
    }

    #[pg_extern(create_or_replace, name = "cbor_decode_jsonb", immutable, strict, parallel_safe)]
    fn cbor_decode_jsonb_default(cbor_bytes: Vec<u8>) -> JsonB {
        cbor_decode_jsonb(&cbor_bytes, true)
    }

    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn cbor_decode_jsonb_hex2bytea(
        cbor_bytes: &[u8], aggressive: bool
    ) -> JsonB {
        let cbor: CborValue = from_reader(Cursor::new(cbor_bytes)).expect("Failed to decode CBOR");
        JsonB(cbor_to_json(&cbor, true, aggressive))
    }

    #[pg_extern(create_or_replace, name = "cbor_decode_jsonb_hex2bytea", immutable, strict, parallel_safe)]
    fn cbor_decode_jsonb_hex2bytea_default(cbor_bytes: Vec<u8>) -> JsonB {
        cbor_decode_jsonb_hex2bytea(&cbor_bytes, true)
    }

    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn cbor_decode_jsonb_ext(
        cbor_bytes: &[u8],
    ) -> JsonB {
        let cbor: CborValue = from_reader(Cursor::new(cbor_bytes)).expect("Failed to decode CBOR");
        JsonB(cbor_to_json_ext(&cbor))
    }

    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn cbor_encode_jsonb_ext(input: JsonB) -> Vec<u8> {
        let json: JsonValue =
            serde_json::from_value(input.0).expect("Failed to parse JsonB");
        let cbor: CborValue = json_to_cbor_ext(&json);
        let mut buf = Vec::new();
        into_writer(&cbor, &mut buf)
            .expect("Failed to serialize CBOR");
        buf
    }

    // Blake2B
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn blake2b_hash(input: &[u8], output_length: i32) -> Vec<u8> {
        let output_length = output_length as usize;
        if !(1..=64).contains(&output_length) {
            panic!("Output length must be between 1 and 64 bytes");
        }
        let mut hasher = Blake2bVarCore::new(output_length).expect("Invalid BLAKE2b output length");
        let mut buffer = Buffer::<Blake2bVarCore>::default();
        buffer.digest_blocks(input, |blocks| hasher.update_blocks(blocks));

        let mut output = Output::<Blake2bVarCore>::default();
        hasher.finalize_variable_core(&mut buffer, &mut output);
        output[..output_length].to_vec()
    }

    // ed25519 sign
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn ed25519_sign_message(secret_key_bytes: &[u8], message: &[u8]) -> Vec<u8> {
        let signing_key = SigningKey::from_bytes(
            &secret_key_bytes
                .try_into()
                .expect("Invalid secret key length"),
        );
        let signature: Signature = signing_key.sign(message);
        signature.to_bytes().to_vec()
    }

    // ed25519 verification
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn ed25519_verify_signature(
        public_key_bytes: &[u8],
        message: &[u8],
        signature_bytes: &[u8],
    ) -> bool {
        let verifying_key = VerifyingKey::from_bytes(
            &public_key_bytes
                .try_into()
                .expect("Invalid public key length"),
        )
        .expect("Invalid public key");
        let signature = Signature::try_from(&signature_bytes[..]).expect("Invalid signature");
        verifying_key.verify(message, &signature).is_ok()
    }

    //High-level tools
    // dRep view_id builders
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn tools_drep_id_encode_cip105(raw_id_bytes: &[u8], is_script: bool) -> String {
        let hrp = if is_script { "drep_script" } else { "drep_vkh" };
        bech32_encode(hrp, raw_id_bytes)
    }

    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn tools_drep_id_encode_cip129(raw_id_bytes: &[u8], is_script: bool) -> String {
        //add 22[0010 0010] for keyhash;
        //add 23[0010 0011] for script;
        let byte_prefix = if is_script { 0x23 } else { 0x22 };
        let hrp = "drep";

        let mut input_with_prefix = Vec::with_capacity(1 + raw_id_bytes.len());
        input_with_prefix.push(byte_prefix);
        input_with_prefix.extend_from_slice(raw_id_bytes);

        bech32_encode(hrp, &input_with_prefix)
    }

    //Asset Name Reader
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn tools_read_asset_name(name: &[u8]) -> String {
        match std::str::from_utf8(name) {
            Ok(utf8_str) => utf8_str.to_string(),
            Err(_) => hex::encode(name),
        }
    }

    // Shelley Addr builder
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn tools_shelley_address_build(
        payment_cred: &[u8],
        p_cred_has_script: bool,
        stake_cred: &[u8],
        s_cred_has_script: bool,
        network_id: i32,
    ) -> String {
        if network_id > 1 {
            panic!("Invalid network_id: {}. Expected value 0 or 1.", network_id);
        }

        let addr_type: u8 = if payment_cred.is_empty() {
            match s_cred_has_script {
                false => 0b1110, // STK_KEY
                true => 0b1111,  // STK_SCRIPT
            }
        } else if stake_cred.is_empty() {
            match p_cred_has_script {
                false => 0b0110, // PMT_KEY:NONE
                true => 0b0111,  // PMT_SCRIPT:NONE
            }
        } else {
            match (p_cred_has_script, s_cred_has_script) {
                (false, false) => 0b0000, // PMT_KEY:STK_KEY
                (true, false) => 0b0001,  // PMT_SCRIPT:STK_KEY
                (false, true) => 0b0010,  // PMT_KEY:STK_SCRIPT
                (true, true) => 0b0011,   // PMT_SCRIPT:STK_SCRIPT
            }
        };

        if !payment_cred.is_empty() && payment_cred.len() != 28 {
            panic!(
                "Invalid payment_cred length: {}. Expected 28 bytes.",
                payment_cred.len()
            );
        }

        if stake_cred.len() != 28 && !stake_cred.is_empty() {
            panic!(
                "Invalid stake_cred length: {}. Expected 28 bytes.",
                stake_cred.len()
            );
        }

        let mut address_bytes = Vec::with_capacity(1 + payment_cred.len() + stake_cred.len());
        let combined_byte = (addr_type << 4) | (network_id as u8 & 0x0F);
        address_bytes.push(combined_byte);
        address_bytes.extend_from_slice(payment_cred);
        address_bytes.extend_from_slice(stake_cred);

        let addr_prefix = if payment_cred.is_empty() {
            if network_id == 0 {
                "stake_test"
            } else {
                "stake"
            }
        } else {
            if network_id == 0 {
                "addr_test"
            } else {
                "addr"
            }
        };

        bech32_encode(addr_prefix, &address_bytes)
    }

    // Shelley Addr extractors
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn tools_shelley_addr_extract_payment_cred(shelley_address_bech32: &str) -> Vec<u8> {
        let raw_address = bech32_decode_data(&shelley_address_bech32);
        let addr_type_byte = raw_address[0] >> 4;

        match addr_type_byte {
            0b0000 | 0b0001 | 0b0010 | 0b0011 | 0b0100 | 0b0101 | 0b0110 | 0b0111 => {
                helper_shelley_addr_extract_main_cred(bech32_decode_data, &shelley_address_bech32)
            }
            0b1110 | 0b1111 => panic!("Address does not contain payment data!"),
            _ => panic!("Invalid addr type. Expected Shelley-era address."),
        }
    }

    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn tools_shelley_addr_extract_stake_cred(shelley_address_bech32: &str) -> Vec<u8> {
        let raw_address = bech32_decode_data(&shelley_address_bech32);
        let addr_type_byte = raw_address[0] >> 4;

        match addr_type_byte {
            0b0000 | 0b0001 | 0b0010 | 0b0011 | 0b0100 | 0b0101 | 0b0110 | 0b0111 => {
                helper_shelley_addr_extract_additional_cred(
                    bech32_decode_data,
                    &shelley_address_bech32,
                )
            }
            0b1110 | 0b1111 => {
                helper_shelley_addr_extract_main_cred(bech32_decode_data, &shelley_address_bech32)
            }
            _ => panic!("Invalid addr type. Expected Shelley-era address."),
        }
    }

    // Shelley Addr type detector
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn tools_shelley_addr_get_type(shelley_address_bech32: &str) -> String {
        let raw_address = bech32_decode_data(&shelley_address_bech32);
        let addr_type_byte = raw_address[0] >> 4;

        let addr_type = match addr_type_byte {
            0b0000 => "PMT_KEY:STK_KEY",
            0b0001 => "PMT_SCRIPT:STK_KEY",
            0b0010 => "PMT_KEY:STK_SCRIPT",
            0b0011 => "PMT_SCRIPT:STK_SCRIPT",
            0b0100 => "PMT_KEY:POINTER",
            0b0101 => "PMT_SCRIPT:POINTER",
            0b0110 => "PMT_KEY:NONE",
            0b0111 => "PMT_SCRIPT:NONE",
            0b1110 => "STK_KEY",
            0b1111 => "STK_SCRIPT",
            _ => "UNKNOWN",
        };
        addr_type.to_string()
    }


    //cip_88 tools
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn tools_verify_cip88_pool_key_registration(cbor_data: &[u8]) -> bool {
        let Some((metadata, payload)) = Cip88Metadata::from_cbor(cbor_data) else {
            return false;
        };

        let registration = metadata.registration;

        let pool_id = registration.payload.pool_id;

        let Some(RegistrationWitness::Cose(witness)) =
            registration.witnesses.first()
        else {
            return false;
        };

        let pubkey = &witness.key.public_key;
        let signature = &witness.signature.signature;
        let protected_header = &witness.signature.protected_header.raw;
        let address = &witness.signature.protected_header.address;
        let signed_payload = &witness.signature.payload;
        let need_hash = witness.signature.hashed;


        let payload_hash = blake2b_hash(payload, 32);

        let message_payload = if need_hash {
            blake2b_hash(&payload_hash, 28)
        } else {
            payload_hash
        };

        if message_payload != *signed_payload {
            return false;
        }

        let message_value = CborValue::Array(vec![
            CborValue::Text("Signature1".to_owned()),
            CborValue::Bytes(protected_header.to_vec()),
            CborValue::Bytes(Vec::new()),
            CborValue::Bytes(message_payload),
        ]);

        let mut message = Vec::new();

        if ciborium::into_writer(&message_value, &mut message).is_err() {
            return false;
        }

        let expected_address = blake2b_hash(&pubkey.as_slice(), 28);

        if address.as_slice() != expected_address || pool_id.as_slice() != expected_address {
            return false;
        }

        let (Ok(public_key), Ok(signature)) = (
            pubkey.as_slice().try_into(),
            Signature::from_slice(&signature.as_slice()),
        ) else {
            return false;
        };

        VerifyingKey::from_bytes(public_key)
            .is_ok_and(|key| key.verify_strict(&message, &signature).is_ok())
    }

    // Transactions

    /// Decodes a transaction of any era, Byron to Dijkstra, into JSON text.
    ///
    /// `include_bytes` adds the bytes of scripts, datums and redeemers next to
    /// their decoded form and hash.
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn tx_decode_text(tx_cbor: &[u8], include_bytes: bool) -> String {
        match cardano_tx_decoder::decode_to_json(tx_cbor, &JsonOptions { include_bytes }) {
            Ok(json) => json,
            Err(error) => invalid_transaction(error),
        }
    }

    #[pg_extern(create_or_replace, name = "tx_decode_text", immutable, strict, parallel_safe)]
    fn tx_decode_text_default(tx_cbor: &[u8]) -> String {
        tx_decode_text(tx_cbor, true)
    }

    /// Decodes one output of a transaction into JSON text, in the same form it
    /// has in `tx_decode_text`. The index after the last output is the
    /// collateral return. Returns NULL when the transaction has no output at
    /// that index.
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn tx_output_text(tx_cbor: &[u8], index: i32, include_bytes: bool) -> Option<String> {
        let index = usize::try_from(index).ok()?;
        match cardano_tx_decoder::output_to_json(tx_cbor, index, &JsonOptions { include_bytes }) {
            Ok(json) => json,
            Err(error) => invalid_transaction(error),
        }
    }

    #[pg_extern(create_or_replace, name = "tx_output_text", immutable, strict, parallel_safe)]
    fn tx_output_text_default(tx_cbor: &[u8], index: i32) -> Option<String> {
        tx_output_text(tx_cbor, index, true)
    }

    // `tx_decode` and `tx_output` are the functions above with their text cast
    // to `jsonb`, as SQL functions that the planner inlines. PostgreSQL parses
    // the text itself, so a number of any size and data nested thousands of
    // levels deep arrive as the decoder wrote them. `pgrx::JsonB` is not used:
    // it holds a `serde_json::Value`, and parsing the text into one fails
    // beyond 128 levels of nesting and makes a call about two thirds slower.
    extension_sql!(
        r#"
CREATE OR REPLACE FUNCTION cardano."tx_decode"(
	"tx_cbor" bytea,
	"include_bytes" bool
) RETURNS jsonb
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE sql
RETURN cardano."tx_decode_text"("tx_cbor", "include_bytes")::jsonb;

CREATE OR REPLACE FUNCTION cardano."tx_decode"(
	"tx_cbor" bytea
) RETURNS jsonb
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE sql
RETURN cardano."tx_decode_text"("tx_cbor")::jsonb;

CREATE OR REPLACE FUNCTION cardano."tx_output"(
	"tx_cbor" bytea,
	"index" INT,
	"include_bytes" bool
) RETURNS jsonb
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE sql
RETURN cardano."tx_output_text"("tx_cbor", "index", "include_bytes")::jsonb;

CREATE OR REPLACE FUNCTION cardano."tx_output"(
	"tx_cbor" bytea,
	"index" INT
) RETURNS jsonb
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE sql
RETURN cardano."tx_output_text"("tx_cbor", "index")::jsonb;
"#,
        name = "tx_jsonb_functions",
        requires = [
            tx_decode_text,
            tx_decode_text_default,
            tx_output_text,
            tx_output_text_default
        ],
    );

    /// Computes the id of a transaction: the Blake2b-256 hash of its body, or
    /// of the whole transaction for Byron.
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn tx_hash(tx_cbor: &[u8]) -> Vec<u8> {
        match cardano_tx_decoder::transaction_hash(tx_cbor) {
            Ok(hash) => hash.to_vec(),
            Err(error) => invalid_transaction(error),
        }
    }

    /// Returns why a transaction cannot be decoded, or NULL when it can. For
    /// checking stored transactions without stopping at the first failure.
    #[pg_extern(create_or_replace, immutable, strict, parallel_safe)]
    pub(crate) fn tx_decode_error(tx_cbor: &[u8]) -> Option<String> {
        cardano_tx_decoder::decode(tx_cbor)
            .err()
            .map(|error| error.to_string())
    }

}



////////////////////// TESTS ///////////////////////////

/// This module is required by `cargo pgrx test` invocations.
/// It must be visible at the root of your extension crate.
#[cfg(test)]
pub mod pg_test {
    pub fn setup(_options: Vec<&str>) {
        // perform one-off initialization when the pg_test framework starts
    }

    #[must_use]
    pub fn postgresql_conf_options() -> Vec<&'static str> {
        // return any postgresql.conf settings that are required for your tests
        vec![]
    }
}
