# Regression vectors

Each `.json` file here is one transaction from a public network:

| Member | Content |
|---|---|
| `network` | The network the transaction is on |
| `tx_hash` | Its transaction id |
| `structures` | The structures it exercises, which is why it was chosen |
| `checked_against` | What the expected output was compared with before it was recorded |
| `cbor` | The transaction as `cardano-db-sync` stores it in `tx_cbor.bytes` |
| `expected` | The JSON the decoder produces for it |

`tests/vectors.rs` decodes every vector and requires exactly the recorded JSON.

## Where the expected output comes from

The expected JSON is the decoder's own output, recorded only for transactions where that output agreed, in every
field compared, with Koios `tx_info`. Koios reads the tables that `cardano-db-sync` fills from the Haskell
ledger's decoding of the same transaction, so the comparison is against an independent reading, not against
this decoder.

The fields compared were: transaction id, fee, validity interval, inputs, collateral and reference inputs,
outputs (address, payment credential, stake address, value, assets with fingerprint, datum hash, inline datum
bytes and value, reference script hash, type, size, bytes and JSON), collateral return, withdrawals, mint,
metadata, certificates (type and position, credentials, pool parameters with relays and metadata, DRep and
committee credentials with their CIP-129 ids, anchors, deposits), native script JSON,
Plutus script bytes, redeemers (purpose, execution units, data hash and value), votes and proposals.

Vectors were chosen from samples of each era so that every structure seen in the samples is covered by at least
one vector, preferring small transactions. Most are from mainnet; the testnet ones cover structures the mainnet
samples did not have.

Five vectors are about deep nesting. Three hold data that the decoder reads in full: an inline datum 153 levels
deep, a redeemer 83 levels deep, and an inline datum 1,002 levels deep. Two go beyond the 1,024 levels the
decoder reads, a native script on preprod (5,384 levels) and metadata on preview (16,053 levels). They pin the
behaviour at the limit, and were compared with db-sync's value down to it.

Ten vectors come from comparing every transaction of mainnet, preprod and preview, not from the samples. They
are the cases in which the ledger read a transaction differently from how it is written, and the ones db-sync
stores in a special way: a repeated input, reference input, redeemer and mint policy, two transactions that
failed phase-2 validation, metadata holding a NUL character, two pointer addresses and a native reference
script. Their `structures` begin with the name of the case, and their `checked_against` says what could and
could not be compared.

## Adding a vector

Add a file in the same form. Record `expected` only after comparing it with an independent source, and say
which in `checked_against`.
