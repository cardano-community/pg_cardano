use crate::helpers::*;
use ciborium::value::Value as CborValue;
use serde::{de::Error, Deserialize, Deserializer};

pub const METADATA_LABEL: i64 = 867;

pub type PoolId = [u8; 28];
pub type PublicKey = [u8; 32];
pub type Signature = [u8; 64];

#[derive(Debug, Clone)]
pub struct Cip88Metadata {
    pub registration: Cip88Registration,
}

#[derive(Debug, Clone)]
pub struct CoseProtectedHeader {
    pub algorithm: i64,
    pub address: PoolId,
    pub raw: [u8; 41],
}

#[derive(Debug, Clone)]
pub struct Cip88Registration {
    pub version: u64,
    pub payload: RegistrationPayload,
    pub witnesses: Vec<RegistrationWitness>,
}

#[derive(Debug, Clone)]
pub struct RegistrationPayload {
    pub pool_id: PoolId,
    pub feature_set: Vec<u64>,
    pub validation_method: ValidationMethod,
    pub nonce: u64,
    pub calidus_key: PublicKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationMethod {
    Ed25519,
    Cose,
}

#[derive(Debug, Clone)]
pub enum RegistrationWitness {
    Cose(CoseWitness),
    Ed25519(Ed25519Witness),
}

#[derive(Debug, Clone)]
pub struct CoseWitness {
    pub key: CoseKey,
    pub signature: CoseSign1,
}

#[derive(Debug, Clone)]
pub struct Ed25519Witness {
    pub witness_type: u64,
    pub public_key: PublicKey,
    pub signature: Signature,
}

#[derive(Debug, Clone)]
pub struct CoseKey {
    pub key_type: u64,
    pub algorithm: i64,
    pub curve: u64,
    pub public_key: PublicKey,
}

#[derive(Debug, Clone)]
pub struct CoseSign1 {
    pub protected_header: CoseProtectedHeader,
    pub hashed: bool,
    pub payload: Vec<u8>,
    pub signature: Signature,
}

impl RegistrationPayload {
    fn parse(value: &CborValue) -> Option<Self> {
        let [scope_type, pool_id] = array(field(value, 1)?)?
        else {
            return None;
        };

        if uint(scope_type)? != 1 {
            return None;
        }

        let [validation_method] = array(field(value, 3)?)?
        else {
            return None;
        };

        let validation_method = match uint(validation_method)? {
            0 => ValidationMethod::Ed25519,
            2 => ValidationMethod::Cose,
            _ => return None,
        };

        let feature_set = array(field(value, 2)?)?
            .iter()
            .map(uint)
            .collect::<Option<Vec<u64>>>()?;

        Some(Self {
            pool_id: bytes(pool_id)?,
            feature_set,
            validation_method,
            nonce: uint(field(value, 4)?)?,
            calidus_key: bytes(field(value, 7)?)?,
        })
    }

    pub fn is_revocation(&self) -> bool {
        self.calidus_key == [0; 32]
    }
}

impl CoseKey {
    fn parse(value: &CborValue) -> Option<Self> {
        if value.as_map()?.len() != 4 {
            return None;
        }

        let key_type = uint(field(value, 1)?)?;
        let algorithm = int(field(value, 3)?)?;
        let curve = uint(field(value, -1)?)?;

        if key_type != 1 || algorithm != -8 || curve != 6 {
            return None;
        }

        Some(Self {
            key_type,
            algorithm,
            curve,
            public_key: bytes(field(value, -2)?)?,
        })
    }
}

impl CoseSign1 {
    fn parse(value: &CborValue) -> Option<Self> {
        let [header, hashed, payload, signature] = array(value)?
        else {
            return None;
        };

        let hashed = match uint(hashed)? {
            0 => false,
            1 => true,
            _ => return None,
        };

        let payload = payload.as_bytes()?;

        let expected_length = if hashed { 28 } else { 32 };

        if payload.len() != expected_length {
            return None;
        }

        Some(Self {
            protected_header: CoseProtectedHeader::parse(header)?,
            hashed,
            payload: payload.clone(),
            signature: bytes(signature)?,
        })
    }
}

impl RegistrationWitness {
    fn parse(
        value: &CborValue,
        method: ValidationMethod,
    ) -> Option<Self> {
        match method {
            ValidationMethod::Cose => {
                let expected_len = if field(value, 0).is_some() {
                    3
                } else {
                    2
                };

                if value.as_map()?.len() != expected_len {
                    return None;
                }

                if let Some(witness_type) = field(value, 0) {
                    if uint(witness_type)? != 0 {
                        return None;
                    }
                }

                Some(Self::Cose(CoseWitness {
                    key: CoseKey::parse(field(value, 1)?)?,
                    signature: CoseSign1::parse(field(value, 2)?)?,
                }))
            }

            ValidationMethod::Ed25519 => {
                Some(Self::Ed25519(Ed25519Witness {
                    witness_type: uint(field(value, 0)?)?,
                    public_key: bytes(field(value, 1)?)?,
                    signature: bytes(field(value, 2)?)?,
                }))
            }
        }
    }
}

impl Cip88Registration {
    fn parse(value: &CborValue) -> Option<Self> {
        let version = uint(field(value, 0)?)?;

        if version != 2 {
            return None;
        }

        let payload = RegistrationPayload::parse(
            field(value, 1)?
        )?;

        let witnesses = array(field(value, 2)?)?
            .iter()
            .map(|witness| {
                RegistrationWitness::parse(
                    witness,
                    payload.validation_method,
                )
            })
            .collect::<Option<Vec<_>>>()?;

        if witnesses.is_empty() {
            return None;
        }

        Some(Self {
            version,
            payload,
            witnesses,
        })
    }
}

impl CoseProtectedHeader {
    fn parse(value: &CborValue) -> Option<Self> {
        let raw = bytes::<41>(value)?;
        let mut input = raw.as_slice();

        let header: CborValue =
            ciborium::from_reader(&mut input).ok()?;

        if !input.is_empty() || !validate_unique_keys(&header) {
            return None;
        }

        let algorithm = int(field(&header, 1)?)?;

        if algorithm != -8 {
            return None;
        }

        let address = header.as_map()?
            .iter()
            .find(|(key, _)| key.as_text() == Some("address"))
            .and_then(|(_, value)| bytes::<28>(value))?;

        Some(Self {
            algorithm,
            address,
            raw,
        })
    }
}

impl Cip88Metadata {
    pub(crate) fn from_cbor(cbor: &[u8]) -> Option<(Self, &[u8])> {
        let mut input = cbor;
        let metadata = ciborium::from_reader(&mut input).ok()?;
        if !input.is_empty() {
            return None;
        }

        // Follow the metadata label and payload field without re-encoding their values.
        let mut section = cbor;
        let mut payload = None;
        for label in [METADATA_LABEL as u64, 1, 4] {
            let (&header, rest) = section.split_first()?;
            let mut entries = match header {
                0xa0..=0xb7 => rest,
                0xb8..=0xbb => rest.get((1 << (header - 0xb8))..)?,
                0xbf => rest.strip_suffix(&[0xff])?,
                _ => return None,
            };

            let mut found = None;
            while !entries.is_empty() {
                if !matches!(entries.first(), Some(0x00..=0x1b)) {
                    return None;
                }
                let key = ciborium::from_reader::<u64, _>(&mut entries).ok()?;
                let start = entries;
                ciborium::from_reader::<serde::de::IgnoredAny, _>(&mut entries).ok()?;
                if key == label {
                    found = Some(&start[..start.len() - entries.len()]);
                }
            }

            section = found?;
            if label == 1 {
                payload = Some(section);
            }
        }
        // The last field we found is the nonce. It must be a CBOR unsigned integer.
        if !matches!(section.first(), Some(0x00..=0x1b)) {
            return None;
        }

        Some((metadata, payload?))
    }
}

impl<'de> Deserialize<'de> for Cip88Metadata {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = CborValue::deserialize(deserializer)?;

        if !validate_unique_keys(&raw) {
            return Err(D::Error::custom("Duplicate CBOR map keys"));
        }

        let registration = field(&raw, METADATA_LABEL)
            .and_then(Cip88Registration::parse)
            .ok_or_else(|| {
                D::Error::custom("Invalid CIP-88 registration")
            })?;

        Ok(Self { registration })
    }
}
