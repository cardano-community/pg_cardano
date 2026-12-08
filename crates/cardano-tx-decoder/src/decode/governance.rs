//! Governance: Shelley-style update proposals, and Conway votes and proposals.

use super::{anchor, credential, input, map_of, nullable, params, rational, set_of};
use crate::cbor::Reader;
use crate::error::{Result, Within};
use crate::model::{
    AccountAmount, GovAction, GovActionId, Proposal, Update, Vote, Voter, VoterVotes,
};

/// `[{* genesis_hash => protocol_param_update}, epoch]`
pub(super) fn update<'a>(r: &mut Reader<'a>) -> Result<Update<'a>> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "proposed updates")?;
    let proposals = map_of(r, |r| {
        let genesis_hash = r.bytes().within("genesis hash")?;
        let changes = params::update(r).within("parameter update")?;
        Ok((genesis_hash, changes))
    })?;
    r.expect_next(&mut seq, "epoch")?;
    let epoch = r.uint().within("epoch")?;
    r.expect_end(&mut seq)?;
    Ok(Update { proposals, epoch })
}

/// `[transaction_id, index]`, the same shape as a transaction input.
fn gov_action_id<'a>(r: &mut Reader<'a>) -> Result<GovActionId<'a>> {
    let reference = input(r)?;
    Ok(GovActionId {
        tx_hash: reference.tx_hash,
        index: reference.index,
    })
}

/// `{+ voter => {+ gov_action_id => [vote, anchor / nil]}}`
pub(super) fn voting_procedures<'a>(r: &mut Reader<'a>) -> Result<Vec<VoterVotes<'a>>> {
    map_of(r, |r| {
        let voter = voter(r).within("voter")?;
        let votes = map_of(r, |r| {
            let action_id = gov_action_id(r).within("governance action id")?;
            let mut seq = r.array().within("voting procedure")?;
            r.expect_next(&mut seq, "vote")?;
            let vote = r.uint().within("vote")?;
            r.expect_next(&mut seq, "anchor")?;
            let anchor = nullable(r, anchor).within("anchor")?;
            r.expect_end(&mut seq)?;
            Ok(Vote {
                action_id,
                vote,
                anchor,
            })
        })?;
        Ok(VoterVotes { voter, votes })
    })
}

/// `[voter type, hash]`
fn voter<'a>(r: &mut Reader<'a>) -> Result<Voter<'a>> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "voter type")?;
    let kind = r.uint()?;
    r.expect_next(&mut seq, "voter hash")?;
    let hash = r.bytes()?;
    r.expect_end(&mut seq)?;
    Ok(Voter { kind, hash })
}

/// `[deposit, reward_account, gov_action, anchor]`
pub(super) fn proposal<'a>(r: &mut Reader<'a>) -> Result<Proposal<'a>> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "deposit")?;
    let deposit = r.uint().within("deposit")?;
    r.expect_next(&mut seq, "reward account")?;
    let reward_account = r.bytes().within("reward account")?;
    r.expect_next(&mut seq, "governance action")?;
    let action = gov_action(r).within("governance action")?;
    r.expect_next(&mut seq, "anchor")?;
    let anchor = anchor(r).within("anchor")?;
    r.expect_end(&mut seq)?;
    Ok(Proposal {
        deposit,
        reward_account,
        action,
        anchor,
    })
}

fn gov_action<'a>(r: &mut Reader<'a>) -> Result<GovAction<'a>> {
    let start = r.position();
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "governance action type")?;
    let kind = r.uint()?;

    let action = match kind {
        0 => {
            r.expect_next(&mut seq, "previous action")?;
            let previous = nullable(r, gov_action_id).within("previous action")?;
            r.expect_next(&mut seq, "parameter update")?;
            let changes = params::update(r).within("parameter update")?;
            r.expect_next(&mut seq, "policy hash")?;
            let policy_hash = nullable(r, Reader::bytes).within("policy hash")?;
            GovAction::ParameterChange {
                previous,
                changes,
                policy_hash,
            }
        }
        1 => {
            r.expect_next(&mut seq, "previous action")?;
            let previous = nullable(r, gov_action_id).within("previous action")?;
            r.expect_next(&mut seq, "protocol version")?;
            let (major, minor) = params::protocol_version(r).within("protocol version")?;
            GovAction::HardForkInitiation {
                previous,
                major,
                minor,
            }
        }
        2 => {
            r.expect_next(&mut seq, "withdrawals")?;
            let withdrawals = map_of(r, |r| {
                let reward_account = r.bytes().within("reward account")?;
                let amount = r.uint().within("amount")?;
                Ok(AccountAmount {
                    reward_account,
                    amount,
                })
            })
            .within("withdrawals")?;
            r.expect_next(&mut seq, "policy hash")?;
            let policy_hash = nullable(r, Reader::bytes).within("policy hash")?;
            GovAction::TreasuryWithdrawals {
                withdrawals,
                policy_hash,
            }
        }
        3 => {
            r.expect_next(&mut seq, "previous action")?;
            let previous = nullable(r, gov_action_id).within("previous action")?;
            GovAction::NoConfidence { previous }
        }
        4 => {
            r.expect_next(&mut seq, "previous action")?;
            let previous = nullable(r, gov_action_id).within("previous action")?;
            r.expect_next(&mut seq, "members to remove")?;
            let removed = set_of(r, credential).within("members to remove")?;
            r.expect_next(&mut seq, "members to add")?;
            let added = map_of(r, |r| {
                let member = credential(r)?;
                let term_end = r.uint().within("term end epoch")?;
                Ok((member, term_end))
            })
            .within("members to add")?;
            r.expect_next(&mut seq, "threshold")?;
            let threshold = rational(r).within("threshold")?;
            GovAction::UpdateCommittee {
                previous,
                removed,
                added,
                threshold,
            }
        }
        5 => {
            r.expect_next(&mut seq, "previous action")?;
            let previous = nullable(r, gov_action_id).within("previous action")?;
            r.expect_next(&mut seq, "constitution")?;
            let mut constitution = r.array().within("constitution")?;
            r.expect_next(&mut constitution, "anchor")?;
            let anchor = anchor(r).within("anchor")?;
            r.expect_next(&mut constitution, "script hash")?;
            let script_hash = nullable(r, Reader::bytes).within("script hash")?;
            r.expect_end(&mut constitution)?;
            GovAction::NewConstitution {
                previous,
                anchor,
                script_hash,
            }
        }
        6 => GovAction::Info,
        _ => {
            // Keep an action of a later protocol version as raw CBOR.
            while r.has_next(&mut seq)? {
                r.skip()?;
            }
            return Ok(GovAction::Unknown {
                kind,
                raw: r.span_from(start),
            });
        }
    };
    r.expect_end(&mut seq)?;
    Ok(action)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ParamValue;
    use crate::testing::*;

    fn action_id(fill: u8, index: u64) -> Cbor {
        array(vec![hash(fill, 32), uint(index)])
    }

    fn anchor_value() -> Cbor {
        array(vec![text("https://example.org/a.json"), hash(0x33, 32)])
    }

    /// A reward account on mainnet for the key hash of `fill`.
    fn reward_account(fill: u8) -> Vec<u8> {
        let mut account = vec![0xe1];
        account.extend([fill; 28]);
        account
    }

    fn with_action(action: Cbor, check: impl FnOnce(&GovAction<'_>)) {
        let value = array(vec![
            uint(100_000_000_000),
            bytes(&reward_account(9)),
            action,
            anchor_value(),
        ]);
        let bytes = value.encode();
        let mut r = Reader::new(&bytes);
        let proposal = proposal(&mut r).unwrap_or_else(|e| panic!("{value:?}: {e}"));
        assert!(r.is_at_end(), "{value:?}");
        assert_eq!(proposal.deposit, 100_000_000_000);
        assert_eq!(proposal.reward_account.as_ref(), reward_account(9));
        assert_eq!(proposal.anchor.url, "https://example.org/a.json");
        check(&proposal.action);
    }

    #[test]
    fn every_governance_action() {
        with_action(
            array(vec![
                uint(0),
                Cbor::Null,
                map(vec![(uint(0), uint(45))]),
                hash(0x44, 28),
            ]),
            |a| {
                assert!(
                    matches!(a, GovAction::ParameterChange { previous: None, changes, policy_hash: Some(h) }
                    if matches!(changes[0].value, ParamValue::Uint(45)) && h.as_ref() == [0x44; 28])
                );
            },
        );
        with_action(
            array(vec![
                uint(1),
                action_id(1, 2),
                array(vec![uint(10), uint(0)]),
            ]),
            |a| {
                assert!(
                    matches!(a, GovAction::HardForkInitiation { previous: Some(id), major: 10, minor: 0 }
                    if id.tx_hash.as_ref() == [1; 32] && id.index == 2)
                );
            },
        );
        with_action(
            array(vec![
                uint(2),
                map(vec![(bytes(&reward_account(5)), uint(1_000))]),
                Cbor::Null,
            ]),
            |a| {
                assert!(
                    matches!(a, GovAction::TreasuryWithdrawals { withdrawals, policy_hash: None }
                    if withdrawals[0].amount == 1_000 && withdrawals[0].reward_account.as_ref() == reward_account(5))
                );
            },
        );
        with_action(array(vec![uint(3), Cbor::Null]), |a| {
            assert!(matches!(a, GovAction::NoConfidence { previous: None }));
        });
        with_action(
            array(vec![
                uint(4),
                action_id(1, 0),
                tagged_set(vec![key_credential(6)]),
                map(vec![(script_credential(7), uint(600))]),
                tagged_rational(2, 3),
            ]),
            |a| {
                assert!(
                    matches!(a, GovAction::UpdateCommittee { previous: Some(_), removed, added, threshold }
                    if !removed[0].is_script && added[0].0.is_script && added[0].1 == 600
                        && threshold.numerator == 2 && threshold.denominator == 3)
                );
            },
        );
        with_action(
            array(vec![
                uint(5),
                Cbor::Null,
                array(vec![anchor_value(), Cbor::Null]),
            ]),
            |a| {
                assert!(
                    matches!(a, GovAction::NewConstitution { previous: None, anchor, script_hash: None }
                    if anchor.data_hash.as_ref() == [0x33; 32])
                );
            },
        );
        with_action(
            array(vec![
                uint(5),
                Cbor::Null,
                array(vec![anchor_value(), hash(0x55, 28)]),
            ]),
            |a| {
                assert!(
                    matches!(a, GovAction::NewConstitution { script_hash: Some(h), .. } if h.as_ref() == [0x55; 28])
                );
            },
        );
        with_action(array(vec![uint(6)]), |a| {
            assert!(matches!(a, GovAction::Info))
        });
    }

    #[test]
    fn unknown_action_is_kept_as_raw_cbor() {
        let action = array(vec![uint(7), text("later"), array(vec![uint(1)])]);
        let expected = action.encode();
        with_action(action, |a| {
            assert!(matches!(a, GovAction::Unknown { kind: 7, raw } if *raw == expected));
        });
    }

    #[test]
    fn votes_of_every_voter_type() {
        let voters = (0..=4u64)
            .map(|kind| {
                (
                    array(vec![uint(kind), hash(kind as u8, 28)]),
                    map(vec![
                        (action_id(1, 0), array(vec![uint(kind % 3), Cbor::Null])),
                        (action_id(2, 1), array(vec![uint(1), anchor_value()])),
                    ]),
                )
            })
            .collect();
        let bytes = map(voters).encode();
        let mut r = Reader::new(&bytes);
        let votes = voting_procedures(&mut r).unwrap();
        assert!(r.is_at_end());
        assert_eq!(votes.len(), 5);
        for (kind, entry) in votes.iter().enumerate() {
            assert_eq!(entry.voter.kind, kind as u64);
            assert_eq!(entry.voter.hash.as_ref(), [kind as u8; 28]);
            assert_eq!(entry.votes.len(), 2);
            assert_eq!(entry.votes[0].vote, kind as u64 % 3);
            assert!(entry.votes[0].anchor.is_none());
            assert_eq!(entry.votes[1].action_id.tx_hash.as_ref(), [2; 32]);
            assert_eq!(entry.votes[1].action_id.index, 1);
            assert!(entry.votes[1].anchor.is_some());
        }
    }

    #[test]
    fn shelley_update_proposal() {
        let value = array(vec![
            map(vec![
                (hash(0x01, 28), map(vec![(uint(12), tagged_rational(1, 2))])),
                (
                    hash(0x02, 28),
                    map(vec![(uint(14), array(vec![uint(3), uint(0)]))]),
                ),
            ]),
            uint(236),
        ]);
        let bytes = value.encode();
        let mut r = Reader::new(&bytes);
        let update = update(&mut r).unwrap();
        assert!(r.is_at_end());
        assert_eq!(update.epoch, 236);
        assert_eq!(update.proposals.len(), 2);
        assert_eq!(update.proposals[0].0.as_ref(), [0x01; 28]);
        assert!(
            matches!(&update.proposals[0].1[0].value, ParamValue::Rational(r) if r.denominator == 2)
        );
        assert!(matches!(
            update.proposals[1].1[0].value,
            ParamValue::ProtocolVersion { major: 3, minor: 0 }
        ));
    }
}
