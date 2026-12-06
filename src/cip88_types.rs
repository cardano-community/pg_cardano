use crate::helpers::*;
use ciborium::value::Value as CborValue;
use serde::de::IgnoredAny;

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
    fn parse([scope, features, method, nonce, calidus_key]: [&[u8]; 5]) -> Option<Self> {
        let scope = ciborium::from_reader(scope).ok()?;
        let [scope_type, pool_id] = array(&scope)?
        else {
            return None;
        };

        if uint(scope_type)? != 1 {
            return None;
        }

        let method = ciborium::from_reader(method).ok()?;
        let [validation_method] = array(&method)?
        else {
            return None;
        };

        let validation_method = match uint(validation_method)? {
            0 => ValidationMethod::Ed25519,
            2 => ValidationMethod::Cose,
            _ => return None,
        };

        let features = ciborium::from_reader(features).ok()?;
        let feature_set = array(&features)?
            .iter()
            .map(uint)
            .collect::<Option<Vec<u64>>>()?;

        // Require an unsigned integer on the wire, including for values above i64::MAX.
        if !matches!(nonce.first(), Some(0x00..=0x1b)) {
            return None;
        }

        Some(Self {
            pool_id: bytes(pool_id)?,
            feature_set,
            validation_method,
            nonce: ciborium::from_reader(nonce).ok()?,
            calidus_key: bytes(&ciborium::from_reader(calidus_key).ok()?)?,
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
    fn parse(version: &[u8], payload: &[u8], witnesses: &[u8]) -> Option<Self> {
        let version = uint(&ciborium::from_reader(version).ok()?)?;

        if version != 2 {
            return None;
        }

        let fields = cbor_fields(payload, [1, 2, 3, 4, 7], MapKeys::Integer)?;
        let payload = RegistrationPayload::parse(fields)?;

        let witnesses = ciborium::from_reader(witnesses).ok()?;
        let witnesses = array(&witnesses)?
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
        let [registration] = cbor_fields(cbor, [METADATA_LABEL as u64], MapKeys::Any)?;
        let [version, payload, witnesses] = cbor_fields(registration, [0, 1, 2], MapKeys::Integer)?;
        let registration = Cip88Registration::parse(version, payload, witnesses)?;
        Some((Self { registration }, payload))
    }
}

enum MapKeys {
    Any,
    Integer,
}

fn cbor_fields<const N: usize>(
    mut input: &[u8],
    labels: [u64; N],
    key_type: MapKeys,
) -> Option<[&[u8]; N]> {
    if *input.first()? >> 5 != 5 {
        return None;
    }
    let count = cbor_container_argument(&mut input)?;
    if count.is_none() {
        input = input.strip_suffix(&[0xff])?;
    }
    let mut keys = Vec::new();
    let mut fields = [&[][..]; N];
    while !input.is_empty() {
        if matches!(key_type, MapKeys::Integer) && !matches!(input[0], 0x00..=0x1b | 0x20..=0x3b) {
            return None;
        }
        let label = cbor_map_key(&mut input, &mut keys)?;
        let start = input;
        skip_cbor_item(&mut input)?;
        if let Some(index) = labels.iter().position(|&wanted| Some(wanted) == label) {
            fields[index] = &start[..start.len() - input.len()];
        }
    }
    (count.is_none_or(|count| count == keys.len() as u64)
        && fields.iter().all(|field| !field.is_empty()))
    .then_some(fields)
}

fn cbor_map_key(input: &mut &[u8], keys: &mut Vec<CborValue>) -> Option<Option<u64>> {
    let unsigned = matches!(input.first(), Some(0x00..=0x1b));
    let key: CborValue = ciborium::from_reader(&mut *input).ok()?;
    if keys.contains(&key) || !validate_unique_keys(&key) {
        return None;
    }
    // Text and other unknown keys cannot take the place of numeric labels.
    let label = if unsigned { uint(&key) } else { None };
    keys.push(key);
    Some(label)
}

fn cbor_container_argument(input: &mut &[u8]) -> Option<Option<u64>> {
    let (&header, rest) = input.split_first()?;
    *input = rest;
    match header & 0x1f {
        value @ 0..=23 => Some(Some(u64::from(value))),
        width @ 24..=27 => {
            let (argument, rest) = rest.split_at_checked(1 << (width - 24))?;
            *input = rest;
            Some(Some(
                argument.iter().fold(0, |value, &byte| (value << 8) | u64::from(byte)),
            ))
        }
        31 => Some(None),
        _ => None,
    }
}

fn skip_cbor_item(input: &mut &[u8]) -> Option<()> {
    struct Container {
        remaining: Option<u64>,
        keys: Option<Vec<CborValue>>,
    }

    // Walk values on a heap stack so unknown fields can be deeply nested.
    let mut containers = vec![Container {
        remaining: Some(1),
        keys: None,
    }];
    let mut scratch = [0; 4096];
    while let Some(container) = containers.last_mut() {
        match &mut container.remaining {
            Some(0) => {
                containers.pop();
                continue;
            }
            Some(count) => *count -= 1,
            None => {
                if let Some(rest) = input.strip_prefix(&[0xff]) {
                    *input = rest;
                    containers.pop();
                    continue;
                }
            }
        }

        if let Some(keys) = &mut container.keys {
            cbor_map_key(input, keys)?;
        }

        match *input.first()? >> 5 {
            major @ (4 | 5) => containers.push(Container {
                remaining: cbor_container_argument(input)?,
                keys: (major == 5).then(Vec::new),
            }),
            6 => {
                cbor_container_argument(input)??;
                containers.push(Container {
                    remaining: Some(1),
                    keys: None,
                });
            }
            _ => {
                ciborium::de::from_reader_with_buffer::<IgnoredAny, _>(&mut *input, &mut scratch)
                    .ok()?;
            }
        }
    }
    Some(())
}
