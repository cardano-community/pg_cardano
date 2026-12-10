//! Certificates of every era, numbers 0 to 18.

use super::{anchor, credential, list, nullable, rational, unique_map_of, unique_set_of};
use crate::cbor::{Kind, Reader, Seq};
use crate::error::{Result, Within};
use crate::model::{BlsKey, Bytes, Certificate, Drep, MirTarget, PoolMetadata, PoolParams, Relay};

pub(super) fn decode<'a>(r: &mut Reader<'a>) -> Result<Certificate<'a>> {
    let start = r.position();
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "certificate type")?;
    let kind = r.uint()?;

    let certificate = match kind {
        0 | 7 => Certificate::StakeRegistration {
            credential: field(r, &mut seq, "stake credential", credential)?,
            deposit: deposit_if(kind == 7, r, &mut seq)?,
        },
        1 | 8 => Certificate::StakeDeregistration {
            credential: field(r, &mut seq, "stake credential", credential)?,
            deposit: deposit_if(kind == 8, r, &mut seq)?,
        },
        2 | 9..=13 => {
            let has_pool = matches!(kind, 2 | 10 | 11 | 13);
            let has_drep = matches!(kind, 9 | 10 | 12 | 13);
            let credential = field(r, &mut seq, "stake credential", credential)?;
            let pool = if has_pool {
                Some(field(r, &mut seq, "pool key hash", Reader::bytes)?)
            } else {
                None
            };
            let drep = if has_drep {
                Some(field(r, &mut seq, "DRep", drep)?)
            } else {
                None
            };
            Certificate::Delegation {
                kind,
                credential,
                pool,
                drep,
                deposit: deposit_if(kind >= 11, r, &mut seq)?,
            }
        }
        3 => Certificate::PoolRegistration(Box::new(
            pool_params(r, &mut seq).within("pool parameters")?,
        )),
        4 => Certificate::PoolRetirement {
            pool: field(r, &mut seq, "pool key hash", Reader::bytes)?,
            epoch: field(r, &mut seq, "retirement epoch", Reader::uint)?,
        },
        5 => Certificate::GenesisKeyDelegation {
            genesis_hash: field(r, &mut seq, "genesis hash", Reader::bytes)?,
            delegate_hash: field(r, &mut seq, "genesis delegate hash", Reader::bytes)?,
            vrf_key_hash: field(r, &mut seq, "VRF key hash", Reader::bytes)?,
        },
        6 => {
            r.expect_next(&mut seq, "instantaneous rewards")?;
            move_instantaneous_rewards(r).within("instantaneous rewards")?
        }
        14 => Certificate::CommitteeAuthorization {
            cold: field(r, &mut seq, "committee cold credential", credential)?,
            hot: field(r, &mut seq, "committee hot credential", credential)?,
        },
        15 => Certificate::CommitteeResignation {
            cold: field(r, &mut seq, "committee cold credential", credential)?,
            anchor: field(r, &mut seq, "anchor", |r| nullable(r, anchor))?,
        },
        16 => Certificate::DrepRegistration {
            credential: field(r, &mut seq, "DRep credential", credential)?,
            deposit: field(r, &mut seq, "deposit", Reader::uint)?,
            anchor: field(r, &mut seq, "anchor", |r| nullable(r, anchor))?,
        },
        17 => Certificate::DrepDeregistration {
            credential: field(r, &mut seq, "DRep credential", credential)?,
            deposit: field(r, &mut seq, "deposit", Reader::uint)?,
        },
        18 => Certificate::DrepUpdate {
            credential: field(r, &mut seq, "DRep credential", credential)?,
            anchor: field(r, &mut seq, "anchor", |r| nullable(r, anchor))?,
        },
        _ => {
            // Keep a certificate of a later protocol version as raw CBOR.
            while r.has_next(&mut seq)? {
                r.skip()?;
            }
            return Ok(Certificate::Unknown {
                kind,
                raw: r.span_from(start),
            });
        }
    };
    r.expect_end(&mut seq)?;
    Ok(certificate)
}

/// Reads the next element of a certificate, naming it in errors.
fn field<'a, T>(
    r: &mut Reader<'a>,
    seq: &mut Seq,
    name: &'static str,
    value: impl FnOnce(&mut Reader<'a>) -> Result<T>,
) -> Result<T> {
    r.expect_next(seq, name)?;
    value(r).within(name)
}

fn deposit_if(present: bool, r: &mut Reader<'_>, seq: &mut Seq) -> Result<Option<u64>> {
    if present {
        field(r, seq, "deposit", Reader::uint).map(Some)
    } else {
        Ok(None)
    }
}

/// `[0, key hash]`, `[1, script hash]`, `[2]` (always abstain) or `[3]`
/// (always no confidence).
pub(super) fn drep<'a>(r: &mut Reader<'a>) -> Result<Drep<'a>> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "DRep type")?;
    let position = r.position();
    let drep = match r.uint()? {
        0 => Drep::KeyHash(field(r, &mut seq, "DRep key hash", Reader::bytes)?),
        1 => Drep::ScriptHash(field(r, &mut seq, "DRep script hash", Reader::bytes)?),
        2 => Drep::AlwaysAbstain,
        3 => Drep::AlwaysNoConfidence,
        other => {
            return Err(crate::error::DecodeError::new(
                position,
                format!("unknown DRep type {other}"),
            ));
        }
    };
    r.expect_end(&mut seq)?;
    Ok(drep)
}

/// Pool parameters are written inline in the certificate, after its number.
///
/// Dijkstra adds an optional BLS key after the VRF key hash. Whether it is
/// there is read from the type of that position: the key is an array or nil,
/// the pledge that otherwise follows is an unsigned integer.
fn pool_params<'a>(r: &mut Reader<'a>, seq: &mut Seq) -> Result<PoolParams<'a>> {
    let operator = field(r, seq, "operator", Reader::bytes)?;
    let vrf_key_hash = field(r, seq, "VRF key hash", Reader::bytes)?;

    r.expect_next(seq, "pledge")?;
    let bls_key = if r.peek_kind()? == Kind::Unsigned {
        None
    } else {
        let key = nullable(r, bls_key).within("BLS key")?;
        r.expect_next(seq, "pledge")?;
        Some(key)
    };
    let pledge = r.uint().within("pledge")?;

    Ok(PoolParams {
        operator,
        vrf_key_hash,
        bls_key,
        pledge,
        cost: field(r, seq, "cost", Reader::uint)?,
        margin: field(r, seq, "margin", rational)?,
        reward_account: field(r, seq, "reward account", Reader::bytes)?,
        owners: field(r, seq, "pool owners", |r| unique_set_of(r, Reader::bytes))?,
        relays: field(r, seq, "relays", |r| list(r, relay))?,
        metadata: field(r, seq, "pool metadata", |r| nullable(r, pool_metadata))?,
    })
}

fn bls_key<'a>(r: &mut Reader<'a>) -> Result<BlsKey<'a>> {
    let mut seq = r.array()?;
    let public_key = field(r, &mut seq, "BLS public key", Reader::bytes)?;
    let possession_proof = field(r, &mut seq, "BLS possession proof", Reader::bytes)?;
    r.expect_end(&mut seq)?;
    Ok(BlsKey {
        public_key,
        possession_proof,
    })
}

fn relay<'a>(r: &mut Reader<'a>) -> Result<Relay<'a>> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "relay type")?;
    let position = r.position();
    let relay = match r.uint()? {
        0 => Relay::SingleHostAddr {
            port: field(r, &mut seq, "port", |r| nullable(r, Reader::uint))?,
            ipv4: field(r, &mut seq, "IPv4 address", |r| nullable(r, Reader::bytes))?,
            ipv6: field(r, &mut seq, "IPv6 address", |r| nullable(r, Reader::bytes))?,
        },
        1 => Relay::SingleHostName {
            port: field(r, &mut seq, "port", |r| nullable(r, Reader::uint))?,
            dns_name: field(r, &mut seq, "DNS name", Reader::text)?,
        },
        2 => Relay::MultiHostName {
            dns_name: field(r, &mut seq, "DNS name", Reader::text)?,
        },
        other => {
            return Err(crate::error::DecodeError::new(
                position,
                format!("unknown relay type {other}"),
            ));
        }
    };
    r.expect_end(&mut seq)?;
    Ok(relay)
}

fn pool_metadata<'a>(r: &mut Reader<'a>) -> Result<PoolMetadata<'a>> {
    let mut seq = r.array()?;
    let url = field(r, &mut seq, "metadata URL", Reader::text)?;
    let hash: Bytes<'a> = field(r, &mut seq, "metadata hash", Reader::bytes)?;
    r.expect_end(&mut seq)?;
    Ok(PoolMetadata { url, hash })
}

/// `[pot, {* stake_credential => delta_coin} / coin]`
fn move_instantaneous_rewards<'a>(r: &mut Reader<'a>) -> Result<Certificate<'a>> {
    let mut seq = r.array()?;
    let pot = field(r, &mut seq, "pot", Reader::uint)?;
    r.expect_next(&mut seq, "rewards")?;
    let target = if r.peek_kind()? == Kind::Unsigned {
        MirTarget::OtherPot(r.uint()?)
    } else {
        MirTarget::Credentials(unique_map_of(r, |r| {
            let credential = credential(r)?;
            let amount = r.int().within("amount")?;
            Ok((credential, amount))
        })?)
    };
    r.expect_end(&mut seq)?;
    Ok(Certificate::MoveInstantaneousRewards { pot, target })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Credential;
    use crate::testing::*;

    /// Decodes one certificate and hands it to `check`.
    fn with_certificate(value: Cbor, check: impl FnOnce(&Certificate<'_>)) {
        let bytes = value.encode();
        let mut r = Reader::new(&bytes);
        let certificate = decode(&mut r).unwrap_or_else(|e| panic!("{value:?}: {e}"));
        assert!(r.is_at_end(), "{value:?}");
        check(&certificate);
    }

    fn error_of(value: Cbor) -> String {
        let bytes = value.encode();
        decode(&mut Reader::new(&bytes))
            .unwrap_err()
            .message()
            .to_string()
    }

    fn is_key(credential: &Credential<'_>, fill: u8) -> bool {
        !credential.is_script && credential.hash.as_ref() == [fill; 28]
    }

    fn is_script(credential: &Credential<'_>, fill: u8) -> bool {
        credential.is_script && credential.hash.as_ref() == [fill; 28]
    }

    /// A reward account on mainnet for the key hash of `fill`.
    fn reward_account(fill: u8) -> Vec<u8> {
        let mut account = vec![0xe1];
        account.extend([fill; 28]);
        account
    }

    #[test]
    fn stake_registration_and_deregistration() {
        with_certificate(array(vec![uint(0), key_credential(1)]), |c| {
            assert!(
                matches!(c, Certificate::StakeRegistration { credential, deposit: None } if is_key(credential, 1))
            );
        });
        with_certificate(
            array(vec![uint(7), script_credential(2), uint(2_000_000)]),
            |c| {
                assert!(
                    matches!(c, Certificate::StakeRegistration { credential, deposit: Some(2_000_000) } if is_script(credential, 2))
                );
            },
        );
        with_certificate(array(vec![uint(1), key_credential(3)]), |c| {
            assert!(
                matches!(c, Certificate::StakeDeregistration { credential, deposit: None } if is_key(credential, 3))
            );
        });
        with_certificate(array(vec![uint(8), key_credential(4), uint(5)]), |c| {
            assert!(
                matches!(c, Certificate::StakeDeregistration { credential, deposit: Some(5) } if is_key(credential, 4))
            );
        });
    }

    #[test]
    fn delegation_certificates() {
        let pool = || hash(0x0a, 28);
        let drep = || array(vec![uint(0), hash(0x0d, 28)]);
        // (certificate number, fields after the credential, has pool, has DRep, deposit)
        let cases = [
            (2, vec![pool()], true, false, None),
            (9, vec![drep()], false, true, None),
            (10, vec![pool(), drep()], true, true, None),
            (11, vec![pool(), uint(7)], true, false, Some(7)),
            (12, vec![drep(), uint(8)], false, true, Some(8)),
            (13, vec![pool(), drep(), uint(9)], true, true, Some(9)),
        ];
        for (number, fields, has_pool, has_drep, expected_deposit) in cases {
            let mut items = vec![uint(number), key_credential(1)];
            items.extend(fields);
            with_certificate(array(items), |c| match c {
                Certificate::Delegation {
                    kind,
                    credential,
                    pool,
                    drep,
                    deposit,
                } => {
                    assert_eq!(*kind, number);
                    assert!(is_key(credential, 1));
                    assert_eq!(pool.as_deref(), has_pool.then_some(&[0x0a; 28][..]));
                    assert_eq!(
                        drep.as_ref()
                            .map(|d| matches!(d, Drep::KeyHash(h) if h.as_ref() == [0x0d; 28])),
                        has_drep.then_some(true)
                    );
                    assert_eq!(*deposit, expected_deposit);
                }
                other => panic!("certificate {number}: {other:?}"),
            });
        }
    }

    #[test]
    fn drep_forms() {
        let delegation = |drep: Cbor| array(vec![uint(9), key_credential(1), drep]);
        with_certificate(delegation(array(vec![uint(1), hash(5, 28)])), |c| {
            assert!(
                matches!(c, Certificate::Delegation { drep: Some(Drep::ScriptHash(h)), .. } if h.as_ref() == [5; 28])
            );
        });
        with_certificate(delegation(array(vec![uint(2)])), |c| {
            assert!(matches!(
                c,
                Certificate::Delegation {
                    drep: Some(Drep::AlwaysAbstain),
                    ..
                }
            ));
        });
        with_certificate(delegation(array(vec![uint(3)])), |c| {
            assert!(matches!(
                c,
                Certificate::Delegation {
                    drep: Some(Drep::AlwaysNoConfidence),
                    ..
                }
            ));
        });
        assert_eq!(
            error_of(delegation(array(vec![uint(4)]))),
            "unknown DRep type 4"
        );
        assert_eq!(
            error_of(delegation(array(vec![uint(2), hash(5, 28)]))),
            "unexpected extra element"
        );
    }

    fn pool_registration(bls_key: Option<Cbor>, relays: Vec<Cbor>, metadata: Cbor) -> Cbor {
        let mut items = vec![uint(3), hash(0x0a, 28), hash(0x0b, 32)];
        items.extend(bls_key);
        items.extend([
            uint(500_000_000),
            uint(340_000_000),
            tagged_rational(1, 20),
            bytes(&reward_account(0x0c)),
            tagged_set(vec![hash(0x0c, 28), hash(0x0e, 28)]),
            array(relays),
            metadata,
        ]);
        array(items)
    }

    #[test]
    fn pool_registration_of_every_era() {
        let metadata = array(vec![text("https://example.org/pool.json"), hash(0x0f, 32)]);
        with_certificate(
            pool_registration(None, vec![], metadata.clone()),
            |c| match c {
                Certificate::PoolRegistration(pool) => {
                    assert_eq!(pool.operator.as_ref(), [0x0a; 28]);
                    assert_eq!(pool.vrf_key_hash.as_ref(), [0x0b; 32]);
                    assert!(pool.bls_key.is_none());
                    assert_eq!(pool.pledge, 500_000_000);
                    assert_eq!(pool.cost, 340_000_000);
                    assert_eq!((pool.margin.numerator, pool.margin.denominator), (1, 20));
                    assert_eq!(pool.reward_account.as_ref(), reward_account(0x0c));
                    assert_eq!(pool.owners.len(), 2);
                    assert!(pool.relays.is_empty());
                    let metadata = pool.metadata.as_ref().unwrap();
                    assert_eq!(metadata.url, "https://example.org/pool.json");
                    assert_eq!(metadata.hash.as_ref(), [0x0f; 32]);
                }
                other => panic!("{other:?}"),
            },
        );

        // Dijkstra: a BLS key, or nil, after the VRF key hash.
        let bls_key = array(vec![hash(0x21, 96), hash(0x22, 48)]);
        with_certificate(
            pool_registration(Some(bls_key), vec![], Cbor::Null),
            |c| match c {
                Certificate::PoolRegistration(pool) => {
                    let key = pool.bls_key.as_ref().unwrap().as_ref().unwrap();
                    assert_eq!(key.public_key.as_ref(), [0x21; 96]);
                    assert_eq!(key.possession_proof.as_ref(), [0x22; 48]);
                    assert_eq!(pool.pledge, 500_000_000);
                    assert!(pool.metadata.is_none());
                }
                other => panic!("{other:?}"),
            },
        );
        with_certificate(
            pool_registration(Some(Cbor::Null), vec![], Cbor::Null),
            |c| {
                assert!(
                    matches!(c, Certificate::PoolRegistration(pool) if matches!(pool.bls_key, Some(None)))
                );
            },
        );

        // An indefinite-length certificate decodes the same way.
        let Cbor::Array(items) = pool_registration(None, vec![], metadata) else {
            unreachable!()
        };
        with_certificate(Cbor::IndefiniteArray(items), |c| {
            assert!(matches!(c, Certificate::PoolRegistration(pool) if pool.cost == 340_000_000));
        });
    }

    #[test]
    fn relays() {
        let relays = vec![
            array(vec![uint(0), uint(3001), bytes(&[10, 0, 0, 1]), Cbor::Null]),
            array(vec![uint(0), Cbor::Null, Cbor::Null, hash(0x66, 16)]),
            array(vec![uint(1), uint(6000), text("relay.example.org")]),
            array(vec![uint(1), Cbor::Null, text("relay.example.org")]),
            array(vec![uint(2), text("_cardano._tcp.example.org")]),
        ];
        with_certificate(pool_registration(None, relays, Cbor::Null), |c| match c {
            Certificate::PoolRegistration(pool) => {
                assert!(
                    matches!(&pool.relays[0], Relay::SingleHostAddr { port: Some(3001), ipv4: Some(ip), ipv6: None } if ip.as_ref() == [10, 0, 0, 1])
                );
                assert!(
                    matches!(&pool.relays[1], Relay::SingleHostAddr { port: None, ipv4: None, ipv6: Some(ip) } if ip.as_ref() == [0x66; 16])
                );
                assert!(
                    matches!(&pool.relays[2], Relay::SingleHostName { port: Some(6000), dns_name } if dns_name == "relay.example.org")
                );
                assert!(matches!(
                    &pool.relays[3],
                    Relay::SingleHostName { port: None, .. }
                ));
                assert!(
                    matches!(&pool.relays[4], Relay::MultiHostName { dns_name } if dns_name == "_cardano._tcp.example.org")
                );
            }
            other => panic!("{other:?}"),
        });
        assert_eq!(
            error_of(pool_registration(
                None,
                vec![array(vec![uint(3)])],
                Cbor::Null
            )),
            "unknown relay type 3"
        );
    }

    #[test]
    fn pool_retirement_and_genesis_key_delegation() {
        with_certificate(array(vec![uint(4), hash(0x0a, 28), uint(321)]), |c| {
            assert!(
                matches!(c, Certificate::PoolRetirement { pool, epoch: 321 } if pool.as_ref() == [0x0a; 28])
            );
        });
        with_certificate(
            array(vec![uint(5), hash(1, 28), hash(2, 28), hash(3, 32)]),
            |c| {
                assert!(
                    matches!(c, Certificate::GenesisKeyDelegation { genesis_hash, delegate_hash, vrf_key_hash }
                    if genesis_hash.as_ref() == [1; 28] && delegate_hash.as_ref() == [2; 28] && vrf_key_hash.as_ref() == [3; 32])
                );
            },
        );
    }

    #[test]
    fn move_instantaneous_rewards() {
        // To stake credentials, from the reserves; a negative amount is possible from Alonzo.
        let rewards = map(vec![
            (key_credential(1), uint(100)),
            (script_credential(2), int(-40)),
        ]);
        with_certificate(
            array(vec![uint(6), array(vec![uint(0), rewards])]),
            |c| match c {
                Certificate::MoveInstantaneousRewards {
                    pot: 0,
                    target: MirTarget::Credentials(rewards),
                } => {
                    assert!(is_key(&rewards[0].0, 1) && rewards[0].1 == 100);
                    assert!(is_script(&rewards[1].0, 2) && rewards[1].1 == -40);
                }
                other => panic!("{other:?}"),
            },
        );
        // To the other pot, from the treasury.
        with_certificate(array(vec![uint(6), array(vec![uint(1), uint(777)])]), |c| {
            assert!(matches!(
                c,
                Certificate::MoveInstantaneousRewards {
                    pot: 1,
                    target: MirTarget::OtherPot(777)
                }
            ));
        });
    }

    #[test]
    fn repeated_owners_and_rewards_follow_the_ledger() {
        // A pool owner written twice is one owner.
        let mut registration = vec![uint(3), hash(0x0a, 28), hash(0x0b, 32)];
        registration.extend([
            uint(1),
            uint(2),
            tagged_rational(1, 20),
            bytes(&reward_account(0x0c)),
            array(vec![hash(0x0c, 28), hash(0x0e, 28), hash(0x0c, 28)]),
            array(vec![]),
            Cbor::Null,
        ]);
        with_certificate(array(registration), |c| match c {
            Certificate::PoolRegistration(pool) => {
                let owners: Vec<u8> = pool.owners.iter().map(|owner| owner[0]).collect();
                assert_eq!(owners, [0x0c, 0x0e]);
            }
            other => panic!("{other:?}"),
        });
        // A credential written twice gets the amount written last.
        let rewards = map(vec![
            (key_credential(1), uint(100)),
            (key_credential(2), uint(5)),
            (key_credential(1), uint(300)),
            // The same hash as a script is another credential.
            (script_credential(1), uint(7)),
        ]);
        with_certificate(
            array(vec![uint(6), array(vec![uint(0), rewards])]),
            |c| match c {
                Certificate::MoveInstantaneousRewards {
                    target: MirTarget::Credentials(rewards),
                    ..
                } => {
                    assert_eq!(rewards.len(), 3);
                    assert!(is_key(&rewards[0].0, 2) && rewards[0].1 == 5);
                    assert!(is_key(&rewards[1].0, 1) && rewards[1].1 == 300);
                    assert!(is_script(&rewards[2].0, 1) && rewards[2].1 == 7);
                }
                other => panic!("{other:?}"),
            },
        );
    }

    #[test]
    fn committee_and_drep_certificates() {
        let anchor = || array(vec![text("https://example.org/a.json"), hash(0x33, 32)]);
        with_certificate(
            array(vec![uint(14), key_credential(1), script_credential(2)]),
            |c| {
                assert!(
                    matches!(c, Certificate::CommitteeAuthorization { cold, hot } if is_key(cold, 1) && is_script(hot, 2))
                );
            },
        );
        with_certificate(array(vec![uint(15), key_credential(1), Cbor::Null]), |c| {
            assert!(
                matches!(c, Certificate::CommitteeResignation { cold, anchor: None } if is_key(cold, 1))
            );
        });
        with_certificate(array(vec![uint(15), key_credential(1), anchor()]), |c| {
            assert!(
                matches!(c, Certificate::CommitteeResignation { anchor: Some(anchor), .. }
                if anchor.url == "https://example.org/a.json" && anchor.data_hash.as_ref() == [0x33; 32])
            );
        });
        with_certificate(
            array(vec![uint(16), key_credential(1), uint(500), anchor()]),
            |c| {
                assert!(
                    matches!(c, Certificate::DrepRegistration { credential, deposit: 500, anchor: Some(_) } if is_key(credential, 1))
                );
            },
        );
        with_certificate(
            array(vec![uint(16), script_credential(1), uint(500), Cbor::Null]),
            |c| {
                assert!(
                    matches!(c, Certificate::DrepRegistration { credential, deposit: 500, anchor: None } if is_script(credential, 1))
                );
            },
        );
        with_certificate(array(vec![uint(17), key_credential(1), uint(500)]), |c| {
            assert!(
                matches!(c, Certificate::DrepDeregistration { credential, deposit: 500 } if is_key(credential, 1))
            );
        });
        with_certificate(array(vec![uint(18), key_credential(1), Cbor::Null]), |c| {
            assert!(
                matches!(c, Certificate::DrepUpdate { credential, anchor: None } if is_key(credential, 1))
            );
        });
    }

    #[test]
    fn unknown_certificate_is_kept_as_raw_cbor() {
        let value = array(vec![
            uint(19),
            key_credential(1),
            array(vec![uint(1), uint(2)]),
        ]);
        let expected = value.encode();
        with_certificate(value, |c| {
            assert!(matches!(c, Certificate::Unknown { kind: 19, raw } if *raw == expected));
        });
    }

    #[test]
    fn missing_and_extra_fields_are_refused() {
        assert_eq!(error_of(array(vec![uint(0)])), "missing stake credential");
        assert_eq!(
            error_of(array(vec![uint(0), key_credential(1), uint(1)])),
            "unexpected extra element"
        );
        assert_eq!(
            error_of(array(vec![uint(7), key_credential(1)])),
            "missing deposit"
        );
        assert_eq!(
            error_of(array(vec![uint(0), array(vec![uint(2), hash(1, 28)])])),
            "unknown credential type 2"
        );
        assert_eq!(error_of(array(vec![])), "missing certificate type");
    }
}
