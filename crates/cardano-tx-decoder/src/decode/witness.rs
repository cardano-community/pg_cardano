//! Transaction witness sets.

use super::{Keep, drop_repeats, params, plutus, script, set_of, unique_map_of, unique_set_of};
use crate::cbor::{Kind, Reader};
use crate::error::{DecodeError, Result, Within};
use crate::model::{BootstrapWitness, Redeemer, VkeyWitness, WitnessSet};

/// Reads a witness set map. As in a body, a repeated field is an error and an
/// unknown field is kept as raw CBOR.
pub(super) fn decode<'a>(r: &mut Reader<'a>) -> Result<WitnessSet<'a>> {
    let start = r.position();
    let mut witnesses = WitnessSet::default();
    let mut seen: Vec<u64> = Vec::new();

    let mut seq = r.map()?;
    while r.has_next(&mut seq)? {
        let position = r.position();
        let key = r.uint()?;
        if seen.contains(&key) {
            return Err(DecodeError::new(
                position,
                format!("duplicate witness set field {key}"),
            ));
        }
        seen.push(key);

        match key {
            0 => {
                witnesses.vkey_witnesses =
                    unique_set_of(r, vkey_witness).within("key witnesses")?;
            }
            1 => witnesses
                .scripts
                .extend(set_of(r, script::native).within("native scripts")?),
            2 => {
                witnesses.bootstrap_witnesses =
                    unique_set_of(r, bootstrap_witness).within("bootstrap witnesses")?;
            }
            3 | 6 | 7 | 8 => {
                let version = match key {
                    3 => 1,
                    6 => 2,
                    7 => 3,
                    _ => 4,
                };
                witnesses
                    .scripts
                    .extend(set_of(r, |r| script::plutus(r, version)).within("Plutus scripts")?);
            }
            4 => witnesses.datums = unique_set_of(r, plutus::datum).within("datums")?,
            5 => witnesses.redeemers = redeemers(r).within("redeemers")?,
            _ => witnesses.unknown_fields.push((key, r.raw_item()?)),
        }
    }

    // The ledger keeps the scripts of all languages in one map by script hash.
    drop_repeats(&mut witnesses.scripts, Keep::First);
    witnesses.raw = r.span_from(start);
    Ok(witnesses)
}

/// `[vkey, signature]`
fn vkey_witness<'a>(r: &mut Reader<'a>) -> Result<VkeyWitness<'a>> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "verification key")?;
    let vkey = r.bytes()?;
    r.expect_next(&mut seq, "signature")?;
    let signature = r.bytes()?;
    r.expect_end(&mut seq)?;
    Ok(VkeyWitness { vkey, signature })
}

/// `[public_key, signature, chain_code, attributes]`
fn bootstrap_witness<'a>(r: &mut Reader<'a>) -> Result<BootstrapWitness<'a>> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "public key")?;
    let public_key = r.bytes()?;
    r.expect_next(&mut seq, "signature")?;
    let signature = r.bytes()?;
    r.expect_next(&mut seq, "chain code")?;
    let chain_code = r.bytes()?;
    r.expect_next(&mut seq, "attributes")?;
    let attributes = r.bytes()?;
    r.expect_end(&mut seq)?;
    Ok(BootstrapWitness {
        public_key,
        signature,
        chain_code,
        attributes,
    })
}

/// Redeemers in either form: the array of `[tag, index, data, ex_units]` used
/// from Alonzo, or the map `{[tag, index] => [data, ex_units]}` that Conway
/// added and Dijkstra requires.
/// Redeemers, as a map from Conway and as an array before. The ledger keeps
/// them by purpose and index, so of several written for the same one the last
/// is the one that counts.
fn redeemers(r: &mut Reader<'_>) -> Result<Vec<Redeemer>> {
    if r.peek_kind()? == Kind::Map {
        return unique_map_of(r, |r| {
            let mut key = r.array().within("redeemer key")?;
            r.expect_next(&mut key, "redeemer tag")?;
            let tag = r.uint()?;
            r.expect_next(&mut key, "redeemer index")?;
            let index = r.uint()?;
            r.expect_end(&mut key)?;

            let mut value = r.array().within("redeemer value")?;
            r.expect_next(&mut value, "redeemer data")?;
            let data = plutus::datum(r).within("redeemer data")?;
            r.expect_next(&mut value, "execution units")?;
            let ex_units = params::ex_units(r).within("execution units")?;
            r.expect_end(&mut value)?;
            Ok(Redeemer {
                tag,
                index,
                data,
                ex_units,
            })
        });
    }
    let mut redeemers = set_of(r, |r| {
        let mut seq = r.array()?;
        r.expect_next(&mut seq, "redeemer tag")?;
        let tag = r.uint()?;
        r.expect_next(&mut seq, "redeemer index")?;
        let index = r.uint()?;
        r.expect_next(&mut seq, "redeemer data")?;
        let data = plutus::datum(r).within("redeemer data")?;
        r.expect_next(&mut seq, "execution units")?;
        let ex_units = params::ex_units(r).within("execution units")?;
        r.expect_end(&mut seq)?;
        Ok(Redeemer {
            tag,
            index,
            data,
            ex_units,
        })
    })?;
    drop_repeats(&mut redeemers, Keep::Last);
    Ok(redeemers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PlutusData, Script};
    use crate::testing::*;

    fn with_witnesses(value: Cbor, check: impl FnOnce(&WitnessSet<'_>)) {
        let bytes = value.encode();
        let mut r = Reader::new(&bytes);
        let witnesses = decode(&mut r).unwrap_or_else(|e| panic!("{value:?}: {e}"));
        assert!(r.is_at_end(), "{value:?}");
        assert_eq!(witnesses.raw, bytes);
        check(&witnesses);
    }

    fn ex_units_value() -> Cbor {
        array(vec![uint(1_000), uint(2_000_000)])
    }

    #[test]
    fn every_field() {
        let native = array(vec![uint(0), hash(0xaa, 28)]);
        let datum = tag(122, array(vec![uint(5)]));
        let value = map(vec![
            (
                uint(0),
                tagged_set(vec![array(vec![hash(1, 32), hash(2, 64)])]),
            ),
            (uint(1), tagged_set(vec![native.clone()])),
            (
                uint(2),
                array(vec![array(vec![
                    hash(3, 32),
                    hash(4, 64),
                    hash(5, 32),
                    bytes(&[0xa0]),
                ])]),
            ),
            (uint(3), tagged_set(vec![bytes(&[0x01])])),
            (uint(4), tagged_set(vec![datum.clone(), uint(9)])),
            (
                uint(5),
                array(vec![array(vec![
                    uint(0),
                    uint(1),
                    uint(7),
                    ex_units_value(),
                ])]),
            ),
            (uint(6), array(vec![bytes(&[0x02]), bytes(&[0x22])])),
            (uint(7), tagged_set(vec![bytes(&[0x03])])),
            (uint(8), tagged_set(vec![bytes(&[0x04])])),
        ]);
        with_witnesses(value, |w| {
            assert_eq!(w.vkey_witnesses[0].vkey.as_ref(), [1; 32]);
            assert_eq!(w.vkey_witnesses[0].signature.as_ref(), [2; 64]);
            let bootstrap = &w.bootstrap_witnesses[0];
            assert_eq!(bootstrap.public_key.as_ref(), [3; 32]);
            assert_eq!(bootstrap.chain_code.as_ref(), [5; 32]);
            assert_eq!(bootstrap.attributes.as_ref(), [0xa0]);

            // Scripts in field order, each with its language.
            let languages: Vec<u8> = w
                .scripts
                .iter()
                .map(|script| match script {
                    Script::Native { .. } => 0,
                    Script::Plutus { version, .. } => *version,
                })
                .collect();
            assert_eq!(languages, [0, 1, 2, 2, 3, 4]);
            assert!(matches!(&w.scripts[0], Script::Native { raw, .. } if *raw == native.encode()));

            assert_eq!(w.datums.len(), 2);
            assert_eq!(w.datums[0].raw, datum.encode());
            assert_eq!(w.datums[1].data, PlutusData::Int(9));

            let redeemer = &w.redeemers[0];
            assert_eq!((redeemer.tag, redeemer.index), (0, 1));
            assert_eq!(redeemer.data.data, PlutusData::Int(7));
            assert_eq!(redeemer.data.raw, [0x07]);
            assert_eq!(
                (redeemer.ex_units.memory, redeemer.ex_units.steps),
                (1_000, 2_000_000)
            );
            assert!(w.unknown_fields.is_empty());
        });
    }

    #[test]
    fn redeemers_as_a_map() {
        let value = map(vec![(
            uint(5),
            map(vec![
                (
                    array(vec![uint(1), uint(0)]),
                    array(vec![tag(121, array(vec![])), ex_units_value()]),
                ),
                (
                    array(vec![uint(6), uint(3)]),
                    array(vec![uint(1), ex_units_value()]),
                ),
            ]),
        )]);
        with_witnesses(value, |w| {
            assert_eq!(w.redeemers.len(), 2);
            assert_eq!((w.redeemers[0].tag, w.redeemers[0].index), (1, 0));
            assert_eq!(w.redeemers[0].data.raw, [0xd8, 0x79, 0x80]);
            assert_eq!((w.redeemers[1].tag, w.redeemers[1].index), (6, 3));
        });
    }

    #[test]
    fn empty_witness_set_and_unknown_fields() {
        with_witnesses(map(vec![]), |w| {
            assert!(w.vkey_witnesses.is_empty() && w.scripts.is_empty() && w.redeemers.is_empty());
        });
        with_witnesses(map(vec![(uint(9), text("later"))]), |w| {
            assert_eq!(w.unknown_fields.len(), 1);
            assert_eq!(w.unknown_fields[0].0, 9);
        });
    }

    #[test]
    fn of_redeemers_for_one_purpose_and_index_the_last_counts() {
        // As preprod transaction 1e204f30... does: six redeemers for its one minting policy.
        let redeemer =
            |tag, index, data| array(vec![uint(tag), uint(index), uint(data), ex_units_value()]);
        let value = map(vec![(
            uint(5),
            array(vec![
                redeemer(1, 0, 1),
                redeemer(1, 0, 1),
                redeemer(0, 0, 8),
                redeemer(1, 0, 2),
                redeemer(1, 1, 9),
                redeemer(1, 0, 3),
            ]),
        )]);
        with_witnesses(value, |w| {
            let kept: Vec<(u64, u64, &[u8])> = w
                .redeemers
                .iter()
                .map(|r| (r.tag, r.index, r.data.raw.as_slice()))
                .collect();
            assert_eq!(kept, [(0, 0, &[8][..]), (1, 1, &[9][..]), (1, 0, &[3][..])]);
        });
    }

    #[test]
    fn repeated_witnesses_scripts_and_datums_count_once() {
        let key_witness = array(vec![hash(1, 32), hash(2, 64)]);
        let native = array(vec![uint(0), hash(0xaa, 28)]);
        let value = map(vec![
            (
                uint(0),
                array(vec![
                    key_witness.clone(),
                    array(vec![hash(1, 32), hash(3, 64)]),
                    key_witness,
                ]),
            ),
            (uint(1), array(vec![native.clone(), native])),
            // The same bytes are one script in Plutus V1, however often they are written...
            (uint(3), array(vec![bytes(&[0x01]), bytes(&[0x01])])),
            (uint(4), array(vec![uint(9), uint(9), uint(7)])),
            // ...and another script in Plutus V2.
            (uint(6), array(vec![bytes(&[0x01])])),
        ]);
        with_witnesses(value, |w| {
            assert_eq!(w.vkey_witnesses.len(), 2);
            assert_eq!(w.vkey_witnesses[1].signature.as_ref(), [3; 64]);
            assert_eq!(w.scripts.len(), 3);
            assert!(matches!(&w.scripts[0], Script::Native { .. }));
            assert!(matches!(&w.scripts[1], Script::Plutus { version: 1, .. }));
            assert!(matches!(&w.scripts[2], Script::Plutus { version: 2, .. }));
            let datums: Vec<&[u8]> = w.datums.iter().map(|d| d.raw.as_slice()).collect();
            assert_eq!(datums, [&[9][..], &[7][..]]);
        });
    }

    #[test]
    fn a_repeated_field_is_refused() {
        let value = map(vec![(uint(0), array(vec![])), (uint(0), array(vec![]))]);
        let bytes = value.encode();
        let error = decode(&mut Reader::new(&bytes)).unwrap_err();
        assert_eq!(error.message(), "duplicate witness set field 0");
    }
}
