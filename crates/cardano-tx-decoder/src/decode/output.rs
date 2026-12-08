//! Transaction outputs and the values they carry.

use super::{plutus, script, unique_map_of};
use crate::cbor::{Kind, Reader};
use crate::error::{DecodeError, Result, Within};
use crate::model::{Bytes, Datum, Output, PolicyAssets};

/// Reads an output in either form: the array of Shelley to Alonzo, or the map
/// introduced in Babbage. Both stay valid in later eras.
pub(super) fn decode<'a>(r: &mut Reader<'a>) -> Result<Output<'a>> {
    match r.peek_kind()? {
        Kind::Array => array_form(r),
        Kind::Map => map_form(r),
        kind => Err(r.error(format!(
            "expected a transaction output, found {}",
            kind.name()
        ))),
    }
}

/// `[address, value, ? datum_hash]`
fn array_form<'a>(r: &mut Reader<'a>) -> Result<Output<'a>> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "address")?;
    let address = r.bytes().within("address")?;
    r.expect_next(&mut seq, "value")?;
    let (coin, assets) = value(r).within("value")?;
    let datum = if r.has_next(&mut seq)? {
        Some(Datum::Hash(r.bytes().within("datum hash")?))
    } else {
        None
    };
    r.expect_end(&mut seq)?;
    Ok(Output {
        address,
        coin,
        assets,
        datum,
        script_ref: None,
    })
}

/// `{0: address, 1: value, ? 2: datum_option, ? 3: script_ref}`
fn map_form<'a>(r: &mut Reader<'a>) -> Result<Output<'a>> {
    let mut address = None;
    let mut amount = None;
    let mut datum = None;
    let mut script_ref = None;

    let mut seq = r.map()?;
    while r.has_next(&mut seq)? {
        let position = r.position();
        let key = r.uint()?;
        let duplicate = match key {
            0 => address.replace(r.bytes().within("address")?).is_some(),
            1 => amount.replace(value(r).within("value")?).is_some(),
            2 => datum.replace(datum_option(r).within("datum")?).is_some(),
            3 => script_ref
                .replace(script::reference(r).within("reference script")?)
                .is_some(),
            other => {
                return Err(DecodeError::new(
                    position,
                    format!("unknown output field {other}"),
                ));
            }
        };
        if duplicate {
            return Err(DecodeError::new(
                position,
                format!("duplicate output field {key}"),
            ));
        }
    }

    let address = address.ok_or_else(|| r.error("output has no address"))?;
    let (coin, assets) = amount.ok_or_else(|| r.error("output has no value"))?;
    Ok(Output {
        address,
        coin,
        assets,
        datum,
        script_ref,
    })
}

/// `[0, hash32]` or `[1, #6.24(bytes .cbor plutus_data)]`
fn datum_option<'a>(r: &mut Reader<'a>) -> Result<Datum<'a>> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "datum type")?;
    let position = r.position();
    let kind = r.uint()?;
    r.expect_next(&mut seq, "datum")?;
    let datum = match kind {
        0 => Datum::Hash(r.bytes()?),
        1 => Datum::Inline(plutus::embedded_datum(r)?),
        other => {
            return Err(DecodeError::new(
                position,
                format!("unknown datum type {other}"),
            ));
        }
    };
    r.expect_end(&mut seq)?;
    Ok(datum)
}

/// `coin` or `[coin, multiasset]`
fn value<'a>(r: &mut Reader<'a>) -> Result<(u64, Vec<PolicyAssets<'a, u64>>)> {
    if r.peek_kind()? == Kind::Unsigned {
        return Ok((r.uint()?, Vec::new()));
    }
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "coin")?;
    let coin = r.uint()?;
    r.expect_next(&mut seq, "assets")?;
    let assets = multiasset(r, Reader::uint)?;
    r.expect_end(&mut seq)?;
    Ok((coin, assets))
}

/// `{* policy_id => {* asset_name => quantity}}`, in encoded order.
pub(super) fn multiasset<'a, Q>(
    r: &mut Reader<'a>,
    quantity: fn(&mut Reader<'a>) -> Result<Q>,
) -> Result<Vec<PolicyAssets<'a, Q>>> {
    unique_map_of(r, |r| {
        let policy_id = r.bytes().within("policy id")?;
        let assets = unique_map_of(r, |r| {
            let name: Bytes<'a> = r.bytes().within("asset name")?;
            let amount = quantity(r).within("asset quantity")?;
            Ok((name, amount))
        })?;
        Ok(PolicyAssets { policy_id, assets })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PlutusData, Script};
    use crate::testing::*;

    fn with_output(value: Cbor, check: impl FnOnce(&Output<'_>)) {
        let bytes = value.encode();
        let mut r = Reader::new(&bytes);
        let output = decode(&mut r).unwrap_or_else(|e| panic!("{value:?}: {e}"));
        assert!(r.is_at_end(), "{value:?}");
        check(&output);
    }

    fn error_of(value: Cbor) -> String {
        let bytes = value.encode();
        decode(&mut Reader::new(&bytes))
            .unwrap_err()
            .message()
            .to_string()
    }

    /// `{policy 0xaa: {"A": 5, "": 7}, policy 0xbb: {"B": 1}}`
    fn assets() -> Cbor {
        map(vec![
            (
                hash(0xaa, 28),
                map(vec![(bytes(b"A"), uint(5)), (bytes(b""), uint(7))]),
            ),
            (hash(0xbb, 28), map(vec![(bytes(b"B"), uint(1))])),
        ])
    }

    #[test]
    fn array_form() {
        // Shelley: address and coin.
        with_output(array(vec![hash(0x61, 29), uint(1_000_000)]), |o| {
            assert_eq!(o.address.as_ref(), [0x61; 29]);
            assert_eq!(o.coin, 1_000_000);
            assert!(o.assets.is_empty() && o.datum.is_none() && o.script_ref.is_none());
        });
        // Mary: coin and assets, in the order written.
        with_output(
            array(vec![hash(0x61, 29), array(vec![uint(2), assets()])]),
            |o| {
                assert_eq!(o.coin, 2);
                assert_eq!(o.assets.len(), 2);
                assert_eq!(o.assets[0].policy_id.as_ref(), [0xaa; 28]);
                assert_eq!(o.assets[0].assets[0].0.as_ref(), b"A");
                assert_eq!(o.assets[0].assets[0].1, 5);
                assert_eq!(o.assets[0].assets[1].0.as_ref(), b"");
                assert_eq!(o.assets[1].assets[0].1, 1);
            },
        );
        // Alonzo: a datum hash in third place.
        with_output(array(vec![hash(0x71, 29), uint(3), hash(0xdd, 32)]), |o| {
            assert!(matches!(&o.datum, Some(Datum::Hash(h)) if h.as_ref() == [0xdd; 32]))
        });
        // An indefinite-length array, with and without the optional element.
        with_output(Cbor::IndefiniteArray(vec![hash(0x61, 29), uint(4)]), |o| {
            assert!(o.coin == 4 && o.datum.is_none())
        });
        with_output(
            Cbor::IndefiniteArray(vec![hash(0x61, 29), uint(4), hash(0xdd, 32)]),
            |o| assert!(o.datum.is_some()),
        );
    }

    #[test]
    fn a_repeated_policy_or_asset_takes_the_value_written_last() {
        let value = map(vec![
            (hash(0xaa, 28), map(vec![(bytes(b"A"), uint(5))])),
            (hash(0xbb, 28), map(vec![(bytes(b"B"), uint(1))])),
            (
                hash(0xaa, 28),
                map(vec![(bytes(b"C"), uint(7)), (bytes(b"C"), uint(9))]),
            ),
        ]);
        with_output(
            array(vec![hash(0x61, 29), array(vec![uint(2), value])]),
            |o| {
                assert_eq!(o.assets.len(), 2);
                assert_eq!(o.assets[0].policy_id.as_ref(), [0xbb; 28]);
                assert_eq!(o.assets[1].policy_id.as_ref(), [0xaa; 28]);
                assert_eq!(o.assets[1].assets.len(), 1);
                assert_eq!(o.assets[1].assets[0].0.as_ref(), b"C");
                assert_eq!(o.assets[1].assets[0].1, 9);
            },
        );
    }

    #[test]
    fn map_form() {
        with_output(
            map(vec![(uint(0), hash(0x61, 29)), (uint(1), uint(9))]),
            |o| assert!(o.coin == 9 && o.datum.is_none() && o.script_ref.is_none()),
        );
        // Fields in any order, a datum hash, and a multi-asset value.
        with_output(
            Cbor::IndefiniteMap(vec![
                (uint(2), array(vec![uint(0), hash(0xdd, 32)])),
                (uint(1), array(vec![uint(9), assets()])),
                (uint(0), hash(0x61, 29)),
            ]),
            |o| {
                assert!(matches!(&o.datum, Some(Datum::Hash(h)) if h.as_ref() == [0xdd; 32]));
                assert_eq!(o.assets.len(), 2);
            },
        );
    }

    #[test]
    fn inline_datum_keeps_its_bytes() {
        let datum = tag(121, array(vec![uint(1), bytes(b"x")]));
        let expected_raw = datum.encode();
        with_output(
            map(vec![
                (uint(0), hash(0x61, 29)),
                (uint(1), uint(9)),
                (uint(2), array(vec![uint(1), embedded_cbor(datum)])),
            ]),
            |o| match &o.datum {
                Some(Datum::Inline(datum)) => {
                    assert_eq!(datum.raw, expected_raw);
                    assert_eq!(
                        datum.data,
                        PlutusData::Constr {
                            alternative: 0,
                            fields: vec![PlutusData::Int(1), PlutusData::Bytes(b"x".to_vec())],
                        }
                    );
                }
                other => panic!("{other:?}"),
            },
        );
    }

    #[test]
    fn reference_scripts_of_every_language() {
        let output = |script: Cbor| {
            map(vec![
                (uint(0), hash(0x61, 29)),
                (uint(1), uint(9)),
                (uint(3), embedded_cbor(script)),
            ])
        };
        let native = array(vec![uint(0), hash(0xaa, 28)]);
        let native_raw = native.encode();
        with_output(output(array(vec![uint(0), native])), |o| {
            assert!(
                matches!(&o.script_ref, Some(Script::Native { raw, .. }) if *raw == native_raw)
            );
        });
        for version in 1..=4u8 {
            with_output(
                output(array(vec![uint(u64::from(version)), bytes(&[0x4e, 0x4d])])),
                |o| {
                    assert!(
                        matches!(&o.script_ref, Some(Script::Plutus { version: v, bytes })
                        if *v == version && bytes == &[0x4e, 0x4d])
                    );
                },
            );
        }
        assert_eq!(
            error_of(output(array(vec![uint(5), bytes(&[1])]))),
            "unknown script language 5"
        );
    }

    #[test]
    fn malformed_outputs_are_refused() {
        assert_eq!(
            error_of(uint(1)),
            "expected a transaction output, found unsigned integer"
        );
        assert_eq!(error_of(array(vec![hash(0x61, 29)])), "missing value");
        assert_eq!(
            error_of(array(vec![
                hash(0x61, 29),
                uint(1),
                hash(0xdd, 32),
                uint(0)
            ])),
            "unexpected extra element"
        );
        assert_eq!(
            error_of(map(vec![(uint(1), uint(9))])),
            "output has no address"
        );
        assert_eq!(
            error_of(map(vec![(uint(0), hash(0x61, 29))])),
            "output has no value"
        );
        assert_eq!(
            error_of(map(vec![
                (uint(0), hash(0x61, 29)),
                (uint(1), uint(9)),
                (uint(1), uint(9)),
            ])),
            "duplicate output field 1"
        );
        assert_eq!(
            error_of(map(vec![
                (uint(0), hash(0x61, 29)),
                (uint(1), uint(9)),
                (uint(4), uint(0))
            ])),
            "unknown output field 4"
        );
        assert_eq!(
            error_of(map(vec![
                (uint(0), hash(0x61, 29)),
                (uint(1), uint(9)),
                (uint(2), array(vec![uint(2), hash(0xdd, 32)])),
            ])),
            "unknown datum type 2"
        );
    }

    #[test]
    fn mint_quantities_can_be_negative() {
        let value = map(vec![(
            hash(0xaa, 28),
            map(vec![(bytes(b"A"), int(-5)), (bytes(b"B"), uint(6))]),
        )]);
        let bytes = value.encode();
        let mint = multiasset(&mut Reader::new(&bytes), Reader::int).unwrap();
        assert_eq!(mint[0].assets[0].1, -5);
        assert_eq!(mint[0].assets[1].1, 6);
    }
}
