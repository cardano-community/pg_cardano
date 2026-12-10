# cardano-tx-decoder

Decodes a Cardano transaction from CBOR, for every era from Byron to Dijkstra, into a typed model or into JSON.
It is the library behind the `cardano.tx_*` functions of `pg_cardano`, and has no PostgreSQL dependency of its own.

* [What it accepts](#what-it-accepts)
* [How the eras are told apart](#how-the-eras-are-told-apart)
* [JSON reference](#json-reference)
* [Limits](#limits)
* [Command line tool](#command-line-tool)
* [How it is tested](#how-it-is-tested)

## What it accepts

One transaction, in any of these forms:

| Era | Form |
|---|---|
| Byron | `[inputs, outputs, attributes]`, as db-sync stores it, without witnesses |
| Shelley, Allegra, Mary | `[body, witnesses, auxiliary_data / nil]` |
| Alonzo, Babbage, Conway | `[body, witnesses, is_valid, auxiliary_data / nil]` |
| Dijkstra | `[body, witnesses, auxiliary_data / nil]`, the same with `true` in third place, or `[body, witnesses, auxiliary_data / nil, is_valid]` as in a block |
| Dijkstra sub-transaction | `[body, witnesses, auxiliary_data / nil]` |

The input is taken to be a transaction that a ledger has accepted. The decoder checks structure, not validity:
it does not verify signatures, hashes, sizes or balances. It is lenient where the ledger is. It accepts
indefinite lengths, byte and text strings written in chunks, integers that are not in their shortest form,
and sets with or without tag 258.

## How the eras are told apart

No era is passed in. Field numbers in transaction bodies, witness sets, certificates and protocol parameter
updates were only ever added between eras, never given a new meaning, so one decoder reads them all. Where a
form did change, the old and the new form differ in their CBOR type:

* a Byron transaction starts with an array, a later one with a map;
* an output is an array (Shelley to Alonzo) or a map (Babbage onwards);
* redeemers are an array (Alonzo onwards) or a map (Conway onwards);
* auxiliary data is a map (Shelley), an array (Allegra) or a tagged map (Alonzo onwards);
* body field 14 holds key hashes (required signers) or, from Dijkstra, credentials (guards);
* the validity flag is found by where the boolean sits in the envelope.

Two things cannot be read from the bytes. A Dijkstra transaction stored without its validity flag does not say
whether it passed script validation. And protocol parameter 17 was the cost per UTxO word in Alonzo and is the
cost per UTxO byte since Babbage; it is reported as `coins_per_utxo_size` for both.

## JSON reference

Conventions:

* Bytes are lower-case hexadecimal strings.
* Lovelace amounts, token quantities and slot bounds are strings. Other integers are JSON numbers, of any size.
* A field the transaction does not have is left out. `null` stands for a value the transaction wrote as nil.
* Collections keep the order they were written in.
* Text forms are Bech32, except Byron addresses, which are Base58. A text form that cannot be produced is `null`.

### Transaction

| Field | Type | Content |
|---|---|---|
| `hash` | string | Transaction id: Blake2b-256 of the body, or of the whole transaction for Byron |
| `size` | number | Length of the decoded bytes |
| `is_valid` | boolean | Phase-2 validity flag, when the envelope carries one |
| `inputs` | array | `{tx_hash, index}` |
| `outputs` | array | [Outputs](#output) |
| `fee` | string | |
| `invalid_before` | string | First slot in which the transaction is valid (body field 8) |
| `invalid_hereafter` | string | First slot in which it is no longer valid (body field 3) |
| `certificates` | array | [Certificates](#certificate) |
| `withdrawals` | array | `{reward_account, reward_account_hex, amount}` |
| `update` | object | Shelley to Babbage: `{epoch, proposals: [{genesis_hash, parameters}]}`, see [parameters](#protocol-parameters) |
| `auxiliary_data_hash` | string | As written in the body |
| `mint` | array | `{policy_id, asset_name, fingerprint, quantity}`; a negative quantity burns |
| `script_data_hash` | string | |
| `collateral_inputs` | array | `{tx_hash, index}` |
| `required_signers` | array | Key hashes (body field 14) |
| `guards` | array | Dijkstra: `{type, hash}`, when body field 14 holds credentials |
| `network_id` | number | |
| `collateral_return` | object | An [output](#output); its `index` is the number of ordinary outputs |
| `total_collateral` | string | |
| `reference_inputs` | array | `{tx_hash, index}` |
| `voting_procedures` | array | [Votes](#vote), one entry per vote |
| `proposal_procedures` | array | [Proposals](#proposal) |
| `current_treasury_value` | string | |
| `treasury_donation` | string | |
| `sub_transactions` | array | Dijkstra: transactions in this same form |
| `required_top_level_guards` | array | Dijkstra: `{credential: {type, hash}, datum}` with a [datum](#datum) or `null` |
| `direct_deposits` | array | Dijkstra: `{reward_account, reward_account_hex, amount}` |
| `account_balance_intervals` | array | Dijkstra: an account and either `exact`, or `lower_bound` (inclusive) and `upper_bound` (exclusive), each a string or `null` |
| `starting_account_balance_intervals` | array | As `account_balance_intervals` |
| `unknown_fields` | object | Body fields this version does not know: field number to raw CBOR |
| `witnesses` | object | [Witnesses](#witnesses); absent for Byron |
| `auxiliary_data` | object | [Auxiliary data](#auxiliary-data) |

An account in a balance interval is `reward_account` and `reward_account_hex`, or `stake_credential` for the
credential form of earlier Dijkstra revisions.

### Output

| Field | Type | Content |
|---|---|---|
| `index` | number | Position among the outputs |
| `address` | string | Text form |
| `address_hex` | string | Address bytes, [as the ledger keeps them](#where-the-output-follows-the-ledger) |
| `address_as_written` | string | The bytes written in the transaction, when the ledger keeps the address differently |
| `payment_credential` | object | `{type, hash}` with type `key` or `script`; base, pointer and enterprise addresses |
| `stake_credential` | object | `{type, hash}`; base addresses |
| `stake_address` | string | Reward account of the stake credential; base addresses |
| `stake_pointer` | object | `{slot, tx_index, certificate_index}`; pointer addresses. Finding the stake credential it points to takes the chain |
| `value` | string | Lovelace |
| `assets` | array | `{policy_id, asset_name, fingerprint, quantity}`; `fingerprint` is the CIP-14 form |
| `datum_hash` | string | The hash the output carries, or the hash of its inline datum |
| `inline_datum` | object | A [datum](#datum) |
| `reference_script` | object | A [script](#script) |

### Datum

`{hash, bytes, value}`: the Blake2b-256 hash of the datum's bytes, the bytes, and the data in the detailed
schema that `cardano-cli` and db-sync use: `{"constructor": n, "fields": [...]}`, `{"map": [{"k": ..., "v": ...}]}`,
`{"list": [...]}`, `{"int": n}` or `{"bytes": "<hex>"}`.

### Script

| Field | Type | Content |
|---|---|---|
| `hash` | string | Script hash |
| `type` | string | `native`, `plutus_v1`, `plutus_v2`, `plutus_v3` or `plutus_v4` |
| `bytes` | string | The script |
| `size` | number | Plutus: length of the script in bytes |
| `json` | object | Native: the script in the file format of `cardano-cli`, with the types `sig`, `all`, `any`, `atLeast`, `after`, `before` and, from Dijkstra, `guard` |

### Certificate

Every certificate has `index`, its position in the transaction, and `type`:

| `type` | Certificate numbers | Other fields |
|---|---|---|
| `stake_registration` | 0, 7 | `stake_credential`, `deposit` (7 only) |
| `stake_deregistration` | 1, 8 | `stake_credential`, `deposit` (8 only) |
| `stake_delegation` | 2 | `stake_credential`, `pool_id`, `pool_id_hex` |
| `pool_registration` | 3 | `pool_id`, `pool_id_hex`, `vrf_key_hash`, `bls_key` (Dijkstra: `{public_key, possession_proof}` or `null`), `pledge`, `cost`, `margin`, `reward_account`, `reward_account_hex`, `owners`, `relays`, `metadata` (`{url, hash}` or `null`) |
| `pool_retirement` | 4 | `pool_id`, `pool_id_hex`, `epoch` |
| `genesis_key_delegation` | 5 | `genesis_hash`, `delegate_hash`, `vrf_key_hash` |
| `move_instantaneous_rewards` | 6 | `pot` (`reserves` or `treasury`), and `rewards` (`[{stake_credential, amount}]`) or `to_other_pot` |
| `vote_delegation` | 9 | `stake_credential`, `drep` |
| `stake_vote_delegation` | 10 | `stake_credential`, `pool_id`, `pool_id_hex`, `drep` |
| `stake_registration_delegation` | 11 | `stake_credential`, `pool_id`, `pool_id_hex`, `deposit` |
| `vote_registration_delegation` | 12 | `stake_credential`, `drep`, `deposit` |
| `stake_vote_registration_delegation` | 13 | `stake_credential`, `pool_id`, `pool_id_hex`, `drep`, `deposit` |
| `committee_authorization` | 14 | `cold_credential`, `hot_credential` |
| `committee_resignation` | 15 | `cold_credential`, `anchor` |
| `drep_registration` | 16 | `drep_credential`, `deposit`, `anchor` |
| `drep_deregistration` | 17 | `drep_credential`, `deposit` |
| `drep_update` | 18 | `drep_credential`, `anchor` |
| `unknown` | any other | `kind` (the number) and `cbor` (the certificate) |

A `drep` is `{type, hash, id}` with type `key` or `script`, or `{type}` with `always_abstain` or
`always_no_confidence`. Committee and DRep credentials are `{type, hash, id}`. Each `id` is the CIP-129 form.
An `anchor` is `{url, data_hash}` or `null`. A rational such as `margin` is `{numerator, denominator}`.

A relay is `{type: "single_host_addr", port, ipv4, ipv6}`, `{type: "single_host_name", port, dns_name}` or
`{type: "multi_host_name", dns_name}`.

### Vote

`{voter, gov_action, vote, anchor}`, where `voter` is `{role, type, hash, id}` with role
`constitutional_committee`, `drep` or `stake_pool`; `gov_action` is `{tx_hash, index, id}`; and `vote` is
`yes`, `no` or `abstain`.

### Proposal

`{index, deposit, reward_account, reward_account_hex, anchor, action}`. The `action` has a `type`:

| `type` | Other fields |
|---|---|
| `parameter_change` | `previous_action`, `parameters`, `policy_hash` |
| `hard_fork_initiation` | `previous_action`, `protocol_version` (`{major, minor}`) |
| `treasury_withdrawals` | `withdrawals`, `policy_hash` |
| `no_confidence` | `previous_action` |
| `update_committee` | `previous_action`, `members_to_remove`, `members_to_add` (`[{cold_credential, term_end_epoch}]`), `threshold` |
| `new_constitution` | `previous_action`, `anchor`, `script_hash` |
| `info` | |
| `unknown` | `kind` and `cbor` |

`previous_action` is `{tx_hash, index, id}` or `null`.

### Protocol parameters

An object keyed by parameter name, with only the parameters the update sets. Lovelace amounts are strings,
rationals are `{numerator, denominator}`, execution units are `{mem, steps}`, `protocol_version` is
`{major, minor}`, `cost_models` is an object of integer arrays keyed by `plutus_v1` to `plutus_v4`, and
`extra_entropy` is a hash or `null`. A parameter this version has no name for is keyed `param_<number>`, and a
value in a shape it does not expect is `{"cbor": "<hex>"}`. The names are listed in `src/json/params.rs`.

### Witnesses

| Field | Type | Content |
|---|---|---|
| `vkey_witnesses` | array | `{key_hash, vkey, signature}`; `key_hash` is the Blake2b-224 hash of the key |
| `bootstrap_witnesses` | array | `{public_key, signature, chain_code, attributes}` |
| `scripts` | array | [Scripts](#script) |
| `datums` | array | [Datums](#datum) |
| `redeemers` | array | `{purpose, index, data, ex_units}` with purpose `spend`, `mint`, `certificate`, `reward`, `vote`, `proposal` or `guard`, `data` a [datum](#datum) and `ex_units` `{mem, steps}` |
| `unknown_fields` | object | Witness set fields this version does not know |

### Auxiliary data

| Field | Type | Content |
|---|---|---|
| `hash` | string | Blake2b-256 of the auxiliary data as written |
| `metadata` | object | Metadata by label |
| `scripts` | array | [Scripts](#script) |

Metadata is in the "no schema" form that `cardano-cli` and db-sync use: integers are numbers, text is strings,
byte strings are strings of hexadecimal digits after `0x`, lists are arrays and maps are objects. A map key that
is not text is written as a string: an integer in decimal, bytes as above, a list or map as its own JSON text.

## Limits

* Plutus data, metadata and native scripts are read 1,024 levels deep (`MAX_NESTING_DEPTH`). A list, map or
  constructor inside 1,024 others is returned as `{"cbor": "<hex>"}`, and so is a native script that holds other
  scripts (`{"type": "cbor", "cbor": "<hex>"}`). Integers and strings are read at any depth. Hashes are taken
  over the original bytes and are not affected.

  The limit is not there for the decoder, which keeps no level on the call stack and reads 20,000 levels on a
  256 KB stack. It is there for whoever reads the JSON: PostgreSQL parses about 16,000 levels with its default
  `max_stack_depth`, and one level of Plutus data is up to three levels of JSON. With the limit, a transaction's
  JSON never nests more than 3,080 levels. Many JSON parsers have a lower limit of their own, which has to be
  raised for such values: `serde_json` stops at 128 levels by default, and Python's `json` at one thousand or a
  few thousand, depending on the version.

  Nothing on mainnet nests deeper than 1,024 levels. On preprod and preview, data that looks like real use
  nests up to 153 levels (datums on preview), and only transactions made to test the limits go beyond 1,024:
  metadata 4,000 and 16,053 levels deep on preview, and a native script 5,384 levels deep on preprod.
* In metadata, a list or map used as a map key is written as its own JSON text. Four such keys inside one
  another are written out (`MAX_KEY_NESTING`); a list or map that is a key inside four others is returned as
  the JSON text of `{"cbor": "<hex>"}`.
* The NUL character is removed from text, because PostgreSQL cannot store it in `jsonb`.
* Integers are written exactly, however large. A Plutus integer on preview has 36,124 digits. PostgreSQL's
  `jsonb` holds such a number, but some JSON parsers limit the length of a number: Python refuses more than
  4,300 digits unless `sys.set_int_max_str_digits` raises the limit.
* A metadata map nested inside a label may repeat a key, and the JSON object then repeats it too. PostgreSQL's
  `jsonb` keeps the last one, as `cardano-db-sync` does.

## Where the output follows the ledger

In its first years the ledger accepted transactions that it reads differently from how they are written. It
refuses such transactions now, but the old ones are on the chain, and what they did is what the ledger read.
The decoder returns that reading, so that its output agrees with the chain state and with
`cardano-db-sync`. Each case below was found by comparing every transaction of mainnet, preprod and preview,
and has a regression vector.

* **A set that repeats a member** (until protocol version 9). The member counts once. This applies to inputs,
  collateral inputs, reference inputs, required signers, pool owners, key witnesses, bootstrap witnesses,
  witness scripts and witness datums. A transaction that writes an input twice spends it once.
* **A map that repeats a key** (until protocol version 9). The key has the value written last. This applies to
  the policies and the asset names of `mint` and of output values, to withdrawals, to redeemers (by purpose
  and index), to metadata labels and to instantaneous rewards. A transaction that writes one policy twice in
  `mint` mints only what the second entry names.
* **An asset with a quantity of zero** (until Conway) is left out of outputs and of `mint`.
* **An address followed by more bytes** (until protocol version 7). The ledger keeps the address and drops the
  rest.
* **A pointer address whose pointer is out of range or longer than needed** (until protocol version 9). The
  ledger takes a pointer whose slot does not fit 32 bits, or whose transaction or certificate index does not
  fit 16 bits, to be the pointer (0, 0, 0), and keeps every pointer in its shortest form.

For the two address cases `address` and `address_hex` give the address as the ledger keeps it, and
`address_as_written` gives the bytes of the transaction. The decoded model (`Output::address`) holds the
bytes as written; `address::ledger_form` converts them. The model also keeps zero quantities. Repeated
members and keys are resolved while decoding, so the model never holds them.

A transaction whose `is_valid` is `false` failed phase-2 validation. It is returned as written, but on the
chain it only spent its collateral inputs and created its collateral return, if it has one. Nothing else in
it took effect.

## Command line tool

`cardano-tx-decode` reads transactions as hexadecimal CBOR, one per line on standard input or one per argument,
and prints one line of JSON for each. `--hash` prints only the transaction id; `--no-bytes` leaves out the bytes
of scripts, datums and redeemers. A transaction that cannot be decoded prints `{"error": "..."}` and makes the
exit status 1.

```bash
cargo run --release -p cardano-tx-decoder -- 83a3008001800200a0f6
```

## How it is tested

```bash
cargo test -p cardano-tx-decoder
```

* **Unit tests** cover the CBOR reader with the examples of RFC 8949, addresses with the vectors of CIP-19, asset
  fingerprints with those of CIP-14, and each nested data type including its limits.
* **Deep nesting** (`tests/nesting.rs`): Plutus data, metadata and native scripts nested 20,000 levels deep are
  decoded, written and dropped on a thread with a 256 KB stack.
* **Regression vectors** in `tests/vectors` are transactions from public networks, chosen so that together they
  cover every structure seen, with the JSON this decoder produced when that output was checked field by field
  against db-sync's reading of the same transaction. See `tests/vectors/README.md`.
* **Robustness**: every prefix of a vector and every single-byte corruption of it is decoded, and must return
  without a panic.

Beyond what runs in this repository, release 0.1.0 was checked against two external sources.

### Every transaction of mainnet, preprod and preview, against db-sync

On 6 and 7 December 2026 every transaction in a `cardano-db-sync` database of each network was decoded from the
bytes db-sync keeps in `tx_cbor` and compared with db-sync's own reading of it: the columns of its `tx` table,
and every field of Koios `tx_info`, which is built from the tables db-sync fills from the Haskell ledger's
decoding. `tests/vectors/README.md` lists the fields.

| Network | db-sync  | Transactions | Values compared | Differences |
| ------- | -------- | -----------: | --------------: | ----------: |
| mainnet | 13.7.2.1 |  127,912,160 |   6,692,741,046 |           0 |
| preprod | 13.7.1.0 |    7,995,407 |     465,458,474 |           0 |
| preview | 13.7.0.5 |    7,152,464 |     446,351,634 |           0 |

A value is one field of one thing: the fee of a transaction, the address of an output, the redeemers of a
transaction. No transaction failed to decode. The mainnet transactions are from every era up to Conway:
2,400,911 from Byron, 10,514,195 from Shelley to Mary, and 114,997,054 from Alonzo on.

Where db-sync stores something other than what the transaction says, or nothing, the comparison did this:

* A transaction that failed phase-2 validation (317 on mainnet, 2,471 on preprod, 246 on preview) is stored by
  db-sync as what it did on the chain. It was compared in that form: its collateral inputs as the inputs, and
  its collateral return as the only output.
* The stake address of an output to a pointer address (6,367, 33 and 68 outputs) was not compared. db-sync
  looks the pointer up on the chain, which a decoder cannot do.
* db-sync keeps no JSON for a metadata label when the JSON would hold the characters `\u000`: the label has a
  NUL character, another control character that JSON writes that way, or those characters as text. Such a
  label (3,592 on mainnet, 58 on each of the other two) was only checked to be present.
* A Byron transaction does not state its fee, so the decoder returns none and there was nothing to compare.
* Three values nest deeper than 1,024 levels, the ones named under [Limits](#limits). They were compared down
  to the limit.
* Native scripts were compared as JSON, because db-sync does not keep their bytes.
* The entries of a network's genesis block (14,505 on mainnet, eight on each of the other two) have no bytes
  and are not transactions.

`tx_info` does not return the protocol parameter updates of the eras before Conway. All protocol parameter
proposals, in updates and in governance actions, were therefore compared with db-sync's `param_proposal` table:
634 proposals in 162 transactions, 2,664 values, all equal.

### The Cardano CBOR dataset

`r2rationality/cardano-cbor-dataset` is generated from the ledger's CDDL and sorted by the Haskell decoder. All
205 valid Conway and Dijkstra transaction samples decode, and none of the 1,011 invalid ones makes the decoder
panic. The decoder accepts some of the invalid ones: it reads what a ledger accepted and does not validate.

### What has not been checked

Dijkstra values against a db-sync instance. None of the three networks has reached the Dijkstra era.
