//! The JSON form of a decoded transaction.
//!
//! Conventions:
//!
//! * Bytes are lower-case hexadecimal strings.
//! * Lovelace amounts, token quantities and slot bounds are strings, because
//!   they can exceed what a JSON number holds exactly in common parsers. Other
//!   integers are JSON numbers.
//! * A field that the transaction does not have is left out.
//! * Collections keep their encoded order and carry an `index` where the
//!   ledger refers to an entry by position.
//! * An asset written with a quantity of zero is left out. Before Conway the
//!   ledger accepted such entries and dropped them; since Conway it refuses
//!   them. Either way the asset is not part of the value.
//! * Identifiers with a text form (addresses, pool ids, DRep ids, asset
//!   fingerprints) are given in that form next to their bytes.

mod data;
mod params;
mod writer;

use crate::address::{self, Address, GovernanceRole};
use crate::hash::{blake2b_224, blake2b_256, script_hash};
use crate::model::*;
use writer::JsonWriter;

/// What to include in the JSON form of a transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JsonOptions {
    /// Include the bytes of scripts, datums and redeemers next to their
    /// decoded form and hash.
    pub include_bytes: bool,
}

impl Default for JsonOptions {
    fn default() -> Self {
        Self {
            include_bytes: true,
        }
    }
}

/// Renders a decoded transaction as JSON text.
pub fn transaction(tx: &Transaction<'_>, options: &JsonOptions) -> String {
    let mut w = JsonWriter::with_capacity(tx.raw.len() * 6);
    write_transaction(&mut w, tx, options);
    w.finish()
}

/// Renders one output of a decoded transaction as JSON text.
pub fn output(tx: &Transaction<'_>, index: usize, options: &JsonOptions) -> Option<String> {
    let output = resolve_output(tx, index)?;
    let mut w = JsonWriter::with_capacity(512);
    write_output(&mut w, output, index, options);
    Some(w.finish())
}

/// The output at `index`: an ordinary output, or the collateral return, which
/// the ledger places at the index after the last ordinary output.
pub(crate) fn resolve_output<'t, 'a>(
    tx: &'t Transaction<'a>,
    index: usize,
) -> Option<&'t Output<'a>> {
    let outputs = &tx.body.outputs;
    if index < outputs.len() {
        outputs.get(index)
    } else if index == outputs.len() {
        tx.body.collateral_return.as_ref()
    } else {
        None
    }
}

fn write_transaction(w: &mut JsonWriter, tx: &Transaction<'_>, options: &JsonOptions) {
    w.begin_object();
    w.key("hash");
    w.hex(&tx.hash);
    w.key("size");
    w.number(tx.raw.len());
    if let Some(is_valid) = tx.is_valid {
        w.key("is_valid");
        w.bool(is_valid);
    }
    write_body(w, &tx.body, options);
    if let Some(witnesses) = &tx.witnesses {
        w.key("witnesses");
        write_witnesses(w, witnesses, options);
    }
    if let Some(auxiliary) = &tx.auxiliary_data {
        w.key("auxiliary_data");
        write_auxiliary_data(w, auxiliary, options);
    }
    w.end_object();
}

/// Writes the body's fields into the open transaction object.
fn write_body(w: &mut JsonWriter, body: &Body<'_>, options: &JsonOptions) {
    w.key("inputs");
    write_inputs(w, &body.inputs);

    w.key("outputs");
    w.begin_array();
    for (index, output) in body.outputs.iter().enumerate() {
        write_output(w, output, index, options);
    }
    w.end_array();

    if let Some(fee) = body.fee {
        w.key("fee");
        w.number_string(fee);
    }
    if let Some(slot) = body.validity_start {
        w.key("invalid_before");
        w.number_string(slot);
    }
    if let Some(slot) = body.ttl {
        w.key("invalid_hereafter");
        w.number_string(slot);
    }
    if let Some(certificates) = &body.certificates {
        w.key("certificates");
        w.begin_array();
        for (index, certificate) in certificates.iter().enumerate() {
            write_certificate(w, certificate, index);
        }
        w.end_array();
    }
    if let Some(withdrawals) = &body.withdrawals {
        w.key("withdrawals");
        write_account_amounts(w, withdrawals);
    }
    if let Some(update) = &body.update {
        w.key("update");
        write_update(w, update);
    }
    if let Some(hash) = &body.auxiliary_data_hash {
        w.key("auxiliary_data_hash");
        w.hex(hash);
    }
    if let Some(mint) = &body.mint {
        w.key("mint");
        w.begin_array();
        for policy in mint {
            for (name, quantity) in policy.assets.iter().filter(|(_, quantity)| *quantity != 0) {
                write_asset(w, &policy.policy_id, name, *quantity);
            }
        }
        w.end_array();
    }
    if let Some(hash) = &body.script_data_hash {
        w.key("script_data_hash");
        w.hex(hash);
    }
    if let Some(inputs) = &body.collateral_inputs {
        w.key("collateral_inputs");
        write_inputs(w, inputs);
    }
    if let Some(guards) = &body.required_signers {
        write_guards(w, guards);
    }
    if let Some(network_id) = body.network_id {
        w.key("network_id");
        w.number(network_id);
    }
    if let Some(output) = &body.collateral_return {
        w.key("collateral_return");
        write_output(w, output, body.outputs.len(), options);
    }
    if let Some(amount) = body.total_collateral {
        w.key("total_collateral");
        w.number_string(amount);
    }
    if let Some(inputs) = &body.reference_inputs {
        w.key("reference_inputs");
        write_inputs(w, inputs);
    }
    if let Some(voters) = &body.voting_procedures {
        w.key("voting_procedures");
        write_votes(w, voters);
    }
    if let Some(proposals) = &body.proposal_procedures {
        w.key("proposal_procedures");
        w.begin_array();
        for (index, proposal) in proposals.iter().enumerate() {
            write_proposal(w, proposal, index);
        }
        w.end_array();
    }
    if let Some(amount) = body.current_treasury_value {
        w.key("current_treasury_value");
        w.number_string(amount);
    }
    if let Some(amount) = body.treasury_donation {
        w.key("treasury_donation");
        w.number_string(amount);
    }
    if let Some(sub_transactions) = &body.sub_transactions {
        w.key("sub_transactions");
        w.begin_array();
        for sub_transaction in sub_transactions {
            write_transaction(w, sub_transaction, options);
        }
        w.end_array();
    }
    if let Some(guards) = &body.required_top_level_guards {
        w.key("required_top_level_guards");
        w.begin_array();
        for guard in guards {
            w.begin_object();
            w.key("credential");
            write_credential(w, &guard.credential);
            w.key("datum");
            match &guard.datum {
                Some(datum) => write_datum(w, datum, options),
                None => w.null(),
            }
            w.end_object();
        }
        w.end_array();
    }
    if let Some(deposits) = &body.direct_deposits {
        w.key("direct_deposits");
        write_account_amounts(w, deposits);
    }
    if let Some(intervals) = &body.account_balance_intervals {
        w.key("account_balance_intervals");
        write_balance_intervals(w, intervals);
    }
    if let Some(intervals) = &body.starting_account_balance_intervals {
        w.key("starting_account_balance_intervals");
        write_balance_intervals(w, intervals);
    }
    if !body.unknown_fields.is_empty() {
        w.key("unknown_fields");
        write_unknown_fields(w, &body.unknown_fields);
    }
}

fn write_unknown_fields(w: &mut JsonWriter, fields: &[(u64, &[u8])]) {
    w.begin_object();
    for (key, raw) in fields {
        w.key(itoa::Buffer::new().format(*key));
        w.hex(raw);
    }
    w.end_object();
}

fn write_inputs(w: &mut JsonWriter, inputs: &[Input<'_>]) {
    w.begin_array();
    for input in inputs {
        w.begin_object();
        w.key("tx_hash");
        w.hex(&input.tx_hash);
        w.key("index");
        w.number(input.index);
        w.end_object();
    }
    w.end_array();
}

fn write_output(w: &mut JsonWriter, output: &Output<'_>, index: usize, options: &JsonOptions) {
    // The address is given as the ledger keeps it, which is what every later
    // transaction and every chain index knows it by.
    let kept = address::ledger_form(&output.address);
    let address = Address::new(&kept);
    w.begin_object();
    w.key("index");
    w.number(index);
    w.key("address");
    w.optional_string(address.text().as_deref());
    w.key("address_hex");
    w.hex(&kept);
    if *kept != *output.address {
        w.key("address_as_written");
        w.hex(&output.address);
    }
    if let Some(credential) = address.payment_credential() {
        w.key("payment_credential");
        write_credential_parts(w, credential.is_script, credential.hash);
    }
    if let Some(credential) = address.stake_credential() {
        w.key("stake_credential");
        write_credential_parts(w, credential.is_script, credential.hash);
        w.key("stake_address");
        w.optional_string(address.stake_address().as_deref());
    }
    if let Some(pointer) = address.pointer() {
        w.key("stake_pointer");
        w.begin_object();
        w.key("slot");
        w.number(pointer.slot);
        w.key("tx_index");
        w.number(pointer.tx_index);
        w.key("certificate_index");
        w.number(pointer.certificate_index);
        w.end_object();
    }
    w.key("value");
    w.number_string(output.coin);
    let mut assets = output
        .assets
        .iter()
        .flat_map(|policy| {
            policy
                .assets
                .iter()
                .map(move |(name, quantity)| (&policy.policy_id, name, *quantity))
        })
        .filter(|(_, _, quantity)| *quantity != 0)
        .peekable();
    if assets.peek().is_some() {
        w.key("assets");
        w.begin_array();
        for (policy_id, name, quantity) in assets {
            write_asset(w, policy_id, name, quantity);
        }
        w.end_array();
    }
    match &output.datum {
        Some(Datum::Hash(hash)) => {
            w.key("datum_hash");
            w.hex(hash);
        }
        Some(Datum::Inline(datum)) => {
            w.key("datum_hash");
            w.hex(&blake2b_256(&datum.raw));
            w.key("inline_datum");
            write_datum(w, datum, options);
        }
        None => {}
    }
    if let Some(script) = &output.script_ref {
        w.key("reference_script");
        write_script(w, script, options);
    }
    w.end_object();
}

fn write_asset(w: &mut JsonWriter, policy_id: &[u8], name: &[u8], quantity: impl itoa::Integer) {
    w.begin_object();
    w.key("policy_id");
    w.hex(policy_id);
    w.key("asset_name");
    w.hex(name);
    w.key("fingerprint");
    w.optional_string(address::asset_fingerprint(policy_id, name).as_deref());
    w.key("quantity");
    w.number_string(quantity);
    w.end_object();
}

/// `{"hash": ..., "bytes": ..., "value": ...}` for Plutus data.
fn write_datum(w: &mut JsonWriter, datum: &PlutusDatum, options: &JsonOptions) {
    w.begin_object();
    w.key("hash");
    w.hex(&blake2b_256(&datum.raw));
    if options.include_bytes {
        w.key("bytes");
        w.hex(&datum.raw);
    }
    w.key("value");
    data::plutus_data(w, &datum.data);
    w.end_object();
}

fn write_script(w: &mut JsonWriter, script: &Script, options: &JsonOptions) {
    w.begin_object();
    w.key("hash");
    w.hex(&script_hash(script));
    w.key("type");
    match script {
        Script::Native { raw, script } => {
            w.string("native");
            if options.include_bytes {
                w.key("bytes");
                w.hex(raw);
            }
            w.key("json");
            data::native_script(w, script);
        }
        Script::Plutus { version, bytes } => {
            w.string(match version {
                1 => "plutus_v1",
                2 => "plutus_v2",
                3 => "plutus_v3",
                _ => "plutus_v4",
            });
            w.key("size");
            w.number(bytes.len());
            if options.include_bytes {
                w.key("bytes");
                w.hex(bytes);
            }
        }
    }
    w.end_object();
}

fn write_credential(w: &mut JsonWriter, credential: &Credential<'_>) {
    write_credential_parts(w, credential.is_script, &credential.hash);
}

fn write_credential_parts(w: &mut JsonWriter, is_script: bool, hash: &[u8]) {
    w.begin_object();
    write_credential_fields(w, is_script, hash);
    w.end_object();
}

/// Writes `type` and `hash` into the open object.
fn write_credential_fields(w: &mut JsonWriter, is_script: bool, hash: &[u8]) {
    w.key("type");
    w.string(if is_script { "script" } else { "key" });
    w.key("hash");
    w.hex(hash);
}

/// A credential that CIP-129 gives an identifier.
fn write_governance_credential(
    w: &mut JsonWriter,
    role: GovernanceRole,
    credential: &Credential<'_>,
) {
    w.begin_object();
    write_credential_fields(w, credential.is_script, &credential.hash);
    w.key("id");
    w.optional_string(
        address::governance_id(role, credential.is_script, &credential.hash).as_deref(),
    );
    w.end_object();
}

/// Writes a reward account as its text form and its bytes, under `key` and
/// `key` followed by `_hex`.
fn write_reward_account(w: &mut JsonWriter, key: &str, reward_account: &[u8]) {
    w.key(key);
    w.optional_string(Address::new(reward_account).text().as_deref());
    w.key(&format!("{key}_hex"));
    w.hex(reward_account);
}

fn write_account_amounts(w: &mut JsonWriter, entries: &[AccountAmount<'_>]) {
    w.begin_array();
    for entry in entries {
        w.begin_object();
        write_reward_account(w, "reward_account", &entry.reward_account);
        w.key("amount");
        w.number_string(entry.amount);
        w.end_object();
    }
    w.end_array();
}

fn write_balance_intervals(w: &mut JsonWriter, intervals: &[AccountBalanceInterval<'_>]) {
    w.begin_array();
    for entry in intervals {
        w.begin_object();
        match &entry.account {
            AccountRef::RewardAccount(account) => {
                write_reward_account(w, "reward_account", account)
            }
            AccountRef::Credential(credential) => {
                w.key("stake_credential");
                write_credential(w, credential);
            }
        }
        match &entry.interval {
            BalanceInterval::Exact(amount) => {
                w.key("exact");
                w.number_string(*amount);
            }
            BalanceInterval::Range { lower, upper } => {
                w.key("lower_bound");
                write_optional_amount(w, *lower);
                w.key("upper_bound");
                write_optional_amount(w, *upper);
            }
        }
        w.end_object();
    }
    w.end_array();
}

fn write_optional_amount(w: &mut JsonWriter, amount: Option<u64>) {
    match amount {
        Some(amount) => w.number_string(amount),
        None => w.null(),
    }
}

/// Field 14. A set of key hashes is written as `required_signers`, the name
/// it has had since Alonzo; the credential form that Dijkstra adds is written
/// as `guards`.
fn write_guards(w: &mut JsonWriter, guards: &[Guard<'_>]) {
    let only_key_hashes = guards
        .iter()
        .all(|guard| matches!(guard, Guard::KeyHash(_)));
    if only_key_hashes {
        w.key("required_signers");
        w.begin_array();
        for guard in guards {
            if let Guard::KeyHash(hash) = guard {
                w.hex(hash);
            }
        }
        w.end_array();
    } else {
        w.key("guards");
        w.begin_array();
        for guard in guards {
            match guard {
                Guard::KeyHash(hash) => write_credential_parts(w, false, hash),
                Guard::Credential(credential) => write_credential(w, credential),
            }
        }
        w.end_array();
    }
}

fn write_pool_id(w: &mut JsonWriter, key_hash: &[u8]) {
    w.key("pool_id");
    w.optional_string(address::pool_id(key_hash).as_deref());
    w.key("pool_id_hex");
    w.hex(key_hash);
}

fn write_drep(w: &mut JsonWriter, drep: &Drep<'_>) {
    w.begin_object();
    match drep {
        Drep::KeyHash(hash) | Drep::ScriptHash(hash) => {
            let is_script = matches!(drep, Drep::ScriptHash(_));
            write_credential_fields(w, is_script, hash);
            w.key("id");
            w.optional_string(
                address::governance_id(GovernanceRole::Drep, is_script, hash).as_deref(),
            );
        }
        Drep::AlwaysAbstain => {
            w.key("type");
            w.string("always_abstain");
        }
        Drep::AlwaysNoConfidence => {
            w.key("type");
            w.string("always_no_confidence");
        }
    }
    w.end_object();
}

fn write_anchor(w: &mut JsonWriter, anchor: &Anchor<'_>) {
    w.begin_object();
    w.key("url");
    w.string(&anchor.url);
    w.key("data_hash");
    w.hex(&anchor.data_hash);
    w.end_object();
}

fn write_optional_anchor(w: &mut JsonWriter, anchor: &Option<Anchor<'_>>) {
    match anchor {
        Some(anchor) => write_anchor(w, anchor),
        None => w.null(),
    }
}

fn write_rational(w: &mut JsonWriter, rational: &Rational) {
    w.begin_object();
    w.key("numerator");
    w.number(rational.numerator);
    w.key("denominator");
    w.number(rational.denominator);
    w.end_object();
}

fn write_certificate(w: &mut JsonWriter, certificate: &Certificate<'_>, index: usize) {
    w.begin_object();
    w.key("index");
    w.number(index);
    w.key("type");
    match certificate {
        Certificate::StakeRegistration {
            credential,
            deposit,
        } => {
            w.string("stake_registration");
            w.key("stake_credential");
            write_credential(w, credential);
            write_optional_deposit(w, *deposit);
        }
        Certificate::StakeDeregistration {
            credential,
            deposit,
        } => {
            w.string("stake_deregistration");
            w.key("stake_credential");
            write_credential(w, credential);
            write_optional_deposit(w, *deposit);
        }
        Certificate::Delegation {
            kind,
            credential,
            pool,
            drep,
            deposit,
        } => {
            w.string(match kind {
                2 => "stake_delegation",
                9 => "vote_delegation",
                10 => "stake_vote_delegation",
                11 => "stake_registration_delegation",
                12 => "vote_registration_delegation",
                _ => "stake_vote_registration_delegation",
            });
            w.key("stake_credential");
            write_credential(w, credential);
            if let Some(pool) = pool {
                write_pool_id(w, pool);
            }
            if let Some(drep) = drep {
                w.key("drep");
                write_drep(w, drep);
            }
            write_optional_deposit(w, *deposit);
        }
        Certificate::PoolRegistration(params) => {
            w.string("pool_registration");
            write_pool_params(w, params);
        }
        Certificate::PoolRetirement { pool, epoch } => {
            w.string("pool_retirement");
            write_pool_id(w, pool);
            w.key("epoch");
            w.number(*epoch);
        }
        Certificate::GenesisKeyDelegation {
            genesis_hash,
            delegate_hash,
            vrf_key_hash,
        } => {
            w.string("genesis_key_delegation");
            w.key("genesis_hash");
            w.hex(genesis_hash);
            w.key("delegate_hash");
            w.hex(delegate_hash);
            w.key("vrf_key_hash");
            w.hex(vrf_key_hash);
        }
        Certificate::MoveInstantaneousRewards { pot, target } => {
            w.string("move_instantaneous_rewards");
            w.key("pot");
            w.string(match pot {
                0 => "reserves",
                _ => "treasury",
            });
            match target {
                MirTarget::Credentials(rewards) => {
                    w.key("rewards");
                    w.begin_array();
                    for (credential, amount) in rewards {
                        w.begin_object();
                        w.key("stake_credential");
                        write_credential(w, credential);
                        w.key("amount");
                        w.number_string(*amount);
                        w.end_object();
                    }
                    w.end_array();
                }
                MirTarget::OtherPot(amount) => {
                    w.key("to_other_pot");
                    w.number_string(*amount);
                }
            }
        }
        Certificate::CommitteeAuthorization { cold, hot } => {
            w.string("committee_authorization");
            w.key("cold_credential");
            write_governance_credential(w, GovernanceRole::CommitteeCold, cold);
            w.key("hot_credential");
            write_governance_credential(w, GovernanceRole::CommitteeHot, hot);
        }
        Certificate::CommitteeResignation { cold, anchor } => {
            w.string("committee_resignation");
            w.key("cold_credential");
            write_governance_credential(w, GovernanceRole::CommitteeCold, cold);
            w.key("anchor");
            write_optional_anchor(w, anchor);
        }
        Certificate::DrepRegistration {
            credential,
            deposit,
            anchor,
        } => {
            w.string("drep_registration");
            w.key("drep_credential");
            write_governance_credential(w, GovernanceRole::Drep, credential);
            w.key("deposit");
            w.number_string(*deposit);
            w.key("anchor");
            write_optional_anchor(w, anchor);
        }
        Certificate::DrepDeregistration {
            credential,
            deposit,
        } => {
            w.string("drep_deregistration");
            w.key("drep_credential");
            write_governance_credential(w, GovernanceRole::Drep, credential);
            w.key("deposit");
            w.number_string(*deposit);
        }
        Certificate::DrepUpdate { credential, anchor } => {
            w.string("drep_update");
            w.key("drep_credential");
            write_governance_credential(w, GovernanceRole::Drep, credential);
            w.key("anchor");
            write_optional_anchor(w, anchor);
        }
        Certificate::Unknown { kind, raw } => {
            w.string("unknown");
            w.key("kind");
            w.number(*kind);
            w.key("cbor");
            w.hex(raw);
        }
    }
    w.end_object();
}

fn write_optional_deposit(w: &mut JsonWriter, deposit: Option<u64>) {
    if let Some(deposit) = deposit {
        w.key("deposit");
        w.number_string(deposit);
    }
}

/// Writes pool parameters into the open certificate object.
fn write_pool_params(w: &mut JsonWriter, params: &PoolParams<'_>) {
    write_pool_id(w, &params.operator);
    w.key("vrf_key_hash");
    w.hex(&params.vrf_key_hash);
    if let Some(bls_key) = &params.bls_key {
        w.key("bls_key");
        match bls_key {
            Some(key) => {
                w.begin_object();
                w.key("public_key");
                w.hex(&key.public_key);
                w.key("possession_proof");
                w.hex(&key.possession_proof);
                w.end_object();
            }
            None => w.null(),
        }
    }
    w.key("pledge");
    w.number_string(params.pledge);
    w.key("cost");
    w.number_string(params.cost);
    w.key("margin");
    write_rational(w, &params.margin);
    write_reward_account(w, "reward_account", &params.reward_account);
    w.key("owners");
    w.begin_array();
    for owner in &params.owners {
        w.hex(owner);
    }
    w.end_array();
    w.key("relays");
    w.begin_array();
    for relay in &params.relays {
        write_relay(w, relay);
    }
    w.end_array();
    w.key("metadata");
    match &params.metadata {
        Some(metadata) => {
            w.begin_object();
            w.key("url");
            w.string(&metadata.url);
            w.key("hash");
            w.hex(&metadata.hash);
            w.end_object();
        }
        None => w.null(),
    }
}

fn write_relay(w: &mut JsonWriter, relay: &Relay<'_>) {
    w.begin_object();
    w.key("type");
    match relay {
        Relay::SingleHostAddr { port, ipv4, ipv6 } => {
            w.string("single_host_addr");
            write_port(w, *port);
            w.key("ipv4");
            w.optional_string(ipv4.as_deref().and_then(ipv4_text).as_deref());
            w.key("ipv6");
            w.optional_string(ipv6.as_deref().and_then(ipv6_text).as_deref());
        }
        Relay::SingleHostName { port, dns_name } => {
            w.string("single_host_name");
            write_port(w, *port);
            w.key("dns_name");
            w.string(dns_name);
        }
        Relay::MultiHostName { dns_name } => {
            w.string("multi_host_name");
            w.key("dns_name");
            w.string(dns_name);
        }
    }
    w.end_object();
}

fn write_port(w: &mut JsonWriter, port: Option<u64>) {
    w.key("port");
    match port {
        Some(port) => w.number(port),
        None => w.null(),
    }
}

/// Dotted form of an IPv4 address, whose four bytes are in network order.
fn ipv4_text(bytes: &[u8]) -> Option<String> {
    let octets: [u8; 4] = bytes.try_into().ok()?;
    Some(std::net::Ipv4Addr::from(octets).to_string())
}

/// Text form of an IPv6 address.
///
/// The ledger writes the address as four 32-bit words, each in little-endian
/// byte order, so every group of four bytes is reversed to get network order.
fn ipv6_text(bytes: &[u8]) -> Option<String> {
    let mut octets: [u8; 16] = bytes.try_into().ok()?;
    for word in octets.as_chunks_mut::<4>().0 {
        word.reverse();
    }
    Some(std::net::Ipv6Addr::from(octets).to_string())
}

fn write_update(w: &mut JsonWriter, update: &Update<'_>) {
    w.begin_object();
    w.key("epoch");
    w.number(update.epoch);
    w.key("proposals");
    w.begin_array();
    for (genesis_hash, changes) in &update.proposals {
        w.begin_object();
        w.key("genesis_hash");
        w.hex(genesis_hash);
        w.key("parameters");
        params::write(w, changes);
        w.end_object();
    }
    w.end_array();
    w.end_object();
}

fn write_gov_action_id(w: &mut JsonWriter, id: &GovActionId<'_>) {
    w.begin_object();
    w.key("tx_hash");
    w.hex(&id.tx_hash);
    w.key("index");
    w.number(id.index);
    w.key("id");
    w.optional_string(address::gov_action_id(&id.tx_hash, id.index).as_deref());
    w.end_object();
}

fn write_previous_action(w: &mut JsonWriter, previous: &Option<GovActionId<'_>>) {
    w.key("previous_action");
    match previous {
        Some(id) => write_gov_action_id(w, id),
        None => w.null(),
    }
}

fn write_optional_hash(w: &mut JsonWriter, key: &str, hash: &Option<Bytes<'_>>) {
    w.key(key);
    match hash {
        Some(hash) => w.hex(hash),
        None => w.null(),
    }
}

/// One entry per vote, with its voter repeated, so that a consumer does not
/// have to walk a nested map.
fn write_votes(w: &mut JsonWriter, voters: &[VoterVotes<'_>]) {
    w.begin_array();
    for entry in voters {
        for vote in &entry.votes {
            w.begin_object();
            w.key("voter");
            write_voter(w, &entry.voter);
            w.key("gov_action");
            write_gov_action_id(w, &vote.action_id);
            w.key("vote");
            match vote.vote {
                0 => w.string("no"),
                1 => w.string("yes"),
                2 => w.string("abstain"),
                other => w.number(other),
            }
            w.key("anchor");
            write_optional_anchor(w, &vote.anchor);
            w.end_object();
        }
    }
    w.end_array();
}

fn write_voter(w: &mut JsonWriter, voter: &Voter<'_>) {
    let is_script = matches!(voter.kind, 1 | 3);
    w.begin_object();
    w.key("role");
    match voter.kind {
        0 | 1 => w.string("constitutional_committee"),
        2 | 3 => w.string("drep"),
        4 => w.string("stake_pool"),
        other => w.number(other),
    }
    write_credential_fields(w, is_script, &voter.hash);
    w.key("id");
    let id = match voter.kind {
        0 | 1 => address::governance_id(GovernanceRole::CommitteeHot, is_script, &voter.hash),
        2 | 3 => address::governance_id(GovernanceRole::Drep, is_script, &voter.hash),
        4 => address::pool_id(&voter.hash),
        _ => None,
    };
    w.optional_string(id.as_deref());
    w.end_object();
}

fn write_proposal(w: &mut JsonWriter, proposal: &Proposal<'_>, index: usize) {
    w.begin_object();
    w.key("index");
    w.number(index);
    w.key("deposit");
    w.number_string(proposal.deposit);
    write_reward_account(w, "reward_account", &proposal.reward_account);
    w.key("anchor");
    write_anchor(w, &proposal.anchor);
    w.key("action");
    write_gov_action(w, &proposal.action);
    w.end_object();
}

fn write_gov_action(w: &mut JsonWriter, action: &GovAction<'_>) {
    w.begin_object();
    w.key("type");
    match action {
        GovAction::ParameterChange {
            previous,
            changes,
            policy_hash,
        } => {
            w.string("parameter_change");
            write_previous_action(w, previous);
            w.key("parameters");
            params::write(w, changes);
            write_optional_hash(w, "policy_hash", policy_hash);
        }
        GovAction::HardForkInitiation {
            previous,
            major,
            minor,
        } => {
            w.string("hard_fork_initiation");
            write_previous_action(w, previous);
            w.key("protocol_version");
            params::write_protocol_version(w, *major, *minor);
        }
        GovAction::TreasuryWithdrawals {
            withdrawals,
            policy_hash,
        } => {
            w.string("treasury_withdrawals");
            w.key("withdrawals");
            write_account_amounts(w, withdrawals);
            write_optional_hash(w, "policy_hash", policy_hash);
        }
        GovAction::NoConfidence { previous } => {
            w.string("no_confidence");
            write_previous_action(w, previous);
        }
        GovAction::UpdateCommittee {
            previous,
            removed,
            added,
            threshold,
        } => {
            w.string("update_committee");
            write_previous_action(w, previous);
            w.key("members_to_remove");
            w.begin_array();
            for member in removed {
                write_governance_credential(w, GovernanceRole::CommitteeCold, member);
            }
            w.end_array();
            w.key("members_to_add");
            w.begin_array();
            for (member, term_end_epoch) in added {
                w.begin_object();
                w.key("cold_credential");
                write_governance_credential(w, GovernanceRole::CommitteeCold, member);
                w.key("term_end_epoch");
                w.number(*term_end_epoch);
                w.end_object();
            }
            w.end_array();
            w.key("threshold");
            write_rational(w, threshold);
        }
        GovAction::NewConstitution {
            previous,
            anchor,
            script_hash,
        } => {
            w.string("new_constitution");
            write_previous_action(w, previous);
            w.key("anchor");
            write_anchor(w, anchor);
            write_optional_hash(w, "script_hash", script_hash);
        }
        GovAction::Info => w.string("info"),
        GovAction::Unknown { kind, raw } => {
            w.string("unknown");
            w.key("kind");
            w.number(*kind);
            w.key("cbor");
            w.hex(raw);
        }
    }
    w.end_object();
}

fn write_witnesses(w: &mut JsonWriter, witnesses: &WitnessSet<'_>, options: &JsonOptions) {
    w.begin_object();
    if !witnesses.vkey_witnesses.is_empty() {
        w.key("vkey_witnesses");
        w.begin_array();
        for witness in &witnesses.vkey_witnesses {
            w.begin_object();
            w.key("key_hash");
            w.hex(&blake2b_224(&witness.vkey));
            w.key("vkey");
            w.hex(&witness.vkey);
            w.key("signature");
            w.hex(&witness.signature);
            w.end_object();
        }
        w.end_array();
    }
    if !witnesses.bootstrap_witnesses.is_empty() {
        w.key("bootstrap_witnesses");
        w.begin_array();
        for witness in &witnesses.bootstrap_witnesses {
            w.begin_object();
            w.key("public_key");
            w.hex(&witness.public_key);
            w.key("signature");
            w.hex(&witness.signature);
            w.key("chain_code");
            w.hex(&witness.chain_code);
            w.key("attributes");
            w.hex(&witness.attributes);
            w.end_object();
        }
        w.end_array();
    }
    if !witnesses.scripts.is_empty() {
        w.key("scripts");
        write_scripts(w, &witnesses.scripts, options);
    }
    if !witnesses.datums.is_empty() {
        w.key("datums");
        w.begin_array();
        for datum in &witnesses.datums {
            write_datum(w, datum, options);
        }
        w.end_array();
    }
    if !witnesses.redeemers.is_empty() {
        w.key("redeemers");
        w.begin_array();
        for redeemer in &witnesses.redeemers {
            write_redeemer(w, redeemer, options);
        }
        w.end_array();
    }
    if !witnesses.unknown_fields.is_empty() {
        w.key("unknown_fields");
        write_unknown_fields(w, &witnesses.unknown_fields);
    }
    w.end_object();
}

fn write_scripts(w: &mut JsonWriter, scripts: &[Script], options: &JsonOptions) {
    w.begin_array();
    for script in scripts {
        write_script(w, script, options);
    }
    w.end_array();
}

fn write_redeemer(w: &mut JsonWriter, redeemer: &Redeemer, options: &JsonOptions) {
    w.begin_object();
    w.key("purpose");
    match redeemer.tag {
        0 => w.string("spend"),
        1 => w.string("mint"),
        2 => w.string("certificate"),
        3 => w.string("reward"),
        4 => w.string("vote"),
        5 => w.string("proposal"),
        6 => w.string("guard"),
        other => w.number(other),
    }
    w.key("index");
    w.number(redeemer.index);
    w.key("data");
    write_datum(w, &redeemer.data, options);
    w.key("ex_units");
    params::write_ex_units(w, &redeemer.ex_units);
    w.end_object();
}

fn write_auxiliary_data(w: &mut JsonWriter, auxiliary: &AuxiliaryData<'_>, options: &JsonOptions) {
    w.begin_object();
    w.key("hash");
    w.hex(&blake2b_256(auxiliary.raw));
    if !auxiliary.metadata.is_empty() {
        w.key("metadata");
        w.begin_object();
        for (label, value) in &auxiliary.metadata {
            w.key(itoa::Buffer::new().format(*label));
            data::metadatum(w, value);
        }
        w.end_object();
    }
    if !auxiliary.scripts.is_empty() {
        w.key("scripts");
        write_scripts(w, &auxiliary.scripts, options);
    }
    w.end_object();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;
    use serde_json::{Value, json};

    /// Decodes `[body, {}, nil]` and returns its JSON.
    fn render_body(fields: Vec<(Cbor, Cbor)>) -> Value {
        let mut body = vec![
            (uint(0), array(vec![])),
            (uint(1), array(vec![])),
            (uint(2), uint(0)),
        ];
        body.extend(fields);
        let bytes = array(vec![map(body), map(vec![]), Cbor::Null]).encode();
        let tx = crate::decode(&bytes).unwrap();
        serde_json::from_str(&transaction(&tx, &JsonOptions::default())).unwrap()
    }

    /// A reward account on mainnet for the key hash of `fill`.
    fn reward_account(fill: u8) -> Vec<u8> {
        let mut account = vec![0xe1];
        account.extend([fill; 28]);
        account
    }

    fn hex_of(fill: u8, len: usize) -> String {
        format!("{fill:02x}").repeat(len)
    }

    #[test]
    fn certificates_of_the_early_eras() {
        let json = render_body(vec![(
            uint(4),
            array(vec![
                array(vec![uint(5), hash(1, 28), hash(2, 28), hash(3, 32)]),
                array(vec![
                    uint(6),
                    array(vec![
                        uint(0),
                        map(vec![
                            (key_credential(4), uint(100)),
                            (script_credential(5), int(-7)),
                        ]),
                    ]),
                ]),
                array(vec![uint(6), array(vec![uint(1), uint(900)])]),
                array(vec![uint(4), hash(6, 28), uint(250)]),
            ]),
        )]);
        assert_eq!(
            json["certificates"][0],
            json!({
                "index": 0,
                "type": "genesis_key_delegation",
                "genesis_hash": hex_of(1, 28),
                "delegate_hash": hex_of(2, 28),
                "vrf_key_hash": hex_of(3, 32),
            })
        );
        assert_eq!(
            json["certificates"][1],
            json!({
                "index": 1,
                "type": "move_instantaneous_rewards",
                "pot": "reserves",
                "rewards": [
                    {"stake_credential": {"type": "key", "hash": hex_of(4, 28)}, "amount": "100"},
                    {"stake_credential": {"type": "script", "hash": hex_of(5, 28)}, "amount": "-7"},
                ],
            })
        );
        assert_eq!(
            json["certificates"][2],
            json!({
                "index": 2,
                "type": "move_instantaneous_rewards",
                "pot": "treasury",
                "to_other_pot": "900",
            })
        );
        assert_eq!(json["certificates"][3]["type"], "pool_retirement");
        assert_eq!(json["certificates"][3]["epoch"], 250);
        assert_eq!(json["certificates"][3]["pool_id_hex"], hex_of(6, 28));
        assert!(
            json["certificates"][3]["pool_id"]
                .as_str()
                .unwrap()
                .starts_with("pool1")
        );
    }

    #[test]
    fn pool_registration_with_relays() {
        let json = render_body(vec![(
            uint(4),
            array(vec![array(vec![
                uint(3),
                hash(0x0a, 28),
                hash(0x0b, 32),
                uint(5),
                uint(6),
                tagged_rational(1, 20),
                bytes(&reward_account(0x0c)),
                array(vec![hash(0x0c, 28)]),
                array(vec![
                    array(vec![
                        uint(0),
                        uint(3001),
                        bytes(&[192, 168, 0, 1]),
                        Cbor::Null,
                    ]),
                    array(vec![uint(1), Cbor::Null, text("relay.example.org")]),
                    array(vec![uint(2), text("_srv.example.org")]),
                ]),
                Cbor::Null,
            ])]),
        )]);
        let pool = &json["certificates"][0];
        assert_eq!(pool["type"], "pool_registration");
        assert_eq!(pool["pledge"], "5");
        assert_eq!(pool["cost"], "6");
        assert_eq!(pool["margin"], json!({"numerator": 1, "denominator": 20}));
        assert_eq!(pool["owners"], json!([hex_of(0x0c, 28)]));
        assert_eq!(pool["metadata"], Value::Null);
        assert!(pool.get("bls_key").is_none());
        assert!(
            pool["reward_account"]
                .as_str()
                .unwrap()
                .starts_with("stake1")
        );
        assert_eq!(
            pool["relays"],
            json!([
                {"type": "single_host_addr", "port": 3001, "ipv4": "192.168.0.1", "ipv6": null},
                {"type": "single_host_name", "port": null, "dns_name": "relay.example.org"},
                {"type": "multi_host_name", "dns_name": "_srv.example.org"},
            ])
        );
    }

    #[test]
    fn required_signers_and_guards() {
        let json = render_body(vec![(uint(14), array(vec![hash(1, 28), hash(2, 28)]))]);
        assert_eq!(
            json["required_signers"],
            json!([hex_of(1, 28), hex_of(2, 28)])
        );
        assert!(json.get("guards").is_none());

        let json = render_body(vec![(
            uint(14),
            tagged_set(vec![key_credential(1), script_credential(2)]),
        )]);
        assert_eq!(
            json["guards"],
            json!([
                {"type": "key", "hash": hex_of(1, 28)},
                {"type": "script", "hash": hex_of(2, 28)},
            ])
        );
        assert!(json.get("required_signers").is_none());
    }

    #[test]
    fn dijkstra_account_fields() {
        let json = render_body(vec![
            (uint(25), map(vec![(bytes(&reward_account(1)), uint(250))])),
            (
                uint(26),
                map(vec![
                    (bytes(&reward_account(2)), uint(100)),
                    (bytes(&reward_account(3)), array(vec![uint(10), Cbor::Null])),
                    (script_credential(4), array(vec![Cbor::Null, uint(90)])),
                ]),
            ),
        ]);
        assert_eq!(json["direct_deposits"][0]["amount"], "250");
        assert_eq!(
            json["direct_deposits"][0]["reward_account_hex"],
            format!("e1{}", hex_of(1, 28))
        );
        let intervals = &json["account_balance_intervals"];
        assert_eq!(intervals[0]["exact"], "100");
        assert_eq!(intervals[1]["lower_bound"], "10");
        assert_eq!(intervals[1]["upper_bound"], Value::Null);
        assert_eq!(
            intervals[2],
            json!({
                "stake_credential": {"type": "script", "hash": hex_of(4, 28)},
                "lower_bound": null,
                "upper_bound": "90",
            })
        );
    }

    #[test]
    fn update_proposal_and_unknown_fields() {
        let json = render_body(vec![
            (
                uint(6),
                array(vec![
                    map(vec![(
                        hash(0x01, 28),
                        map(vec![
                            (uint(0), uint(44)),
                            (uint(8), uint(500)),
                            (uint(12), tagged_rational(1, 2)),
                            (uint(13), array(vec![uint(0)])),
                            (uint(14), array(vec![uint(3), uint(0)])),
                            (uint(700), text("later")),
                        ]),
                    )]),
                    uint(210),
                ]),
            ),
            (uint(99), uint(5)),
        ]);
        assert_eq!(
            json["update"],
            json!({
                "epoch": 210,
                "proposals": [{
                    "genesis_hash": hex_of(1, 28),
                    "parameters": {
                        "min_fee_a": "44",
                        "n_opt": 500,
                        "decentralisation": {"numerator": 1, "denominator": 2},
                        "extra_entropy": null,
                        "protocol_version": {"major": 3, "minor": 0},
                        "param_700": {"cbor": "656c61746572"},
                    },
                }],
            })
        );
        assert_eq!(json["unknown_fields"], json!({"99": "05"}));
    }

    #[test]
    fn votes_are_one_entry_per_vote() {
        let action = |fill: u8| array(vec![hash(fill, 32), uint(1)]);
        let json = render_body(vec![(
            uint(19),
            map(vec![
                (
                    array(vec![uint(4), hash(7, 28)]),
                    map(vec![
                        (action(1), array(vec![uint(1), Cbor::Null])),
                        (action(2), array(vec![uint(0), Cbor::Null])),
                    ]),
                ),
                (
                    array(vec![uint(3), hash(8, 28)]),
                    map(vec![(action(1), array(vec![uint(2), Cbor::Null]))]),
                ),
            ]),
        )]);
        let votes = json["voting_procedures"].as_array().unwrap();
        assert_eq!(votes.len(), 3);
        assert_eq!(votes[0]["voter"]["role"], "stake_pool");
        assert_eq!(votes[0]["voter"]["type"], "key");
        assert!(
            votes[0]["voter"]["id"]
                .as_str()
                .unwrap()
                .starts_with("pool1")
        );
        assert_eq!(votes[0]["vote"], "yes");
        assert_eq!(votes[1]["vote"], "no");
        assert_eq!(votes[1]["gov_action"]["tx_hash"], hex_of(2, 32));
        assert_eq!(votes[2]["voter"]["role"], "drep");
        assert_eq!(votes[2]["voter"]["type"], "script");
        assert_eq!(votes[2]["vote"], "abstain");
        assert!(
            votes[2]["gov_action"]["id"]
                .as_str()
                .unwrap()
                .starts_with("gov_action1")
        );
    }

    #[test]
    fn assets_with_a_quantity_of_zero_are_left_out() {
        let assets = map(vec![
            (
                hash(0xaa, 28),
                map(vec![(bytes(b"A"), uint(0)), (bytes(b"B"), uint(4))]),
            ),
            (hash(0xbb, 28), map(vec![(bytes(b"C"), uint(0))])),
        ]);
        let only_zero = map(vec![(hash(0xcc, 28), map(vec![(bytes(b"D"), uint(0))]))]);
        let body = map(vec![
            (uint(0), array(vec![])),
            (
                uint(1),
                array(vec![
                    array(vec![hash(0x61, 29), array(vec![uint(1), assets])]),
                    array(vec![
                        hash(0x61, 29),
                        array(vec![uint(2), only_zero.clone()]),
                    ]),
                ]),
            ),
            (uint(2), uint(0)),
            (
                uint(9),
                map(vec![(
                    hash(0xdd, 28),
                    map(vec![(bytes(b"E"), int(-1)), (bytes(b"F"), uint(0))]),
                )]),
            ),
        ]);
        let bytes = array(vec![body, map(vec![]), Cbor::Null]).encode();
        let tx = crate::decode(&bytes).unwrap();
        // The decoded model keeps the entries as written.
        assert_eq!(tx.body.outputs[0].assets[0].assets.len(), 2);
        let json: Value = serde_json::from_str(&transaction(&tx, &JsonOptions::default())).unwrap();
        let names = |assets: &Value| -> Vec<String> {
            assets
                .as_array()
                .unwrap()
                .iter()
                .map(|asset| asset["asset_name"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(names(&json["outputs"][0]["assets"]), ["42"]);
        assert_eq!(json["outputs"][0]["assets"][0]["quantity"], "4");
        // An output left with no assets has no `assets` member.
        assert!(json["outputs"][1].get("assets").is_none());
        assert_eq!(names(&json["mint"]), ["45"]);
        assert_eq!(json["mint"][0]["quantity"], "-1");
    }

    #[test]
    fn an_address_is_given_as_the_ledger_keeps_it() {
        // The pointer address of mainnet transaction 3eeb0332d7db7437..., whose
        // pointer is out of range, and an enterprise address followed by two bytes.
        let pointer = [
            &[0x41][..],
            &[0x73; 28],
            &[
                0x8d, 0xcb, 0x20, 0x95, 0xea, 0xbb, 0x49, 0xcf, 0xe8, 0xc6, 0x3d,
            ],
        ]
        .concat();
        let mut trailing = vec![0x61; 29];
        trailing.extend([0xde, 0xad]);
        let well_formed = [&[0x40][..], &[0x73; 28], &[0x81, 0x00, 0x02, 0x03]].concat();
        let body = map(vec![
            (uint(0), array(vec![])),
            (
                uint(1),
                array(vec![
                    array(vec![bytes(&pointer), uint(1)]),
                    array(vec![bytes(&trailing), uint(2)]),
                    array(vec![bytes(&well_formed), uint(3)]),
                ]),
            ),
            (uint(2), uint(0)),
        ]);
        let encoded = array(vec![body, map(vec![]), Cbor::Null]).encode();
        let tx = crate::decode(&encoded).unwrap();
        // The decoded model keeps the address as written.
        assert_eq!(tx.body.outputs[0].address.as_ref(), pointer);
        let json: Value = serde_json::from_str(&transaction(&tx, &JsonOptions::default())).unwrap();

        let output = &json["outputs"][0];
        assert_eq!(
            output["address_hex"],
            format!("41{}000000", hex_of(0x73, 28))
        );
        assert_eq!(
            output["address_as_written"],
            format!("41{}8dcb2095eabb49cfe8c63d", hex_of(0x73, 28))
        );
        assert_eq!(
            output["stake_pointer"],
            json!({"slot": 0, "tx_index": 0, "certificate_index": 0})
        );
        assert_eq!(output["payment_credential"]["hash"], hex_of(0x73, 28));
        assert!(output.get("stake_address").is_none());

        let output = &json["outputs"][1];
        assert_eq!(output["address_hex"], hex_of(0x61, 29));
        assert_eq!(
            output["address_as_written"],
            format!("{}dead", hex_of(0x61, 29))
        );
        assert!(output.get("stake_pointer").is_none());

        let output = &json["outputs"][2];
        assert_eq!(
            output["address_hex"],
            format!("40{}81000203", hex_of(0x73, 28))
        );
        assert!(output.get("address_as_written").is_none());
        assert_eq!(
            output["stake_pointer"],
            json!({"slot": 128, "tx_index": 2, "certificate_index": 3})
        );
    }

    /// The deepest nesting of arrays and objects in JSON text, counted
    /// without parsing so that no parser limit applies.
    fn nesting_of(json: &str) -> usize {
        let (mut depth, mut deepest, mut in_string, mut escaped) = (0usize, 0usize, false, false);
        for byte in json.bytes() {
            if in_string {
                match byte {
                    _ if escaped => escaped = false,
                    b'\\' => escaped = true,
                    b'"' => in_string = false,
                    _ => {}
                }
                continue;
            }
            match byte {
                b'"' => in_string = true,
                b'[' | b'{' => {
                    depth += 1;
                    deepest = deepest.max(depth);
                }
                b']' | b'}' => depth -= 1,
                _ => {}
            }
        }
        deepest
    }

    #[test]
    fn json_nesting_is_bounded() {
        // The worst case: Plutus data made of maps only, deeper than the
        // limit, as the redeemer of a sub-transaction.
        let levels = crate::MAX_NESTING_DEPTH + 100;
        let mut datum = uint(0);
        for _ in 0..levels {
            datum = map(vec![(datum, uint(1))]);
        }
        // Native scripts and metadata nested just as deep.
        let mut script = array(vec![uint(0), hash(1, 28)]);
        let mut metadatum = uint(0);
        for _ in 0..levels {
            script = array(vec![uint(1), array(vec![script])]);
            metadatum = array(vec![metadatum]);
        }
        let witnesses = map(vec![
            (uint(1), array(vec![script])),
            (
                uint(5),
                map(vec![(
                    array(vec![uint(0), uint(0)]),
                    array(vec![datum.clone(), array(vec![uint(1), uint(1)])]),
                )]),
            ),
        ]);
        let output = map(vec![
            (uint(0), hash(0x61, 29)),
            (uint(1), uint(1)),
            (uint(2), array(vec![uint(1), embedded_cbor(datum)])),
        ]);
        let sub = array(vec![
            map(vec![
                (uint(0), array(vec![])),
                (uint(1), array(vec![output])),
            ]),
            witnesses,
            map(vec![(uint(1), metadatum)]),
        ]);
        let parent = array(vec![
            map(vec![
                (uint(0), array(vec![])),
                (uint(1), array(vec![])),
                (uint(2), uint(0)),
                (uint(23), tagged_set(vec![sub])),
            ]),
            map(vec![]),
            Cbor::Null,
        ]);
        let bytes = parent.encode();
        let tx = crate::decode(&bytes).unwrap();
        let json = transaction(&tx, &JsonOptions::default());
        assert_eq!(nesting_of(&json), 8 + 3 * crate::MAX_NESTING_DEPTH);
        // What lies deeper is there as raw CBOR: the 100 maps left over.
        let raw = format!(r#"{{"cbor":"{}00{}"}}"#, "a1".repeat(100), "01".repeat(100));
        assert!(json.contains(&raw));
    }

    #[test]
    fn keys_inside_keys_are_limited() {
        // Each map is the key of the next, 200 times.
        let mut metadatum = map(vec![(text("a"), uint(0))]);
        for _ in 0..200 {
            metadatum = map(vec![(metadatum, uint(0))]);
        }
        let bytes = array(vec![
            map(vec![
                (uint(0), array(vec![])),
                (uint(1), array(vec![])),
                (uint(2), uint(0)),
            ]),
            map(vec![]),
            map(vec![(uint(1), metadatum)]),
        ])
        .encode();
        let tx = crate::decode(&bytes).unwrap();
        let json = transaction(&tx, &JsonOptions::default());
        assert!(json.len() < 8 * bytes.len(), "{} bytes", json.len());
        let parsed: Value = serde_json::from_str(&json).unwrap();
        // The keys that are followed, one inside the other, and the rest as raw CBOR.
        let mut key = parsed["auxiliary_data"]["metadata"]["1"]
            .as_object()
            .and_then(|object| object.keys().next().cloned())
            .unwrap();
        for _ in 1..crate::MAX_KEY_NESTING {
            let inner: Value = serde_json::from_str(&key).unwrap();
            key = inner.as_object().unwrap().keys().next().cloned().unwrap();
        }
        let last: Value = serde_json::from_str(&key).unwrap();
        let raw: Value =
            serde_json::from_str(last.as_object().unwrap().keys().next().unwrap()).unwrap();
        assert!(raw["cbor"].as_str().unwrap().starts_with("a1a1a1"));
    }

    #[test]
    fn output_lookup_includes_the_collateral_return() {
        let output = |coin: u64| array(vec![hash(0x61, 29), uint(coin)]);
        let body = map(vec![
            (uint(0), array(vec![])),
            (uint(1), array(vec![output(1), output(2)])),
            (uint(2), uint(0)),
            (uint(16), output(3)),
        ]);
        let bytes = array(vec![body, map(vec![]), Cbor::Bool(false), Cbor::Null]).encode();
        let options = JsonOptions::default();
        let value = |index: usize| -> Option<Value> {
            crate::output_to_json(&bytes, index, &options)
                .unwrap()
                .map(|json| serde_json::from_str(&json).unwrap())
        };
        assert_eq!(value(0).unwrap()["value"], "1");
        assert_eq!(value(1).unwrap()["index"], 1);
        // The collateral return takes the index after the last output.
        let collateral = value(2).unwrap();
        assert_eq!(collateral["value"], "3");
        assert_eq!(collateral["index"], 2);
        assert!(value(3).is_none());

        let tx: Value =
            serde_json::from_str(&crate::decode_to_json(&bytes, &options).unwrap()).unwrap();
        assert_eq!(tx["is_valid"], false);
        assert_eq!(tx["collateral_return"], collateral);
        assert_eq!(tx["outputs"][1], value(1).unwrap());
    }

    #[test]
    fn ip_addresses() {
        assert_eq!(ipv4_text(&[192, 168, 0, 1]).unwrap(), "192.168.0.1");
        assert!(ipv4_text(&[1, 2, 3]).is_none());
        // 2001:db8::1 as the ledger writes it: each 32-bit word little-endian.
        let written = [
            0xb8, 0x0d, 0x01, 0x20, 0, 0, 0, 0, 0, 0, 0, 0, 0x01, 0, 0, 0,
        ];
        assert_eq!(ipv6_text(&written).unwrap(), "2001:db8::1");
        assert!(ipv6_text(&[0; 15]).is_none());
    }
}
