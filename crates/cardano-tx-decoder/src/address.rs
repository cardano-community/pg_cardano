//! Addresses and the other identifiers that have a text form.
//!
//! Nothing here validates an address beyond what is needed to read it: the
//! ledger already accepted it. Where a text form cannot be produced the
//! functions return `None` and the caller falls back to the bytes.

use std::borrow::Cow;

use bech32::{Bech32, Hrp};

use crate::hash::asset_fingerprint_digest;

/// Length of a key hash or script hash.
const CREDENTIAL_LEN: usize = 28;
/// The network id of mainnet, in the low four bits of an address header.
const MAINNET: u8 = 1;

/// The address types of CIP-19, from the high four bits of the header byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressKind {
    /// Payment credential and stake credential.
    Base,
    /// Payment credential and a pointer to a stake registration certificate.
    Pointer,
    /// Payment credential only.
    Enterprise,
    /// Stake credential only: a reward account.
    Reward,
    /// A Byron address: CBOR, with no header byte.
    Byron,
    /// A header this decoder does not know.
    Unknown,
}

/// A view of address bytes.
#[derive(Clone, Copy, Debug)]
pub struct Address<'a> {
    bytes: &'a [u8],
}

/// The pointer of a pointer address: the place on the chain of the certificate
/// that registered a stake credential.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pointer {
    pub slot: u32,
    pub tx_index: u16,
    pub certificate_index: u16,
}

/// Header bits that are clear in every Shelley address an output can hold: the
/// high bit, and all of the network id but its lowest bit.
const NOT_AN_OUTPUT_ADDRESS: u8 = 0b1000_1110;
/// Header bit that is clear in a base address.
const NOT_BASE: u8 = 0b0100_0000;
/// Header bit that tells an enterprise address from a pointer address.
const ENTERPRISE: u8 = 0b0010_0000;
/// Where the stake part of an address starts: after the header and the payment credential.
const STAKE_PART: usize = 1 + CREDENTIAL_LEN;

/// The bytes of an output's address as the ledger keeps them.
///
/// They are the bytes written in the transaction, with two exceptions that the
/// ledger still honours for the transactions of its first years:
///
/// * Until protocol version 7 bytes could follow an address. The ledger reads
///   the address and drops what follows.
/// * Until protocol version 9 the three numbers of a pointer could be of any
///   size and written at any length. The ledger reads them, takes the pointer
///   to be (0, 0, 0) when one of them does not fit (32 bits for the slot, 16
///   bits for each index), and keeps the pointer in its shortest form.
///
/// An address the ledger would not have accepted is returned as it is.
pub fn ledger_form(written: &[u8]) -> Cow<'_, [u8]> {
    let Some(&header) = written.first() else {
        return Cow::Borrowed(written);
    };
    if header & NOT_AN_OUTPUT_ADDRESS != 0 {
        // A Byron address, or no address the ledger knows.
        return Cow::Borrowed(written);
    }
    if header & NOT_BASE == 0 {
        return Cow::Borrowed(
            written
                .get(..STAKE_PART + CREDENTIAL_LEN)
                .unwrap_or(written),
        );
    }
    if header & ENTERPRISE != 0 {
        return Cow::Borrowed(written.get(..STAKE_PART).unwrap_or(written));
    }
    let Some(pointer) = read_pointer(written) else {
        return Cow::Borrowed(written);
    };
    let mut kept = Vec::with_capacity(written.len());
    kept.extend_from_slice(&written[..STAKE_PART]);
    write_pointer_number(&mut kept, u64::from(pointer.slot));
    write_pointer_number(&mut kept, u64::from(pointer.tx_index));
    write_pointer_number(&mut kept, u64::from(pointer.certificate_index));
    if kept == written {
        Cow::Borrowed(written)
    } else {
        Cow::Owned(kept)
    }
}

/// Reads the pointer of a pointer address the way the ledger reads one from
/// an old transaction: numbers of any length, of which only the low 64 bits
/// count, and (0, 0, 0) for a pointer with a number that is out of range.
fn read_pointer(address: &[u8]) -> Option<Pointer> {
    let mut rest = address.get(STAKE_PART..)?;
    let slot = read_pointer_number(&mut rest)?;
    let tx_index = read_pointer_number(&mut rest)?;
    let certificate_index = read_pointer_number(&mut rest)?;
    let in_range = || {
        Some(Pointer {
            slot: u32::try_from(slot).ok()?,
            tx_index: u16::try_from(tx_index).ok()?,
            certificate_index: u16::try_from(certificate_index).ok()?,
        })
    };
    Some(in_range().unwrap_or(Pointer {
        slot: 0,
        tx_index: 0,
        certificate_index: 0,
    }))
}

/// Reads a number written seven bits to the byte, most significant first,
/// with the high bit set on every byte but the last.
fn read_pointer_number(bytes: &mut &[u8]) -> Option<u64> {
    let mut value: u64 = 0;
    loop {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        value = (value << 7) | u64::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
}

/// Writes a number in the shortest form of the encoding above.
fn write_pointer_number(out: &mut Vec<u8>, value: u64) {
    let groups = (64 - value.leading_zeros()).div_ceil(7).max(1);
    for group in (0..groups).rev() {
        let bits = ((value >> (7 * group)) & 0x7f) as u8;
        out.push(if group == 0 { bits } else { bits | 0x80 });
    }
}

/// A credential found in an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddressCredential<'a> {
    pub is_script: bool,
    pub hash: &'a [u8],
}

impl<'a> Address<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    fn header(&self) -> Option<u8> {
        self.bytes.first().copied()
    }

    pub fn kind(&self) -> AddressKind {
        match self.header().map(|header| header >> 4) {
            Some(0..=3) => AddressKind::Base,
            Some(4 | 5) => AddressKind::Pointer,
            Some(6 | 7) => AddressKind::Enterprise,
            Some(8) => AddressKind::Byron,
            Some(14 | 15) => AddressKind::Reward,
            _ => AddressKind::Unknown,
        }
    }

    /// The network id of a Shelley address: 1 for mainnet, 0 for the test networks.
    pub fn network_id(&self) -> Option<u8> {
        match self.kind() {
            AddressKind::Byron | AddressKind::Unknown => None,
            _ => self.header().map(|header| header & 0x0f),
        }
    }

    fn credential_at(&self, offset: usize, is_script: bool) -> Option<AddressCredential<'a>> {
        self.bytes
            .get(offset..offset + CREDENTIAL_LEN)
            .map(|hash| AddressCredential { is_script, hash })
    }

    /// The payment credential of a base, pointer or enterprise address.
    pub fn payment_credential(&self) -> Option<AddressCredential<'a>> {
        match self.kind() {
            AddressKind::Base | AddressKind::Pointer | AddressKind::Enterprise => {
                self.credential_at(1, self.header()? & 0x10 != 0)
            }
            _ => None,
        }
    }

    /// The pointer of a pointer address, as the ledger reads it.
    pub fn pointer(&self) -> Option<Pointer> {
        match self.kind() {
            AddressKind::Pointer => read_pointer(self.bytes),
            _ => None,
        }
    }

    /// The stake credential of a base address or a reward account. A pointer
    /// address has one too, but finding it takes the chain, not the address.
    pub fn stake_credential(&self) -> Option<AddressCredential<'a>> {
        match self.kind() {
            AddressKind::Base => self.credential_at(1 + CREDENTIAL_LEN, self.header()? & 0x20 != 0),
            AddressKind::Reward => self.credential_at(1, self.header()? & 0x10 != 0),
            _ => None,
        }
    }

    /// The text form: Base58 for a Byron address, Bech32 otherwise.
    pub fn text(&self) -> Option<String> {
        let mainnet = self.network_id() == Some(MAINNET);
        match self.kind() {
            AddressKind::Byron => Some(bs58::encode(self.bytes).into_string()),
            AddressKind::Reward => bech32(if mainnet { "stake" } else { "stake_test" }, self.bytes),
            AddressKind::Base | AddressKind::Pointer | AddressKind::Enterprise => {
                bech32(if mainnet { "addr" } else { "addr_test" }, self.bytes)
            }
            AddressKind::Unknown => None,
        }
    }

    /// The reward account, in text form, that the stake credential of a base
    /// address or reward account belongs to.
    pub fn stake_address(&self) -> Option<String> {
        let credential = self.stake_credential()?;
        let network = self.network_id()?;
        let mut bytes = Vec::with_capacity(1 + CREDENTIAL_LEN);
        bytes.push(if credential.is_script { 0xf0 } else { 0xe0 } | network);
        bytes.extend_from_slice(credential.hash);
        Address::new(&bytes).text()
    }
}

/// Bech32 without the length limit of BIP-173, which Cardano does not apply.
pub fn bech32(prefix: &str, data: &[u8]) -> Option<String> {
    let hrp = Hrp::parse(prefix).ok()?;
    bech32::encode::<Bech32>(hrp, data).ok()
}

/// A pool id: `pool1...`
pub fn pool_id(key_hash: &[u8]) -> Option<String> {
    bech32("pool", key_hash)
}

/// The governance credentials that CIP-129 gives a header byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GovernanceRole {
    CommitteeHot,
    CommitteeCold,
    Drep,
}

/// A CIP-129 identifier: `cc_hot1...`, `cc_cold1...` or `drep1...`.
///
/// The header byte holds the role in its high four bits and the credential
/// type in the low four: 2 for a key hash, 3 for a script hash.
pub fn governance_id(role: GovernanceRole, is_script: bool, hash: &[u8]) -> Option<String> {
    let (prefix, role_bits) = match role {
        GovernanceRole::CommitteeHot => ("cc_hot", 0x00),
        GovernanceRole::CommitteeCold => ("cc_cold", 0x10),
        GovernanceRole::Drep => ("drep", 0x20),
    };
    let mut bytes = Vec::with_capacity(1 + hash.len());
    bytes.push(role_bits | if is_script { 0x03 } else { 0x02 });
    bytes.extend_from_slice(hash);
    bech32(prefix, &bytes)
}

/// A CIP-129 governance action id: `gov_action1...` over the transaction id
/// followed by the action index as one byte. An index above 255 has no such
/// form.
pub fn gov_action_id(tx_hash: &[u8], index: u64) -> Option<String> {
    let index = u8::try_from(index).ok()?;
    let mut bytes = Vec::with_capacity(tx_hash.len() + 1);
    bytes.extend_from_slice(tx_hash);
    bytes.push(index);
    bech32("gov_action", &bytes)
}

/// A CIP-14 asset fingerprint: `asset1...`
pub fn asset_fingerprint(policy_id: &[u8], asset_name: &[u8]) -> Option<String> {
    bech32("asset", &asset_fingerprint_digest(policy_id, asset_name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    const NO_POINTER: Pointer = Pointer {
        slot: 0,
        tx_index: 0,
        certificate_index: 0,
    };

    #[test]
    fn well_formed_addresses_are_kept_as_written() {
        for bytes in [
            address(0x01, &[PAYMENT_KEY, STAKE_KEY]),
            address(0x30, &[SCRIPT, SCRIPT]),
            address(0x61, &[PAYMENT_KEY]),
            address(0x70, &[SCRIPT]),
            address(0x41, &[PAYMENT_KEY, "8198bd431b03"]),
            address(0x50, &[SCRIPT, "000000"]),
            // The largest pointer: 32 bits of slot and 16 bits of each index.
            address(0x41, &[PAYMENT_KEY, "8fffffff7f", "83ff7f", "83ff7f"]),
        ] {
            assert!(
                matches!(ledger_form(&bytes), Cow::Borrowed(kept) if kept == bytes),
                "{bytes:02x?}"
            );
        }
        let largest = address(0x41, &[PAYMENT_KEY, "8fffffff7f", "83ff7f", "83ff7f"]);
        assert_eq!(
            Address::new(&largest).pointer(),
            Some(Pointer {
                slot: u32::MAX,
                tx_index: u16::MAX,
                certificate_index: u16::MAX
            })
        );
    }

    #[test]
    fn a_pointer_out_of_range_is_the_pointer_of_zeros() {
        // The address of output 2 of mainnet transaction 3eeb0332d7db7437...: its
        // pointer is (222624, 45784521, 3415868733), and neither index fits 16 bits.
        let written =
            hex("41736dfcaa011821cb7d71ad7d546a750c3d6d059a13b35d56bc36d1e38dcb2095eabb49cfe8c63d");
        assert_eq!(
            Address::new(&written).text().unwrap(),
            "addr1g9ekml92qyvzrjmawxkh64r2w5xr6mg9ngfmxh2khsmdrcudevsft64mf887333adamant"
        );
        let kept = ledger_form(&written);
        assert_eq!(
            kept.as_ref(),
            hex("41736dfcaa011821cb7d71ad7d546a750c3d6d059a13b35d56bc36d1e3000000")
        );
        assert_eq!(
            Address::new(&kept).text().unwrap(),
            "addr1g9ekml92qyvzrjmawxkh64r2w5xr6mg9ngfmxh2khsmdrccqqqqqyfdge7"
        );
        assert_eq!(Address::new(&written).pointer(), Some(NO_POINTER));
        assert_eq!(Address::new(&kept).pointer(), Some(NO_POINTER));

        // One past the largest value, for each of the three numbers.
        for pointer in [
            ["9080808000", "00", "00"],
            ["00", "84808000", "00"],
            ["00", "00", "84808000"],
        ] {
            let mut parts = vec![PAYMENT_KEY];
            parts.extend(pointer);
            let written = address(0x40, &parts);
            assert_eq!(
                ledger_form(&written).as_ref(),
                address(0x40, &[PAYMENT_KEY, "000000"])
            );
        }
    }

    #[test]
    fn a_pointer_is_kept_in_its_shortest_form() {
        // (1, 2, 3), each written with padding.
        let written = address(0x40, &[PAYMENT_KEY, "808001", "8002", "03"]);
        assert_eq!(
            ledger_form(&written).as_ref(),
            address(0x40, &[PAYMENT_KEY, "010203"])
        );
        // Of a number written with more than 64 bits, the low 64 count: 2^70 + 5 is 5.
        let written = address(0x40, &[PAYMENT_KEY, "8180808080808080808005", "00", "00"]);
        assert_eq!(
            ledger_form(&written).as_ref(),
            address(0x40, &[PAYMENT_KEY, "050000"])
        );
        assert_eq!(
            Address::new(&written).pointer(),
            Some(Pointer {
                slot: 5,
                tx_index: 0,
                certificate_index: 0
            })
        );
    }

    #[test]
    fn bytes_after_an_address_are_dropped() {
        let base = address(0x01, &[PAYMENT_KEY, STAKE_KEY]);
        let enterprise = address(0x61, &[PAYMENT_KEY]);
        let pointer = address(0x41, &[PAYMENT_KEY, "8198bd431b03"]);
        for address in [base, enterprise, pointer] {
            let mut written = address.clone();
            written.extend([0xff, 0x00, 0x7f]);
            assert_eq!(ledger_form(&written).as_ref(), address);
        }
    }

    #[test]
    fn what_the_ledger_would_refuse_is_left_alone() {
        for bytes in [
            vec![],
            // A Byron address is CBOR, and is taken whole.
            hex("82d818582183581c00"),
            // A reward account is not an address of an output.
            address(0xe1, &[STAKE_KEY, "ff"]),
            // A network id other than 0 or 1.
            address(0x05, &[PAYMENT_KEY, STAKE_KEY, "ff"]),
            // Too short for its type.
            address(0x01, &[PAYMENT_KEY]),
            address(0x61, &["00"]),
            // A pointer that ends inside a number.
            address(0x41, &[PAYMENT_KEY, "8198"]),
            address(0x41, &[PAYMENT_KEY, "0000"]),
        ] {
            assert!(
                matches!(ledger_form(&bytes), Cow::Borrowed(kept) if kept == bytes),
                "{bytes:02x?}"
            );
        }
    }

    // Test vectors from CIP-19.
    const PAYMENT_KEY: &str = "9493315cd92eb5d8c4304e67b7e16ae36d61d34502694657811a2c8e";
    const STAKE_KEY: &str = "337b62cfff6403a06a3acbc34f8c46003c69fe79a3628cefa9c47251";
    const SCRIPT: &str = "c37b1b5dc0669f1d3c61a6fddb2e8fde96be87b881c60bce8e8d542f";

    fn address(header: u8, parts: &[&str]) -> Vec<u8> {
        let mut bytes = vec![header];
        for part in parts {
            bytes.extend(hex(part));
        }
        bytes
    }

    #[test]
    fn cip19_base_addresses() {
        let bytes = address(0x01, &[PAYMENT_KEY, STAKE_KEY]);
        let addr = Address::new(&bytes);
        assert_eq!(addr.kind(), AddressKind::Base);
        assert_eq!(addr.network_id(), Some(1));
        assert_eq!(
            addr.text().unwrap(),
            "addr1qx2fxv2umyhttkxyxp8x0dlpdt3k6cwng5pxj3jhsydzer3n0d3vllmyqwsx5wktcd8cc3sq835lu7drv2xwl2wywfgse35a3x"
        );
        assert_eq!(
            addr.stake_address().unwrap(),
            "stake1uyehkck0lajq8gr28t9uxnuvgcqrc6070x3k9r8048z8y5gh6ffgw"
        );
        let payment = addr.payment_credential().unwrap();
        assert!(!payment.is_script);
        assert_eq!(payment.hash, hex(PAYMENT_KEY));
        let stake = addr.stake_credential().unwrap();
        assert!(!stake.is_script);
        assert_eq!(stake.hash, hex(STAKE_KEY));

        // Type 1: script payment credential, key stake credential.
        let bytes = address(0x11, &[SCRIPT, STAKE_KEY]);
        let addr = Address::new(&bytes);
        assert_eq!(
            addr.text().unwrap(),
            "addr1z8phkx6acpnf78fuvxn0mkew3l0fd058hzquvz7w36x4gten0d3vllmyqwsx5wktcd8cc3sq835lu7drv2xwl2wywfgs9yc0hh"
        );
        assert!(addr.payment_credential().unwrap().is_script);
        assert!(!addr.stake_credential().unwrap().is_script);

        // Type 2: key payment credential, script stake credential.
        let bytes = address(0x21, &[PAYMENT_KEY, SCRIPT]);
        let addr = Address::new(&bytes);
        assert_eq!(
            addr.text().unwrap(),
            "addr1yx2fxv2umyhttkxyxp8x0dlpdt3k6cwng5pxj3jhsydzerkr0vd4msrxnuwnccdxlhdjar77j6lg0wypcc9uar5d2shs2z78ve"
        );
        assert!(!addr.payment_credential().unwrap().is_script);
        assert!(addr.stake_credential().unwrap().is_script);
        assert_eq!(
            addr.stake_address().unwrap(),
            "stake178phkx6acpnf78fuvxn0mkew3l0fd058hzquvz7w36x4gtcccycj5"
        );
    }

    #[test]
    fn cip19_enterprise_pointer_and_reward_addresses() {
        let bytes = address(0x61, &[PAYMENT_KEY]);
        let addr = Address::new(&bytes);
        assert_eq!(addr.kind(), AddressKind::Enterprise);
        assert_eq!(
            addr.text().unwrap(),
            "addr1vx2fxv2umyhttkxyxp8x0dlpdt3k6cwng5pxj3jhsydzers66hrl8"
        );
        assert!(addr.stake_credential().is_none());
        assert!(addr.stake_address().is_none());

        // Pointer (2498243, 27, 3).
        let bytes = address(0x41, &[PAYMENT_KEY, "8198bd431b03"]);
        let addr = Address::new(&bytes);
        assert_eq!(addr.kind(), AddressKind::Pointer);
        assert_eq!(
            addr.text().unwrap(),
            "addr1gx2fxv2umyhttkxyxp8x0dlpdt3k6cwng5pxj3jhsydzer5pnz75xxcrzqf96k"
        );
        assert!(addr.stake_credential().is_none());
        assert_eq!(
            addr.pointer(),
            Some(Pointer {
                slot: 2_498_243,
                tx_index: 27,
                certificate_index: 3
            })
        );

        let bytes = address(0xe1, &[STAKE_KEY]);
        let addr = Address::new(&bytes);
        assert_eq!(addr.kind(), AddressKind::Reward);
        assert_eq!(
            addr.text().unwrap(),
            "stake1uyehkck0lajq8gr28t9uxnuvgcqrc6070x3k9r8048z8y5gh6ffgw"
        );
        assert!(addr.payment_credential().is_none());
    }

    #[test]
    fn cip19_testnet_addresses() {
        let bytes = address(0x00, &[PAYMENT_KEY, STAKE_KEY]);
        let addr = Address::new(&bytes);
        assert_eq!(addr.network_id(), Some(0));
        assert_eq!(
            addr.text().unwrap(),
            "addr_test1qz2fxv2umyhttkxyxp8x0dlpdt3k6cwng5pxj3jhsydzer3n0d3vllmyqwsx5wktcd8cc3sq835lu7drv2xwl2wywfgs68faae"
        );
        assert_eq!(
            addr.stake_address().unwrap(),
            "stake_test1uqehkck0lajq8gr28t9uxnuvgcqrc6070x3k9r8048z8y5gssrtvn"
        );
    }

    #[test]
    fn byron_address_is_base58_of_its_bytes() {
        // The Byron mainnet address used as an example in CIP-19.
        let text = "Ae2tdPwUPEZFRbyhz3cpfC2CumGzNkFBN2L42rcUc2yjQpEkxDbkPodpMAi";
        let bytes = bs58::decode(text).into_vec().unwrap();
        let addr = Address::new(&bytes);
        assert_eq!(addr.kind(), AddressKind::Byron);
        assert_eq!(addr.text().unwrap(), text);
        assert!(addr.network_id().is_none());
        assert!(addr.payment_credential().is_none());
    }

    #[test]
    fn short_or_unknown_addresses_have_no_derived_parts() {
        assert_eq!(Address::new(&[]).kind(), AddressKind::Unknown);
        assert!(Address::new(&[]).text().is_none());
        let truncated = [0x01, 0xaa, 0xbb];
        assert!(Address::new(&truncated).payment_credential().is_none());
        assert!(Address::new(&truncated).stake_address().is_none());
        assert_eq!(Address::new(&[0x91]).kind(), AddressKind::Unknown);
    }

    #[test]
    fn cip14_asset_fingerprints() {
        let policy = hex("7eae28af2208be856f7a119668ae52a49b73725e326dc16579dcc373");
        assert_eq!(
            asset_fingerprint(&policy, b"").unwrap(),
            "asset1rjklcrnsdzqp65wjgrg55sy9723kw09mlgvlc3"
        );
        assert_eq!(
            asset_fingerprint(&policy, b"PATATE").unwrap(),
            "asset13n25uv0yaf5kus35fm2k86cqy60z58d9xmde92"
        );
    }

    #[test]
    fn cip129_identifiers() {
        let hash = hex("00000000000000000000000000000000000000000000000000000000");
        assert!(
            governance_id(GovernanceRole::Drep, false, &hash)
                .unwrap()
                .starts_with("drep1")
        );
        assert!(
            governance_id(GovernanceRole::CommitteeHot, true, &hash)
                .unwrap()
                .starts_with("cc_hot1")
        );
        assert!(
            governance_id(GovernanceRole::CommitteeCold, false, &hash)
                .unwrap()
                .starts_with("cc_cold1")
        );
        // The example from CIP-129.
        let tx_hash = hex("0000000000000000000000000000000000000000000000000000000000000000");
        assert_eq!(
            gov_action_id(&tx_hash, 17).unwrap(),
            "gov_action1qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqpzklpgpf"
        );
        assert!(gov_action_id(&tx_hash, 256).is_none());
    }
}
