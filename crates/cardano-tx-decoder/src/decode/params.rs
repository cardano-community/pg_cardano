//! Protocol parameter updates, as carried by Shelley to Babbage update
//! proposals and by Conway and Dijkstra parameter change actions.

use super::{list, map_of, rational};
use crate::cbor::Reader;
use crate::error::{Result, Within};
use crate::model::{ExUnits, ParamChange, ParamValue};

/// The CBOR shape of a parameter's value.
#[derive(Clone, Copy)]
enum Shape {
    Uint,
    Rational,
    NullableUint,
    NullableRational,
    Nonce,
    ProtocolVersion,
    CostModels,
    ExUnits,
    ExUnitPrices,
    Rationals,
}

/// The shape of each parameter number, across all eras. No number was ever
/// reused with a different shape.
fn shape(key: u64) -> Option<Shape> {
    Some(match key {
        0..=8
        | 15..=17
        | 22..=24
        | 27..=32
        | 34..=36
        | 40..=43
        | 45
        | 46
        | 48
        | 49
        | 51
        | 52
        | 55
        | 56 => Shape::Uint,
        9..=12 | 33 | 37 | 39 | 44 | 50 | 54 => Shape::Rational,
        13 => Shape::Nonce,
        14 => Shape::ProtocolVersion,
        18 => Shape::CostModels,
        19 => Shape::ExUnitPrices,
        20 | 21 | 47 => Shape::ExUnits,
        25 | 26 => Shape::Rationals,
        38 => Shape::NullableRational,
        53 => Shape::NullableUint,
        _ => return None,
    })
}

/// `{* parameter number => value}`
///
/// The parameter set of the newest era is still changing. A value that is not
/// in the shape this decoder expects, or whose number it does not know, is
/// kept as raw CBOR instead of making the transaction unreadable.
pub(super) fn update<'a>(r: &mut Reader<'a>) -> Result<Vec<ParamChange<'a>>> {
    map_of(r, |r| {
        let key = r.uint().within("parameter number")?;
        let before = r.clone();
        let value = match shape(key).map(|shape| typed(r, shape)) {
            Some(Ok(value)) => value,
            Some(Err(_)) | None => {
                *r = before;
                ParamValue::Raw(r.raw_item()?)
            }
        };
        Ok(ParamChange { key, value })
    })
}

fn typed<'a>(r: &mut Reader<'a>, shape: Shape) -> Result<ParamValue<'a>> {
    Ok(match shape {
        Shape::Uint => ParamValue::Uint(r.uint()?),
        Shape::Rational => ParamValue::Rational(rational(r)?),
        Shape::NullableUint => {
            if r.try_null()? {
                ParamValue::Null
            } else {
                ParamValue::Uint(r.uint()?)
            }
        }
        Shape::NullableRational => {
            if r.try_null()? {
                ParamValue::Null
            } else {
                ParamValue::Rational(rational(r)?)
            }
        }
        Shape::Nonce => nonce(r)?,
        Shape::ProtocolVersion => {
            let (major, minor) = protocol_version(r)?;
            ParamValue::ProtocolVersion { major, minor }
        }
        Shape::CostModels => ParamValue::CostModels(map_of(r, |r| {
            let language = r.uint()?;
            let costs = list(r, Reader::int)?;
            Ok((language, costs))
        })?),
        Shape::ExUnits => ParamValue::ExUnits(ex_units(r)?),
        Shape::ExUnitPrices => {
            let mut seq = r.array()?;
            r.expect_next(&mut seq, "memory price")?;
            let memory = rational(r)?;
            r.expect_next(&mut seq, "step price")?;
            let steps = rational(r)?;
            r.expect_end(&mut seq)?;
            ParamValue::ExUnitPrices { memory, steps }
        }
        Shape::Rationals => ParamValue::Rationals(list(r, rational)?),
    })
}

/// `[0]` for the neutral nonce, or `[1, hash32]`.
fn nonce<'a>(r: &mut Reader<'a>) -> Result<ParamValue<'a>> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "nonce type")?;
    let position = r.position();
    let value = match r.uint()? {
        0 => None,
        1 => {
            r.expect_next(&mut seq, "nonce hash")?;
            Some(r.bytes()?)
        }
        other => {
            return Err(crate::error::DecodeError::new(
                position,
                format!("unknown nonce type {other}"),
            ));
        }
    };
    r.expect_end(&mut seq)?;
    Ok(ParamValue::Nonce(value))
}

/// `[major, minor]`
pub(super) fn protocol_version(r: &mut Reader<'_>) -> Result<(u64, u64)> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "major protocol version")?;
    let major = r.uint()?;
    r.expect_next(&mut seq, "minor protocol version")?;
    let minor = r.uint()?;
    r.expect_end(&mut seq)?;
    Ok((major, minor))
}

/// `[memory, steps]`
pub(super) fn ex_units(r: &mut Reader<'_>) -> Result<ExUnits> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "memory units")?;
    let memory = r.uint()?;
    r.expect_next(&mut seq, "step units")?;
    let steps = r.uint()?;
    r.expect_end(&mut seq)?;
    Ok(ExUnits { memory, steps })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Rational;
    use crate::testing::*;

    fn decode(value: Cbor, check: impl FnOnce(&[ParamChange<'_>])) {
        let bytes = value.encode();
        let mut r = Reader::new(&bytes);
        let changes = update(&mut r).unwrap_or_else(|e| panic!("{value:?}: {e}"));
        assert!(r.is_at_end(), "{value:?}");
        check(&changes);
    }

    #[test]
    fn every_value_shape() {
        let value = map(vec![
            (uint(0), uint(44)),
            (uint(9), tagged_rational(3, 10)),
            (uint(13), array(vec![uint(0)])),
            (uint(14), array(vec![uint(7), uint(2)])),
            (
                uint(18),
                map(vec![
                    (uint(0), array(vec![uint(1), int(-2)])),
                    (uint(2), Cbor::IndefiniteArray(vec![uint(3)])),
                ]),
            ),
            (
                uint(19),
                array(vec![
                    tagged_rational(577, 10_000),
                    tagged_rational(721, 10_000_000),
                ]),
            ),
            (
                uint(20),
                array(vec![uint(14_000_000), uint(10_000_000_000)]),
            ),
            (
                uint(25),
                array(vec![tagged_rational(1, 2), tagged_rational(2, 3)]),
            ),
            (uint(38), Cbor::Null),
            (uint(53), uint(5)),
        ]);
        decode(value, |changes| {
            let keys: Vec<u64> = changes.iter().map(|c| c.key).collect();
            assert_eq!(keys, [0, 9, 13, 14, 18, 19, 20, 25, 38, 53]);
            assert!(matches!(changes[0].value, ParamValue::Uint(44)));
            assert!(
                matches!(&changes[1].value, ParamValue::Rational(r) if *r == Rational { numerator: 3, denominator: 10 })
            );
            assert!(matches!(changes[2].value, ParamValue::Nonce(None)));
            assert!(matches!(
                changes[3].value,
                ParamValue::ProtocolVersion { major: 7, minor: 2 }
            ));
            assert!(matches!(&changes[4].value, ParamValue::CostModels(models)
                if *models == vec![(0, vec![1, -2]), (2, vec![3])]));
            assert!(
                matches!(&changes[5].value, ParamValue::ExUnitPrices { memory, steps }
                if memory.numerator == 577 && steps.denominator == 10_000_000)
            );
            assert!(matches!(&changes[6].value, ParamValue::ExUnits(units)
                if units.memory == 14_000_000 && units.steps == 10_000_000_000));
            assert!(matches!(&changes[7].value, ParamValue::Rationals(list) if list.len() == 2));
            assert!(matches!(changes[8].value, ParamValue::Null));
            assert!(matches!(changes[9].value, ParamValue::Uint(5)));
        });
    }

    #[test]
    fn nonce_with_a_hash() {
        decode(
            map(vec![(uint(13), array(vec![uint(1), hash(0xee, 32)]))]),
            |changes| {
                assert!(
                    matches!(&changes[0].value, ParamValue::Nonce(Some(h)) if h.as_ref() == [0xee; 32])
                );
            },
        );
    }

    #[test]
    fn rational_without_its_tag() {
        decode(
            map(vec![(uint(10), array(vec![uint(1), uint(3)]))]),
            |changes| {
                assert!(
                    matches!(&changes[0].value, ParamValue::Rational(r) if r.numerator == 1 && r.denominator == 3)
                );
            },
        );
    }

    #[test]
    fn unknown_parameters_and_unexpected_shapes_are_kept_raw() {
        let unknown = array(vec![uint(1), text("later")]);
        let wrong_shape = text("not a number");
        let value = map(vec![
            (uint(900), unknown.clone()),
            (uint(0), wrong_shape.clone()),
            (uint(1), uint(155_381)),
        ]);
        decode(value, |changes| {
            assert!(matches!(changes[0].value, ParamValue::Raw(raw) if raw == unknown.encode()));
            assert!(
                matches!(changes[1].value, ParamValue::Raw(raw) if raw == wrong_shape.encode())
            );
            // Decoding carries on after a raw value.
            assert!(matches!(changes[2].value, ParamValue::Uint(155_381)));
        });
    }
}
