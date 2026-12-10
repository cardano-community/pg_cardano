//! JSON form of protocol parameter updates.

use super::write_rational;
use super::writer::JsonWriter;
use crate::model::{ExUnits, ParamChange, ParamValue};

/// The name of a parameter number, across all eras.
///
/// Number 17 was the cost per UTxO word in Alonzo and is the cost per UTxO
/// byte from Babbage onwards. The transaction does not say which, so the name
/// covers both.
fn name(key: u64) -> Option<&'static str> {
    Some(match key {
        0 => "min_fee_a",
        1 => "min_fee_b",
        2 => "max_block_body_size",
        3 => "max_tx_size",
        4 => "max_block_header_size",
        5 => "key_deposit",
        6 => "pool_deposit",
        7 => "max_epoch",
        8 => "n_opt",
        9 => "pool_pledge_influence",
        10 => "expansion_rate",
        11 => "treasury_growth_rate",
        12 => "decentralisation",
        13 => "extra_entropy",
        14 => "protocol_version",
        15 => "min_utxo_value",
        16 => "min_pool_cost",
        17 => "coins_per_utxo_size",
        18 => "cost_models",
        19 => "ex_unit_prices",
        20 => "max_tx_ex_units",
        21 => "max_block_ex_units",
        22 => "max_value_size",
        23 => "collateral_percentage",
        24 => "max_collateral_inputs",
        25 => "pool_voting_thresholds",
        26 => "drep_voting_thresholds",
        27 => "min_committee_size",
        28 => "committee_term_limit",
        29 => "gov_action_validity_period",
        30 => "gov_action_deposit",
        31 => "drep_deposit",
        32 => "drep_inactivity_period",
        33 => "min_fee_ref_script_cost_per_byte",
        34 => "max_ref_script_size_per_block",
        35 => "max_ref_script_size_per_tx",
        36 => "ref_script_cost_stride",
        37 => "ref_script_cost_multiplier",
        38 => "max_pledge_leverage",
        39 => "min_pool_margin",
        40 => "leios_announcement_period_ms",
        41 => "leios_vote_period_ms",
        42 => "leios_diffusion_period_ms",
        43 => "leios_committee_size",
        44 => "leios_quorum_stake_threshold",
        45 => "max_endorser_block_references_size",
        46 => "max_endorser_block_txs_size",
        47 => "max_endorser_block_ex_units",
        48 => "max_ref_script_size_per_endorser_block",
        49 => "peras_min_candidate_block_age",
        50 => "peras_healing_factor",
        51 => "peras_certificate_boost",
        52 => "peras_target_committee_size",
        53 => "peras_bootstrap_round",
        54 => "peras_quorum_threshold_safety_margin",
        55 => "min_fee_ref_input_multi_asset_cost_per_byte",
        56 => "min_fee_ref_input_datum_cost_per_byte",
        _ => return None,
    })
}

/// Whether a parameter is a lovelace amount, which is written as a string.
fn is_lovelace(key: u64) -> bool {
    matches!(key, 0 | 1 | 5 | 6 | 15 | 16 | 17 | 30 | 31 | 55 | 56)
}

/// Writes an update as an object keyed by parameter name. A parameter this
/// decoder has no name for is keyed by `param_` and its number.
pub(super) fn write(w: &mut JsonWriter, changes: &[ParamChange<'_>]) {
    w.begin_object();
    for change in changes {
        match name(change.key) {
            Some(name) => w.key(name),
            None => w.key(&format!("param_{}", change.key)),
        }
        match &change.value {
            ParamValue::Uint(value) if is_lovelace(change.key) => w.number_string(*value),
            ParamValue::Uint(value) => w.number(*value),
            ParamValue::Rational(rational) => write_rational(w, rational),
            ParamValue::Null => w.null(),
            ParamValue::Nonce(Some(hash)) => w.hex(hash),
            ParamValue::Nonce(None) => w.null(),
            ParamValue::ProtocolVersion { major, minor } => {
                write_protocol_version(w, *major, *minor);
            }
            ParamValue::CostModels(models) => {
                w.begin_object();
                for (language, costs) in models {
                    match language {
                        0 => w.key("plutus_v1"),
                        1 => w.key("plutus_v2"),
                        2 => w.key("plutus_v3"),
                        3 => w.key("plutus_v4"),
                        other => w.key(&format!("language_{other}")),
                    }
                    w.begin_array();
                    for cost in costs {
                        w.number(*cost);
                    }
                    w.end_array();
                }
                w.end_object();
            }
            ParamValue::ExUnits(units) => write_ex_units(w, units),
            ParamValue::ExUnitPrices { memory, steps } => {
                w.begin_object();
                w.key("mem_price");
                write_rational(w, memory);
                w.key("step_price");
                write_rational(w, steps);
                w.end_object();
            }
            ParamValue::Rationals(rationals) => {
                w.begin_array();
                for rational in rationals {
                    write_rational(w, rational);
                }
                w.end_array();
            }
            ParamValue::Raw(raw) => {
                w.begin_object();
                w.key("cbor");
                w.hex(raw);
                w.end_object();
            }
        }
    }
    w.end_object();
}

pub(super) fn write_protocol_version(w: &mut JsonWriter, major: u64, minor: u64) {
    w.begin_object();
    w.key("major");
    w.number(major);
    w.key("minor");
    w.number(minor);
    w.end_object();
}

pub(super) fn write_ex_units(w: &mut JsonWriter, units: &ExUnits) {
    w.begin_object();
    w.key("mem");
    w.number(units.memory);
    w.key("steps");
    w.number(units.steps);
    w.end_object();
}
