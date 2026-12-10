//! Transaction bodies of the Shelley-based eras.

use super::{
    Level, certificate, credential, envelope, governance, input, map_of, nullable, output, plutus,
    set_of, unique_map_of, unique_set_of,
};
use crate::cbor::{Kind, Reader};
use crate::error::{DecodeError, Result, Within};
use crate::model::{
    AccountAmount, AccountBalanceInterval, AccountRef, BalanceInterval, Body, Guard, TopLevelGuard,
};

/// Reads a body map. Fields are accepted in any order; a field that occurs
/// twice is an error, as it is for the ledger. Fields this decoder does not
/// know are kept as raw CBOR rather than refused, so that a field added by a
/// later protocol version does not make the transaction unreadable.
pub(super) fn decode<'a>(r: &mut Reader<'a>, level: Level) -> Result<Body<'a>> {
    let start = r.position();
    let mut body = Body::default();
    let mut seen: u64 = 0;

    let mut seq = r.map()?;
    while r.has_next(&mut seq)? {
        let position = r.position();
        let key = r.uint()?;
        let duplicate = if key < 64 {
            let bit = 1u64 << key;
            let duplicate = seen & bit != 0;
            seen |= bit;
            duplicate
        } else {
            body.unknown_fields.iter().any(|(known, _)| *known == key)
        };
        if duplicate {
            return Err(DecodeError::new(
                position,
                format!("duplicate body field {key}"),
            ));
        }

        match key {
            0 => body.inputs = unique_set_of(r, input).within("inputs")?,
            1 => body.outputs = super::list(r, output::decode).within("outputs")?,
            2 => body.fee = Some(r.uint().within("fee")?),
            3 => body.ttl = Some(r.uint().within("time to live")?),
            4 => {
                body.certificates = Some(set_of(r, certificate::decode).within("certificates")?);
            }
            5 => body.withdrawals = Some(account_amounts(r).within("withdrawals")?),
            6 => body.update = Some(governance::update(r).within("update")?),
            7 => body.auxiliary_data_hash = Some(r.bytes().within("auxiliary data hash")?),
            8 => body.validity_start = Some(r.uint().within("validity interval start")?),
            9 => body.mint = Some(output::multiasset(r, Reader::int).within("mint")?),
            11 => body.script_data_hash = Some(r.bytes().within("script data hash")?),
            13 => {
                body.collateral_inputs = Some(unique_set_of(r, input).within("collateral inputs")?);
            }
            14 => {
                body.required_signers = Some(unique_set_of(r, guard).within("required signers")?);
            }
            15 => body.network_id = Some(r.uint().within("network id")?),
            16 => body.collateral_return = Some(output::decode(r).within("collateral return")?),
            17 => body.total_collateral = Some(r.uint().within("total collateral")?),
            18 => {
                body.reference_inputs = Some(unique_set_of(r, input).within("reference inputs")?);
            }
            19 => {
                body.voting_procedures =
                    Some(governance::voting_procedures(r).within("voting procedures")?);
            }
            20 => {
                body.proposal_procedures =
                    Some(set_of(r, governance::proposal).within("proposal procedures")?);
            }
            21 => {
                body.current_treasury_value = Some(r.uint().within("current treasury value")?);
            }
            22 => body.treasury_donation = Some(r.uint().within("treasury donation")?),
            23 if level == Level::Top => {
                body.sub_transactions =
                    Some(set_of(r, |r| envelope(r, Level::Sub)).within("sub-transactions")?);
            }
            23 => {
                return Err(DecodeError::new(
                    position,
                    "a sub-transaction cannot carry sub-transactions",
                ));
            }
            24 => {
                body.required_top_level_guards =
                    Some(map_of(r, top_level_guard).within("required top-level guards")?);
            }
            25 => body.direct_deposits = Some(account_amounts(r).within("direct deposits")?),
            26 => {
                body.account_balance_intervals =
                    Some(balance_intervals(r).within("account balance intervals")?);
            }
            27 => {
                body.starting_account_balance_intervals =
                    Some(balance_intervals(r).within("starting account balance intervals")?);
            }
            _ => body.unknown_fields.push((key, r.raw_item()?)),
        }
    }

    body.raw = r.span_from(start);
    Ok(body)
}

/// `{* reward_account => coin}`
fn account_amounts<'a>(r: &mut Reader<'a>) -> Result<Vec<AccountAmount<'a>>> {
    unique_map_of(r, |r| {
        let reward_account = r.bytes().within("reward account")?;
        let amount = r.uint().within("amount")?;
        Ok(AccountAmount {
            reward_account,
            amount,
        })
    })
}

/// An entry of field 14: a key hash, or from Dijkstra a credential.
fn guard<'a>(r: &mut Reader<'a>) -> Result<Guard<'a>> {
    if r.peek_kind()? == Kind::Bytes {
        Ok(Guard::KeyHash(r.bytes()?))
    } else {
        credential(r).map(Guard::Credential)
    }
}

/// One entry of `{+ credential => plutus_data / nil}`
fn top_level_guard<'a>(r: &mut Reader<'a>) -> Result<TopLevelGuard<'a>> {
    let credential = credential(r)?;
    let datum = nullable(r, |r| plutus::datum(r))?;
    Ok(TopLevelGuard { credential, datum })
}

/// `{+ reward_account => account_balance_interval}`, or keyed by stake
/// credential as in earlier revisions of the Dijkstra specification.
fn balance_intervals<'a>(r: &mut Reader<'a>) -> Result<Vec<AccountBalanceInterval<'a>>> {
    map_of(r, |r| {
        let account = if r.peek_kind()? == Kind::Bytes {
            AccountRef::RewardAccount(r.bytes().within("reward account")?)
        } else {
            AccountRef::Credential(credential(r).within("stake credential")?)
        };
        let interval = balance_interval(r).within("balance interval")?;
        Ok(AccountBalanceInterval { account, interval })
    })
}

/// `coin` for an exact balance, or `[lower / nil, upper / nil]` for a
/// half-open range in which at least one bound is given.
fn balance_interval(r: &mut Reader<'_>) -> Result<BalanceInterval> {
    if r.peek_kind()? == Kind::Unsigned {
        return Ok(BalanceInterval::Exact(r.uint()?));
    }
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "lower bound")?;
    let lower = nullable(r, Reader::uint)?;
    r.expect_next(&mut seq, "upper bound")?;
    let upper = nullable(r, Reader::uint)?;
    r.expect_end(&mut seq)?;
    Ok(BalanceInterval::Range { lower, upper })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Certificate, Datum, PlutusData};
    use crate::testing::*;

    fn input_value(fill: u8, index: u64) -> Cbor {
        array(vec![hash(fill, 32), uint(index)])
    }

    fn output_value(coin: u64) -> Cbor {
        array(vec![hash(0x61, 29), uint(coin)])
    }

    /// A reward account on mainnet for the key hash of `fill`.
    fn reward_account(fill: u8) -> Vec<u8> {
        let mut account = vec![0xe1];
        account.extend([fill; 28]);
        account
    }

    fn with_body(value: Cbor, check: impl FnOnce(&Body<'_>)) {
        let bytes = value.encode();
        let mut r = Reader::new(&bytes);
        let body = decode(&mut r, Level::Top).unwrap_or_else(|e| panic!("{value:?}: {e}"));
        assert!(r.is_at_end(), "{value:?}");
        assert_eq!(body.raw, bytes);
        check(&body);
    }

    fn error_of(value: Cbor) -> String {
        let bytes = value.encode();
        decode(&mut Reader::new(&bytes), Level::Top)
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn fields_up_to_conway() {
        let value = map(vec![
            (
                uint(0),
                tagged_set(vec![input_value(1, 0), input_value(2, 5)]),
            ),
            (uint(1), array(vec![output_value(10), output_value(20)])),
            (uint(2), uint(170_000)),
            (uint(3), uint(99_000_000)),
            (
                uint(4),
                array(vec![array(vec![uint(0), key_credential(3)])]),
            ),
            (uint(5), map(vec![(bytes(&reward_account(4)), uint(55))])),
            (uint(7), hash(0x77, 32)),
            (uint(8), uint(98_000_000)),
            (
                uint(9),
                map(vec![(hash(0xaa, 28), map(vec![(bytes(b"T"), int(-3))]))]),
            ),
            (uint(11), hash(0x0b, 32)),
            (uint(13), tagged_set(vec![input_value(3, 1)])),
            (uint(14), tagged_set(vec![hash(0x0e, 28), hash(0x0f, 28)])),
            (uint(15), uint(1)),
            (uint(16), output_value(30)),
            (uint(17), uint(5_000_000)),
            (uint(18), tagged_set(vec![input_value(4, 2)])),
            (
                uint(19),
                map(vec![(
                    array(vec![uint(2), hash(0x12, 28)]),
                    map(vec![(input_value(5, 0), array(vec![uint(1), Cbor::Null]))]),
                )]),
            ),
            (
                uint(20),
                tagged_set(vec![array(vec![
                    uint(1_000),
                    bytes(&reward_account(6)),
                    array(vec![uint(6)]),
                    array(vec![text("https://example.org"), hash(0x33, 32)]),
                ])]),
            ),
            (uint(21), uint(1_500_000_000)),
            (uint(22), uint(2_000_000)),
        ]);
        with_body(value, |body| {
            assert_eq!(body.inputs.len(), 2);
            assert_eq!(body.inputs[1].index, 5);
            assert_eq!(body.outputs.len(), 2);
            assert_eq!(body.outputs[1].coin, 20);
            assert_eq!(body.fee, Some(170_000));
            assert_eq!(body.ttl, Some(99_000_000));
            assert!(matches!(
                body.certificates.as_deref(),
                Some([Certificate::StakeRegistration { .. }])
            ));
            let withdrawals = body.withdrawals.as_ref().unwrap();
            assert_eq!(withdrawals[0].reward_account.as_ref(), reward_account(4));
            assert_eq!(withdrawals[0].amount, 55);
            assert_eq!(body.auxiliary_data_hash.as_deref(), Some(&[0x77; 32][..]));
            assert_eq!(body.validity_start, Some(98_000_000));
            assert_eq!(body.mint.as_ref().unwrap()[0].assets[0].1, -3);
            assert_eq!(body.script_data_hash.as_deref(), Some(&[0x0b; 32][..]));
            assert_eq!(body.collateral_inputs.as_ref().unwrap()[0].index, 1);
            assert_eq!(
                body.required_signers.as_deref(),
                Some(
                    &[
                        Guard::KeyHash(vec![0x0e; 28].into()),
                        Guard::KeyHash(vec![0x0f; 28].into())
                    ][..]
                )
            );
            assert_eq!(body.network_id, Some(1));
            assert_eq!(body.collateral_return.as_ref().unwrap().coin, 30);
            assert_eq!(body.total_collateral, Some(5_000_000));
            assert_eq!(body.reference_inputs.as_ref().unwrap()[0].index, 2);
            let votes = body.voting_procedures.as_ref().unwrap();
            assert_eq!((votes[0].voter.kind, votes[0].votes[0].vote), (2, 1));
            assert_eq!(body.proposal_procedures.as_ref().unwrap()[0].deposit, 1_000);
            assert_eq!(body.current_treasury_value, Some(1_500_000_000));
            assert_eq!(body.treasury_donation, Some(2_000_000));
            assert!(body.update.is_none() && body.sub_transactions.is_none());
            assert!(body.unknown_fields.is_empty());
        });
    }

    #[test]
    fn shelley_body_with_an_update_proposal() {
        let value = map(vec![
            (uint(0), array(vec![input_value(1, 0)])),
            (uint(1), array(vec![output_value(10)])),
            (uint(2), uint(1)),
            (uint(3), uint(2)),
            (
                uint(6),
                array(vec![
                    map(vec![(hash(0x01, 28), map(vec![(uint(8), uint(500))]))]),
                    uint(210),
                ]),
            ),
        ]);
        with_body(value, |body| {
            let update = body.update.as_ref().unwrap();
            assert_eq!(update.epoch, 210);
            assert_eq!(update.proposals[0].1[0].key, 8);
        });
    }

    #[test]
    fn dijkstra_fields() {
        let guard_datum = tag(121, array(vec![]));
        let value = Cbor::IndefiniteMap(vec![
            (uint(0), tagged_set(vec![])),
            (uint(1), array(vec![])),
            (uint(2), uint(0)),
            (
                uint(14),
                tagged_set(vec![key_credential(1), script_credential(2)]),
            ),
            (
                uint(24),
                map(vec![
                    (script_credential(3), guard_datum.clone()),
                    (key_credential(4), Cbor::Null),
                ]),
            ),
            (uint(25), map(vec![(bytes(&reward_account(5)), uint(250))])),
            (
                uint(26),
                map(vec![
                    (bytes(&reward_account(6)), uint(100)),
                    (bytes(&reward_account(7)), array(vec![uint(10), Cbor::Null])),
                    (bytes(&reward_account(8)), array(vec![Cbor::Null, uint(90)])),
                    (bytes(&reward_account(9)), array(vec![uint(1), uint(2)])),
                ]),
            ),
            (
                uint(27),
                // The credential form of earlier revisions of the specification.
                map(vec![(script_credential(10), uint(7))]),
            ),
        ]);
        with_body(value, |body| {
            assert_eq!(
                body.required_signers.as_deref(),
                Some(
                    &[
                        Guard::Credential(crate::model::Credential {
                            is_script: false,
                            hash: vec![1; 28].into()
                        }),
                        Guard::Credential(crate::model::Credential {
                            is_script: true,
                            hash: vec![2; 28].into()
                        }),
                    ][..]
                )
            );
            let guards = body.required_top_level_guards.as_ref().unwrap();
            assert!(guards[0].credential.is_script);
            let datum = guards[0].datum.as_ref().unwrap();
            assert_eq!(datum.raw, guard_datum.encode());
            assert_eq!(
                datum.data,
                PlutusData::Constr {
                    alternative: 0,
                    fields: vec![]
                }
            );
            assert!(guards[1].datum.is_none());
            assert_eq!(body.direct_deposits.as_ref().unwrap()[0].amount, 250);

            let intervals = body.account_balance_intervals.as_ref().unwrap();
            assert_eq!(
                intervals[0].account,
                AccountRef::RewardAccount(reward_account(6).into())
            );
            assert_eq!(intervals[0].interval, BalanceInterval::Exact(100));
            assert_eq!(
                intervals[1].interval,
                BalanceInterval::Range {
                    lower: Some(10),
                    upper: None
                }
            );
            assert_eq!(
                intervals[2].interval,
                BalanceInterval::Range {
                    lower: None,
                    upper: Some(90)
                }
            );
            assert_eq!(
                intervals[3].interval,
                BalanceInterval::Range {
                    lower: Some(1),
                    upper: Some(2)
                }
            );
            let starting = body.starting_account_balance_intervals.as_ref().unwrap();
            assert!(matches!(&starting[0].account, AccountRef::Credential(c) if c.is_script));
            assert_eq!(starting[0].interval, BalanceInterval::Exact(7));
        });
    }

    #[test]
    fn unknown_fields_are_kept_as_raw_cbor() {
        let later = array(vec![uint(1), text("later")]);
        let value = map(vec![
            (uint(0), array(vec![])),
            (uint(1), array(vec![])),
            (uint(2), uint(0)),
            (uint(10), uint(4)),
            (uint(99), later.clone()),
        ]);
        with_body(value, |body| {
            assert_eq!(body.fee, Some(0));
            assert_eq!(body.unknown_fields.len(), 2);
            assert_eq!(body.unknown_fields[0], (10, &[0x04][..]));
            assert_eq!(body.unknown_fields[1].0, 99);
            assert_eq!(body.unknown_fields[1].1, later.encode());
        });
    }

    #[test]
    fn a_repeated_set_member_counts_once() {
        // As preprod transaction b6ce5410... does with its inputs.
        let value = map(vec![
            (
                uint(0),
                array(vec![
                    input_value(1, 0),
                    input_value(1, 0),
                    input_value(1, 1),
                    input_value(1, 1),
                ]),
            ),
            (uint(1), array(vec![output_value(10)])),
            (uint(2), uint(1)),
            (uint(13), array(vec![input_value(3, 1), input_value(3, 1)])),
            (
                uint(14),
                array(vec![hash(0x0e, 28), hash(0x0f, 28), hash(0x0e, 28)]),
            ),
            (
                uint(18),
                array(vec![
                    input_value(4, 2),
                    input_value(5, 2),
                    input_value(4, 2),
                ]),
            ),
        ]);
        with_body(value, |body| {
            let indexes: Vec<u64> = body.inputs.iter().map(|input| input.index).collect();
            assert_eq!(indexes, [0, 1]);
            assert_eq!(body.collateral_inputs.as_ref().unwrap().len(), 1);
            assert_eq!(
                body.required_signers.as_deref(),
                Some(
                    &[
                        Guard::KeyHash(vec![0x0e; 28].into()),
                        Guard::KeyHash(vec![0x0f; 28].into())
                    ][..]
                )
            );
            let reference: Vec<u8> = body
                .reference_inputs
                .as_ref()
                .unwrap()
                .iter()
                .map(|input| input.tx_hash[0])
                .collect();
            assert_eq!(reference, [4, 5]);
        });
    }

    #[test]
    fn a_repeated_map_key_takes_the_value_written_last() {
        // As preprod transaction 3f79ac84... does in its mint field: one policy
        // written twice, each time with a different asset. Only the second was minted.
        let value = map(vec![
            (uint(0), array(vec![input_value(1, 0)])),
            (uint(1), array(vec![output_value(10)])),
            (uint(2), uint(1)),
            (
                uint(5),
                map(vec![
                    (bytes(&reward_account(4)), uint(55)),
                    (bytes(&reward_account(5)), uint(1)),
                    (bytes(&reward_account(4)), uint(66)),
                ]),
            ),
            (
                uint(9),
                map(vec![
                    (hash(0xaa, 28), map(vec![(bytes(b"FIRST"), uint(1))])),
                    (
                        hash(0xaa, 28),
                        map(vec![
                            (bytes(b"SECOND"), uint(1)),
                            (bytes(b"SECOND"), int(-2)),
                        ]),
                    ),
                ]),
            ),
        ]);
        with_body(value, |body| {
            let withdrawals: Vec<(u8, u64)> = body
                .withdrawals
                .as_ref()
                .unwrap()
                .iter()
                .map(|withdrawal| (withdrawal.reward_account[1], withdrawal.amount))
                .collect();
            assert_eq!(withdrawals, [(5, 1), (4, 66)]);
            let mint = body.mint.as_ref().unwrap();
            assert_eq!(mint.len(), 1);
            assert_eq!(mint[0].assets.len(), 1);
            assert_eq!(mint[0].assets[0].0.as_ref(), b"SECOND");
            assert_eq!(mint[0].assets[0].1, -2);
        });
    }

    #[test]
    fn a_repeated_field_is_refused() {
        let value = map(vec![
            (uint(2), uint(1)),
            (uint(0), array(vec![])),
            (uint(2), uint(1)),
        ]);
        assert_eq!(error_of(value), "at byte 5: duplicate body field 2");
        let value = map(vec![(uint(99), uint(1)), (uint(99), uint(1))]);
        assert_eq!(error_of(value), "at byte 4: duplicate body field 99");
    }

    #[test]
    fn errors_name_the_field_and_the_position() {
        let value = map(vec![(uint(0), array(vec![])), (uint(2), text("fee"))]);
        assert_eq!(
            error_of(value),
            "at byte 4 (fee): expected unsigned integer, found text string"
        );
        let value = map(vec![(
            uint(1),
            array(vec![array(vec![hash(0x61, 29), text("x")])]),
        )]);
        assert_eq!(
            error_of(value),
            "at byte 35 (outputs > value): expected array, found text string"
        );
    }

    #[test]
    fn outputs_with_inline_datums_are_reachable_from_the_body() {
        let datum = uint(42);
        let value = map(vec![
            (uint(0), array(vec![])),
            (
                uint(1),
                array(vec![map(vec![
                    (uint(0), hash(0x61, 29)),
                    (uint(1), uint(1)),
                    (uint(2), array(vec![uint(1), embedded_cbor(datum)])),
                ])]),
            ),
            (uint(2), uint(0)),
        ]);
        with_body(value, |body| {
            assert!(
                matches!(&body.outputs[0].datum, Some(Datum::Inline(d)) if d.data == PlutusData::Int(42))
            );
        });
    }
}
