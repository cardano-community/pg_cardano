//! The decoded form of a transaction.
//!
//! One model serves every era. Field numbers in transaction bodies, witness
//! sets and certificates were only ever added, never given a new meaning, so
//! an era is a subset of this model rather than a model of its own.
//!
//! Values are kept as they were written, and collections keep their encoded
//! order: nothing is merged or sorted. The one exception is a set that repeats
//! a member or a map that repeats a key, which old transactions do. There the
//! model holds what the ledger read, one entry for each, as
//! `decode::repeats` explains. Structures that sit
//! directly in the transaction borrow from the input. Structures that the
//! ledger wraps in a byte string (inline datums, reference scripts) and the
//! recursive data types own their content.
//!
//! Plutus data, metadata and native scripts can hold values of their own
//! kind, to any depth. Reading, writing and dropping them does not use the
//! call stack in proportion to that depth. Comparing and formatting them
//! (`==`, `{:?}`) does.

use std::borrow::Cow;

/// A byte string from the input: borrowed unless it was written in chunks.
pub type Bytes<'a> = Cow<'a, [u8]>;

/// How the transaction was wrapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Envelope {
    /// Byron: `[inputs, outputs, attributes]`, without witnesses.
    Byron,
    /// `[body, witnesses, auxiliary_data / nil]`: Shelley, Allegra and Mary,
    /// and Dijkstra transactions and sub-transactions without a validity flag.
    Plain,
    /// `[body, witnesses, is_valid, auxiliary_data / nil]`: Alonzo onwards.
    ValidityThird,
    /// `[body, witnesses, auxiliary_data / nil, is_valid]`: Dijkstra, as in a block.
    ValidityLast,
}

/// A transaction of any era.
#[derive(Debug)]
pub struct Transaction<'a> {
    /// The bytes this transaction was decoded from.
    pub raw: &'a [u8],
    /// Transaction id: Blake2b-256 of the body, or of the whole transaction for Byron.
    pub hash: [u8; 32],
    pub envelope: Envelope,
    /// The phase-2 validity flag, when the envelope carries one.
    pub is_valid: Option<bool>,
    pub body: Body<'a>,
    /// Absent for Byron, whose stored form has no witnesses.
    pub witnesses: Option<WitnessSet<'a>>,
    pub auxiliary_data: Option<AuxiliaryData<'a>>,
}

/// A transaction body. `None` means the field was not present.
#[derive(Debug, Default)]
pub struct Body<'a> {
    /// The body exactly as written; its hash is the transaction id.
    pub raw: &'a [u8],
    pub inputs: Vec<Input<'a>>,
    pub outputs: Vec<Output<'a>>,
    pub fee: Option<u64>,
    pub ttl: Option<u64>,
    pub certificates: Option<Vec<Certificate<'a>>>,
    pub withdrawals: Option<Vec<AccountAmount<'a>>>,
    /// Protocol parameter update proposal (Shelley to Babbage).
    pub update: Option<Update<'a>>,
    pub auxiliary_data_hash: Option<Bytes<'a>>,
    pub validity_start: Option<u64>,
    pub mint: Option<Vec<PolicyAssets<'a, i128>>>,
    pub script_data_hash: Option<Bytes<'a>>,
    pub collateral_inputs: Option<Vec<Input<'a>>>,
    /// Field 14: required signers, which Dijkstra widens to guards.
    pub required_signers: Option<Vec<Guard<'a>>>,
    pub network_id: Option<u64>,
    pub collateral_return: Option<Output<'a>>,
    pub total_collateral: Option<u64>,
    pub reference_inputs: Option<Vec<Input<'a>>>,
    pub voting_procedures: Option<Vec<VoterVotes<'a>>>,
    pub proposal_procedures: Option<Vec<Proposal<'a>>>,
    pub current_treasury_value: Option<u64>,
    pub treasury_donation: Option<u64>,
    pub sub_transactions: Option<Vec<Transaction<'a>>>,
    pub required_top_level_guards: Option<Vec<TopLevelGuard<'a>>>,
    pub direct_deposits: Option<Vec<AccountAmount<'a>>>,
    pub account_balance_intervals: Option<Vec<AccountBalanceInterval<'a>>>,
    pub starting_account_balance_intervals: Option<Vec<AccountBalanceInterval<'a>>>,
    /// Fields this decoder does not know, as `(field number, raw CBOR value)`.
    pub unknown_fields: Vec<(u64, &'a [u8])>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input<'a> {
    pub tx_hash: Bytes<'a>,
    pub index: u64,
}

#[derive(Debug)]
pub struct Output<'a> {
    /// Address bytes. A Byron address is its CBOR encoding in every era.
    pub address: Bytes<'a>,
    pub coin: u64,
    pub assets: Vec<PolicyAssets<'a, u64>>,
    pub datum: Option<Datum<'a>>,
    pub script_ref: Option<Script>,
}

/// The assets of one policy, in encoded order.
#[derive(Debug)]
pub struct PolicyAssets<'a, Q> {
    pub policy_id: Bytes<'a>,
    pub assets: Vec<(Bytes<'a>, Q)>,
}

#[derive(Debug)]
pub enum Datum<'a> {
    Hash(Bytes<'a>),
    Inline(PlutusDatum),
}

/// Plutus data together with the bytes it was decoded from, which its hash covers.
#[derive(Debug)]
pub struct PlutusDatum {
    pub raw: Vec<u8>,
    pub data: PlutusData,
}

/// A value that holds values of its own type.
trait Nested: Sized {
    /// Moves the values this one holds directly to `into`.
    fn take_children(&mut self, into: &mut Vec<Self>);
}

/// Empties a nested value one level at a time, for `Drop`.
///
/// Left to the compiler, dropping a value drops what it holds from inside the
/// same call, one call within the other for every level of nesting.
fn dismantle<T: Nested>(value: &mut T) {
    let mut pending = Vec::new();
    value.take_children(&mut pending);
    while let Some(mut child) = pending.pop() {
        child.take_children(&mut pending);
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum PlutusData {
    Constr {
        alternative: u64,
        fields: Vec<PlutusData>,
    },
    Map(Vec<(PlutusData, PlutusData)>),
    List(Vec<PlutusData>),
    Int(i128),
    /// An integer written as a CBOR bignum (tag 2 or 3).
    BigInt {
        negative: bool,
        /// Big-endian magnitude `n`; the value is `n`, or `-1 - n` when negative.
        magnitude: Vec<u8>,
    },
    Bytes(Vec<u8>),
    /// A list, map or constructor inside [`crate::MAX_NESTING_DEPTH`] others,
    /// kept as raw CBOR.
    Opaque(Vec<u8>),
}

impl Nested for PlutusData {
    fn take_children(&mut self, into: &mut Vec<Self>) {
        match self {
            Self::Constr { fields: items, .. } | Self::List(items) => into.append(items),
            Self::Map(entries) => {
                into.extend(entries.drain(..).flat_map(|(key, value)| [key, value]))
            }
            Self::Int(_) | Self::BigInt { .. } | Self::Bytes(_) | Self::Opaque(_) => {}
        }
    }
}

impl Drop for PlutusData {
    fn drop(&mut self) {
        dismantle(self);
    }
}

/// A script with what is needed to compute its hash.
#[derive(Debug)]
pub enum Script {
    Native {
        /// The script exactly as written.
        raw: Vec<u8>,
        script: NativeScript,
    },
    Plutus {
        /// Language version, 1 to 4.
        version: u8,
        bytes: Vec<u8>,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum NativeScript {
    Signature(Vec<u8>),
    All(Vec<NativeScript>),
    Any(Vec<NativeScript>),
    AtLeast(i128, Vec<NativeScript>),
    InvalidBefore(u64),
    InvalidHereafter(u64),
    /// Dijkstra: requires the credential among the transaction's guards.
    Guard {
        is_script: bool,
        hash: Vec<u8>,
    },
    /// A script that holds other scripts and is inside
    /// [`crate::MAX_NESTING_DEPTH`] others, kept as raw CBOR.
    Opaque(Vec<u8>),
}

impl Nested for NativeScript {
    fn take_children(&mut self, into: &mut Vec<Self>) {
        match self {
            Self::All(scripts) | Self::Any(scripts) | Self::AtLeast(_, scripts) => {
                into.append(scripts);
            }
            Self::Signature(_)
            | Self::InvalidBefore(_)
            | Self::InvalidHereafter(_)
            | Self::Guard { .. }
            | Self::Opaque(_) => {}
        }
    }
}

impl Drop for NativeScript {
    fn drop(&mut self) {
        dismantle(self);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credential<'a> {
    pub is_script: bool,
    pub hash: Bytes<'a>,
}

/// An entry of body field 14.
#[derive(Debug, PartialEq, Eq)]
pub enum Guard<'a> {
    /// A key hash: a required signer before Dijkstra.
    KeyHash(Bytes<'a>),
    Credential(Credential<'a>),
}

#[derive(Debug)]
pub struct TopLevelGuard<'a> {
    pub credential: Credential<'a>,
    pub datum: Option<PlutusDatum>,
}

/// An amount attached to a reward account: a withdrawal or a direct deposit.
#[derive(Debug)]
pub struct AccountAmount<'a> {
    pub reward_account: Bytes<'a>,
    pub amount: u64,
}

#[derive(Debug)]
pub struct AccountBalanceInterval<'a> {
    pub account: AccountRef<'a>,
    pub interval: BalanceInterval,
}

/// How a balance interval names its account. The Dijkstra specification first
/// used the stake credential and later the reward account; a network that
/// lived through the change has both forms on chain.
#[derive(Debug, PartialEq, Eq)]
pub enum AccountRef<'a> {
    RewardAccount(Bytes<'a>),
    Credential(Credential<'a>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum BalanceInterval {
    /// The balance must equal this amount.
    Exact(u64),
    /// `inclusive lower bound, exclusive upper bound`; at least one is present.
    Range {
        lower: Option<u64>,
        upper: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rational {
    pub numerator: u64,
    pub denominator: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor<'a> {
    pub url: Cow<'a, str>,
    pub data_hash: Bytes<'a>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Drep<'a> {
    KeyHash(Bytes<'a>),
    ScriptHash(Bytes<'a>),
    AlwaysAbstain,
    AlwaysNoConfidence,
}

#[derive(Debug)]
pub enum Certificate<'a> {
    StakeRegistration {
        credential: Credential<'a>,
        /// Present from Conway onwards (certificate 7).
        deposit: Option<u64>,
    },
    StakeDeregistration {
        credential: Credential<'a>,
        /// Present from Conway onwards (certificate 8).
        deposit: Option<u64>,
    },
    /// Certificates 2 and 9 to 13: delegation, optionally with registration.
    Delegation {
        /// The certificate number as written.
        kind: u64,
        credential: Credential<'a>,
        pool: Option<Bytes<'a>>,
        drep: Option<Drep<'a>>,
        /// Present when the certificate also registers the credential.
        deposit: Option<u64>,
    },
    PoolRegistration(Box<PoolParams<'a>>),
    PoolRetirement {
        pool: Bytes<'a>,
        epoch: u64,
    },
    GenesisKeyDelegation {
        genesis_hash: Bytes<'a>,
        delegate_hash: Bytes<'a>,
        vrf_key_hash: Bytes<'a>,
    },
    MoveInstantaneousRewards {
        /// 0 for the reserves, 1 for the treasury.
        pot: u64,
        target: MirTarget<'a>,
    },
    CommitteeAuthorization {
        cold: Credential<'a>,
        hot: Credential<'a>,
    },
    CommitteeResignation {
        cold: Credential<'a>,
        anchor: Option<Anchor<'a>>,
    },
    DrepRegistration {
        credential: Credential<'a>,
        deposit: u64,
        anchor: Option<Anchor<'a>>,
    },
    DrepDeregistration {
        credential: Credential<'a>,
        deposit: u64,
    },
    DrepUpdate {
        credential: Credential<'a>,
        anchor: Option<Anchor<'a>>,
    },
    /// A certificate number this decoder does not know, with the whole
    /// certificate as raw CBOR.
    Unknown {
        kind: u64,
        raw: &'a [u8],
    },
}

#[derive(Debug)]
pub enum MirTarget<'a> {
    /// Rewards per stake credential; negative amounts are possible from Alonzo.
    Credentials(Vec<(Credential<'a>, i128)>),
    /// A transfer to the other pot.
    OtherPot(u64),
}

#[derive(Debug)]
pub struct PoolParams<'a> {
    pub operator: Bytes<'a>,
    pub vrf_key_hash: Bytes<'a>,
    /// Dijkstra. The outer `None` means the position was not written at all,
    /// the inner one that it was written as nil.
    pub bls_key: Option<Option<BlsKey<'a>>>,
    pub pledge: u64,
    pub cost: u64,
    pub margin: Rational,
    pub reward_account: Bytes<'a>,
    pub owners: Vec<Bytes<'a>>,
    pub relays: Vec<Relay<'a>>,
    pub metadata: Option<PoolMetadata<'a>>,
}

#[derive(Debug)]
pub struct BlsKey<'a> {
    pub public_key: Bytes<'a>,
    pub possession_proof: Bytes<'a>,
}

#[derive(Debug)]
pub enum Relay<'a> {
    SingleHostAddr {
        port: Option<u64>,
        ipv4: Option<Bytes<'a>>,
        ipv6: Option<Bytes<'a>>,
    },
    SingleHostName {
        port: Option<u64>,
        dns_name: Cow<'a, str>,
    },
    MultiHostName {
        dns_name: Cow<'a, str>,
    },
}

#[derive(Debug)]
pub struct PoolMetadata<'a> {
    pub url: Cow<'a, str>,
    pub hash: Bytes<'a>,
}

/// A protocol parameter update proposal, as carried in body field 6.
#[derive(Debug)]
pub struct Update<'a> {
    pub proposals: Vec<(Bytes<'a>, Vec<ParamChange<'a>>)>,
    pub epoch: u64,
}

/// One entry of a protocol parameter update.
#[derive(Debug)]
pub struct ParamChange<'a> {
    /// The parameter's number in the update map.
    pub key: u64,
    pub value: ParamValue<'a>,
}

#[derive(Debug)]
pub enum ParamValue<'a> {
    Uint(u64),
    Rational(Rational),
    /// A value that may be nil, such as the Peras bootstrap round.
    Null,
    /// Extra entropy: `None` is the neutral nonce.
    Nonce(Option<Bytes<'a>>),
    ProtocolVersion {
        major: u64,
        minor: u64,
    },
    /// Cost models per language number.
    CostModels(Vec<(u64, Vec<i128>)>),
    ExUnits(ExUnits),
    ExUnitPrices {
        memory: Rational,
        steps: Rational,
    },
    /// Voting thresholds.
    Rationals(Vec<Rational>),
    /// A value whose shape this decoder does not know, as raw CBOR.
    Raw(&'a [u8]),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExUnits {
    pub memory: u64,
    pub steps: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct GovActionId<'a> {
    pub tx_hash: Bytes<'a>,
    pub index: u64,
}

#[derive(Debug)]
pub struct VoterVotes<'a> {
    pub voter: Voter<'a>,
    pub votes: Vec<Vote<'a>>,
}

#[derive(Debug)]
pub struct Voter<'a> {
    /// 0 and 1: committee hot key and script, 2 and 3: DRep key and script, 4: pool.
    pub kind: u64,
    pub hash: Bytes<'a>,
}

#[derive(Debug)]
pub struct Vote<'a> {
    pub action_id: GovActionId<'a>,
    /// 0 no, 1 yes, 2 abstain.
    pub vote: u64,
    pub anchor: Option<Anchor<'a>>,
}

#[derive(Debug)]
pub struct Proposal<'a> {
    pub deposit: u64,
    pub reward_account: Bytes<'a>,
    pub action: GovAction<'a>,
    pub anchor: Anchor<'a>,
}

#[derive(Debug)]
pub enum GovAction<'a> {
    ParameterChange {
        previous: Option<GovActionId<'a>>,
        changes: Vec<ParamChange<'a>>,
        policy_hash: Option<Bytes<'a>>,
    },
    HardForkInitiation {
        previous: Option<GovActionId<'a>>,
        major: u64,
        minor: u64,
    },
    TreasuryWithdrawals {
        withdrawals: Vec<AccountAmount<'a>>,
        policy_hash: Option<Bytes<'a>>,
    },
    NoConfidence {
        previous: Option<GovActionId<'a>>,
    },
    UpdateCommittee {
        previous: Option<GovActionId<'a>>,
        removed: Vec<Credential<'a>>,
        /// Members to add, each with the epoch its term ends.
        added: Vec<(Credential<'a>, u64)>,
        threshold: Rational,
    },
    NewConstitution {
        previous: Option<GovActionId<'a>>,
        anchor: Anchor<'a>,
        script_hash: Option<Bytes<'a>>,
    },
    Info,
    /// An action number this decoder does not know, with the whole action as raw CBOR.
    Unknown {
        kind: u64,
        raw: &'a [u8],
    },
}

#[derive(Debug, Default)]
pub struct WitnessSet<'a> {
    /// The witness set exactly as written.
    pub raw: &'a [u8],
    pub vkey_witnesses: Vec<VkeyWitness<'a>>,
    pub bootstrap_witnesses: Vec<BootstrapWitness<'a>>,
    /// Native and Plutus scripts, in field order.
    pub scripts: Vec<Script>,
    pub datums: Vec<PlutusDatum>,
    pub redeemers: Vec<Redeemer>,
    /// Fields this decoder does not know, as `(field number, raw CBOR value)`.
    pub unknown_fields: Vec<(u64, &'a [u8])>,
}

#[derive(Debug)]
pub struct VkeyWitness<'a> {
    pub vkey: Bytes<'a>,
    pub signature: Bytes<'a>,
}

#[derive(Debug)]
pub struct BootstrapWitness<'a> {
    pub public_key: Bytes<'a>,
    pub signature: Bytes<'a>,
    pub chain_code: Bytes<'a>,
    pub attributes: Bytes<'a>,
}

#[derive(Debug)]
pub struct Redeemer {
    /// 0 spend, 1 mint, 2 certificate, 3 reward, 4 vote, 5 proposal, 6 guard.
    pub tag: u64,
    pub index: u64,
    pub data: PlutusDatum,
    pub ex_units: ExUnits,
}

#[derive(Debug, Default)]
pub struct AuxiliaryData<'a> {
    /// The auxiliary data exactly as written; its hash is the auxiliary data hash.
    pub raw: &'a [u8],
    /// Metadata entries by label, in encoded order.
    pub metadata: Vec<(u64, Metadatum)>,
    pub scripts: Vec<Script>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Metadatum {
    Int(i128),
    Bytes(Vec<u8>),
    Text(String),
    List(Vec<Metadatum>),
    Map(Vec<(Metadatum, Metadatum)>),
    /// A list or map kept as raw CBOR: one inside
    /// [`crate::MAX_NESTING_DEPTH`] others, or one that is a map key inside
    /// [`crate::MAX_KEY_NESTING`] other keys.
    Opaque(Vec<u8>),
}

impl Nested for Metadatum {
    fn take_children(&mut self, into: &mut Vec<Self>) {
        match self {
            Self::List(items) => into.append(items),
            Self::Map(entries) => {
                into.extend(entries.drain(..).flat_map(|(key, value)| [key, value]))
            }
            Self::Int(_) | Self::Bytes(_) | Self::Text(_) | Self::Opaque(_) => {}
        }
    }
}

impl Drop for Metadatum {
    fn drop(&mut self) {
        dismantle(self);
    }
}
