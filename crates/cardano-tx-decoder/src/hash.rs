//! The Blake2b digests the ledger uses, and the hashes built from them.

use blake2::digest::consts::{U20, U28, U32};
use blake2::{Blake2b, Digest};

use crate::model::Script;

/// Blake2b-256: transaction ids, datum hashes and auxiliary data hashes.
pub fn blake2b_256(data: &[u8]) -> [u8; 32] {
    Blake2b::<U32>::digest(data).into()
}

/// Blake2b-224: key hashes and script hashes.
pub fn blake2b_224(data: &[u8]) -> [u8; 28] {
    Blake2b::<U28>::digest(data).into()
}

/// The hash of a script: Blake2b-224 over a language byte followed by the
/// script. The byte is 0 for a native script and the version number for a
/// Plutus script; a native script is hashed in the encoding it was written in.
pub fn script_hash(script: &Script) -> [u8; 28] {
    let (language, bytes) = match script {
        Script::Native { raw, .. } => (0, raw.as_slice()),
        Script::Plutus { version, bytes } => (*version, bytes.as_slice()),
    };
    let mut hasher = Blake2b::<U28>::new();
    hasher.update([language]);
    hasher.update(bytes);
    hasher.finalize().into()
}

/// The digest behind a CIP-14 asset fingerprint: Blake2b-160 over the policy
/// id followed by the asset name.
pub fn asset_fingerprint_digest(policy_id: &[u8], asset_name: &[u8]) -> [u8; 20] {
    let mut hasher = Blake2b::<U20>::new();
    hasher.update(policy_id);
    hasher.update(asset_name);
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn blake2b_256_of_empty_input() {
        assert_eq!(
            hex(&blake2b_256(b"")),
            "0e5751c026e543b2e8ab2eb06099daa1d1e5df47778f7787faab45cdf12fe3a8"
        );
    }

    #[test]
    fn blake2b_224_of_empty_input() {
        assert_eq!(
            hex(&blake2b_224(b"")),
            "836cc68931c2e4e3e838602eca1902591d216837bafddfe6f0c8cb07"
        );
    }
}
