# Contents

* [Contents](#contents)
  * [About this project](#about-this-project)
* [Installing Pre-built Binaries](#installing-pre-built-binaries)
* [Building from sources](#building-from-sources)
  * [0. Requirements](#0-requirements)
  * [1. Install Rust](#1-install-rust)
  * [2. Clone the Repository and install dependencies](#2-clone-the-repository-and-install-dependencies)
  * [3. Test the Extension (OPTIONAL)](#3-test-the-extension-optional)
  * [4. Build and Install the Extension](#4-build-and-install-the-extension)
* [Using the Extension](#using-the-extension)
  * [Create the Extension in PostgreSQL](#create-the-extension-in-postgresql)
  * [Examples](#examples)
    * [Base58 Encoding and Decoding](#base58-encoding-and-decoding)
    * [Bech32 Encoding and Decoding](#bech32-encoding-and-decoding)
    * [CBOR Encoding and Decoding (simple)](#cbor-encoding-and-decoding-simple)
    * [CBOR Encoding and Decoding (extended)](#cbor-encoding-and-decoding-extended)
    * [Transaction Decoding](#transaction-decoding)
    * [Blake2b Hashing](#blake2b-hashing)
    * [Ed25519 Signing and Verification](#ed25519-signing-and-verification)
    * [dRep View ID Builders](#drep-view-id-builders)
    * [Asset Name Conversion](#asset-name-conversion)
    * [Shelley Address Utilities](#shelley-address-utilities)
    * [CIP-88](#cip-88)

## About this project

This extension is an attempt to create a Swiss Army knife for simplifying the work with binary data in **Cardano db-sync**, as well as automating some processes.

It is written in **Rust**, which ensures high security and excellent performance.

The extension is designed to handle unforeseen errors gracefully, without causing any disruptions in the database's operation. All errors are safely propagated as PostgreSQL-level error messages.

This extension is developed with the support of the 💜 **Medusa Development Support [MDS]** 💜 stake pool .


# Installing Pre-built Binaries

1. Download the latest version from the releases page.
2. Unpack the `.tar.gz` archive.
3. Navigate to the unpacked directory and run:
    ```bash
    ./install.sh
    ```
   If several PostgreSQL servers are installed, select the target by menu number. 
   A single installation is selected automatically. 

   To specify a major version without the selection menu, run `./install.sh --pg-version 17`.
   Run `./install.sh --help` for all options.
4. If you want to remove the extension, run:
    ```bash
    ./uninstall.sh
    ```
   from the same directory, of course.

Then jump to the [Using paragraph](#using-the-extension)!

# Building from sources

## 0. Requirements

To use this extension, you will need the following:

- **Operating System:** Linux (Debian-based or RHEL-based distributions recommended)
- **PostgreSQL Version:** 15 through 19
- **Dependencies:**
    - For Debian-based systems:
      ```bash
      sudo apt update && sudo apt install libclang-dev clang git curl build-essential libreadline-dev zlib1g-dev flex bison libxml2-dev libxslt-dev libssl-dev libxml2-utils xsltproc ccache pkg-config
      ```           
    - For RHEL-based systems:
      ```bash
      sudo yum makecache && sudo yum install clang clang-devel git curl bison-devel readline-devel zlib-devel openssl-devel wget ccache && sudo yum groupinstall -y 'Development Tools'
      ```

Make sure that all required dependencies are installed before proceeding with the installation of the extension.

## 1. Install Rust

Ensure that Rust is installed on your system. Use the following command to install Rust:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

## 2. Clone the Repository and install dependencies

```bash
git clone https://github.com/cardano-community/pg_cardano.git
cd pg_cardano
cargo install cargo-pgrx --version 0.20.1 --locked
cargo pgrx init \
  --configure-flag=--disable-cassert \
  --configure-flag=--disable-debug \
  --configure-flag="CPPFLAGS=${CPPFLAGS:-}"
```

PostgreSQL 18 is the default Cargo feature. To use an existing PostgreSQL 19 installation, run `cargo pgrx init --pg19 /path/to/pg_config` with the path to its pg_config binary.

Or, you can just leave it as is.

## 3. Test the Extension (OPTIONAL)

Inside the project directory run tests to be sure if everything is fine:
```bash
cargo build && cargo test --package pg_cardano --lib tests
```

Optionally, you can check the extension in a sandboxed PostgreSQL instance with:
```bash
cargo pgrx run
```
remember - you still have to activate the extension manually, see ["Using the Extension"](#using-the-extension)

## 4. Build and Install the Extension

Then build the extension using the following command:
```bash
cargo pgrx package
```
If it fails, check if PostgreSQL is installed.

Then you can install it right to your database:
```bash
cargo pgrx install --no-default-features --release --sudo
```

You are awesome!

# Using the Extension
## Create the Extension in PostgreSQL

In order to use it, you need to create it in your PostgreSQL database:
```sql
CREATE EXTENSION pg_cardano;
```

If you already have it installed and want to update to a new version, you can update it with:
```sql
ALTER EXTENSION pg_cardano UPDATE;
```

You can also remove it (along with any dependent objects) with:
```sql
DROP EXTENSION pg_cardano CASCADE;
```

If you see errors during an update or reinstallation, try restarting your PostgreSQL server — it's fine :)

## Examples

After creating the extension, you can use the various cryptographic and utility functions it provides. Below are examples of how to use these functions.

### **Base58 Encoding and Decoding**

You can encode a string of bytes into Base58 or decode a Base58-encoded string back to bytes.

- **Encode to Base58:**

```sql
SELECT cardano.base58_encode('Cardano'::bytea);  
-- Returns '3Z6ioYHE3x'
```

- **Decode from Base58:**

```sql
SELECT cardano.base58_decode('3Z6ioYHE3x');  
-- Returns '\x43617264616e6f' (hex for 'Cardano')
```
---
### **Bech32 Encoding and Decoding**

You can encode data using Bech32 with a custom human-readable prefix (HRP) or decode Bech32-encoded strings.

- **Encode to Bech32:**

```sql
SELECT cardano.bech32_encode(
        'ada', --prefix
        'is amazing'::bytea --data
);  
-- Returns 'ada1d9ejqctdv9axjmn8dypl4d'
```

- **Decode Bech32 prefix:**

```sql
SELECT cardano.bech32_decode_prefix('ada1d9ejqctdv9axjmn8dypl4d');  
-- Returns 'ada'
```

- **Decode Bech32 data:**

```sql
SELECT cardano.bech32_decode_data('ada1d9ejqctdv9axjmn8dypl4d');  
-- Returns '\x697320616d617a696e67' (hex for 'is amazing')
```
---
### **CBOR Encoding and Decoding (simple)**

Encode JSONB data into CBOR format or decode CBOR back to JSONB.  
Quick and lightweight encoding/decoding suitable for most basic tasks, but not 100% compatible with CBOR due to JSON limitations.  
It does not support non-string and non-numeric keys, irreversibly removes null bytes from strings (as PostgreSQL cannot handle them), does not support CBOR tags,  
and lacks complete support for working with `map`. CBOR decoded and then re-encoded using this method will, in most cases, differ from the original version.

However, these functions are sufficient for the majority of tasks related to working with Cardano.

If you require **full CBOR support** in JSON and the ability to parse/assemble complex structures of any kind, proceed to [CBOR Encoding and Decoding (extended)](#cbor-encoding-and-decoding-extended).

- **Decode CBOR to simple JSONB:**
  If fields contain `bytes` values, they will be represented as plain hex-like strings.   
  >Please note that **_JSONB sorts its fields_** for internal optimizations.
```sql
SELECT cardano.cbor_decode_jsonb('\xa3636164616b697320616d617a696e672165627974657344deadbeef6776657273696f6ef93c00');  
-- Returns '{"ada": "is amazing!", "bytes": "deadbeef", "version": 1.0}'
```

- **Decode CBOR to JSONB with bytearrays:**  
  If fields contain `bytes` values, they will be represented as plain hex-like strings prefixed with `\\x`, so you can use them as `bytea`.
  >Please note that **_JSONB sorts its fields_** for internal optimizations.
```sql
SELECT cardano.cbor_decode_jsonb_hex2bytea('\xa3636164616b697320616d617a696e672165627974657344deadbeef6776657273696f6ef93c00');  
-- Returns '{"ada": "is amazing!", "bytes": "\\xdeadbeef", "version": 1.0}'
```

- **Encode JSONB to CBOR:**  
  Any string containing a hex-encoded data that begins with `\\x` will be encoded as a **_byte array_**. Otherwise, it will be encoded as a string.
  >Please note that **_JSONB sorts its fields_** for internal optimizations.
```sql
SELECT cardano.cbor_encode_jsonb('{"ada": "is amazing!", "version": 1.0, "bytes": "\\xdeadbeef"}');
-- Returns '\xa3636164616b697320616d617a696e672165627974657344deadbeef6776657273696f6ef93c00'
```

### **CBOR Encoding and Decoding (extended)**

These methods allow working with the CBOR<->JSON pipeline without **any limitations**. It is based on the following structures:

```typescript
type Content = {
    type: "string" | "int" | "float" | "bool" | "bytes" | "array"   | "map"  | "null";
    data:                    string                     | Content[] | Pair[] |  null;
    tag?: number;
    nulls?: number[]; // service field for strings only
};

type Pair = {
    key: Content | null;
    value: Content | null;
};
```
This way, you have the ability to encode/decode virtually anything.
These methods allow you to accomplish anything — even assemble a transaction byte-by-byte if, for some reason, you need to do so.
Moreover, they guarantee that CBOR decoded into JSONB and re-encoded back into CBOR will remain unchanged.

Drawbacks:
1. The resulting JSON has a more complex structure compared to the `simple` version;
2. Reading "on the fly" becomes slightly more challenging, especially when working with `map`.

However, this is an excellent solution if the primary workflow will be outside of the database. 

- **Decode CBOR to extended JSONB:**  
  Convert CBOR to an extended JSONB without any limitations, allowing it to handle everything — including `object keys`, `maps`, and `tags`.  
  It also processes null bytes in strings by cutting them while storing their positions, enabling you to restore the CBOR with all removed characters intact.
```sql
SELECT cardano.cbor_decode_jsonb_ext('\xa3636164616b697320616d617a696e672165627974657344deadbeef6776657273696f6ef93c00');  
-- Returns '
-- {
--   "type": "map",
--   "value": [
--         {
--           "key": {"type": "string","value": "ada"},
--           "val": {"type": "string","value": "is amazing!"}
--         },
--         {
--           "key": {"type": "string","value": "bytes"},
--           "val": {"type": "bytes","value": "deadbeef"}
--         },
--         {
--           "key": {"type": "string","value": "version"},
--           "val": {"type": "float","value": "1"}
--         }
--   ]
-- }    
-- '
```


- **Encode extended JSONB to CBOR:**  
  This method allows converting extended JSONB to CBOR, including the previously removed null bytes from strings.
```sql
SELECT cardano.cbor_encode_jsonb_ext(' {"type": "map", "value": [{"key": {"type": "string", "value": "ada"}, "val": {"type": "string", "value": "is amazing!"}}, {"key": {"type": "string", "value": "bytes"}, "val": {"type": "bytes", "value": "deadbeef"}}, {"key": {"type": "string", "value": "version"}, "val": {"type": "float", "value": "1"}}]}');
-- Returns '\xa3636164616b697320616d617a696e672165627974657344deadbeef6776657273696f6ef93c00'
```
---
### **Transaction Decoding**

Decode a whole transaction from its CBOR into JSONB, for every era from Byron to Dijkstra.
The input is a transaction as `cardano-db-sync` stores it in `tx_cbor.bytes`, or as a node accepts it.
No era has to be given: the decoder tells the eras apart by the shape of the data.

| Function | Returns |
|---|---|
| `cardano.tx_decode(tx_cbor bytea [, include_bytes boolean])` | The transaction as `jsonb` |
| `cardano.tx_output(tx_cbor bytea, index integer [, include_bytes boolean])` | One output as `jsonb`, or NULL if there is none at that index |
| `cardano.tx_decode_text(tx_cbor bytea [, include_bytes boolean])` | The transaction as JSON `text` |
| `cardano.tx_output_text(tx_cbor bytea, index integer [, include_bytes boolean])` | One output as JSON `text`, or NULL if there is none at that index |
| `cardano.tx_hash(tx_cbor bytea)` | The transaction id as `bytea` |
| `cardano.tx_decode_error(tx_cbor bytea)` | Why the bytes cannot be decoded, or NULL if they can |

- **Decode a transaction:**
  Addresses, pool ids, DRep ids and asset fingerprints come in their text form next to their bytes.
  Lovelace amounts, token quantities and slot bounds are strings, so that no client rounds them; other integers are JSON numbers.
  A field the transaction does not have is left out.
  >Please note that **_JSONB sorts its fields_** for internal optimizations.
```sql
SELECT jsonb_pretty(cardano.tx_decode('\x83a4008182582002841fa6edbde9b2abe5142e05cee10e962c30314acc51047ad210524eb367490e018182583901cc18a7f5ae47a15b2bff9d9b79fcda292683c99657d41d3f30b56fddc16dbe4a9f71c312ae15003f778b3ba87ffd4b05ac9a2046178ad4e51a13100bba021a0002b839031a05f5e100a1008182582011d2b3062d97b0d41636ed3c1821dc2b141690023175eb94cfe8e57fd3147d0d5840070c9d002fd7ec53df3db2f754768844bb01ecfe423f3863a0144ba83e6a11ebc55365ff53124132570b96c4c125e55493088c1c0e0a84ea2359f6995ffc780cf6'));
/* Returns
{
    "fee": "178233",
    "hash": "76ca217abe3cd29d6486a587cc366320d3499f5783c538b8c0a661b8b093b422",
    "size": 224,
    "inputs": [
        {
            "index": 14,
            "tx_hash": "02841fa6edbde9b2abe5142e05cee10e962c30314acc51047ad210524eb36749"
        }
    ],
    "outputs": [
        {
            "index": 0,
            "value": "319818682",
            "address": "addr1q8xp3fl44er6zketl7wek70umg5jdq7fjetag8flxz6klhwpdkly48m3cvf2u9gq8amckwag0l75kpdvngsyv9u26njswfy0k6",
            "address_hex": "01cc18a7f5ae47a15b2bff9d9b79fcda292683c99657d41d3f30b56fddc16dbe4a9f71c312ae15003f778b3ba87ffd4b05ac9a2046178ad4e5",
            "stake_address": "stake1u8qkm0j2nacuxy4wz5qr7aut8w58ll2tqkkf5gzxz79dfeg8kj4wn",
            "stake_credential": {
                "hash": "c16dbe4a9f71c312ae15003f778b3ba87ffd4b05ac9a2046178ad4e5",
                "type": "key"
            },
            "payment_credential": {
                "hash": "cc18a7f5ae47a15b2bff9d9b79fcda292683c99657d41d3f30b56fdd",
                "type": "key"
            }
        }
    ],
    "witnesses": {
        "vkey_witnesses": [
            {
                "vkey": "11d2b3062d97b0d41636ed3c1821dc2b141690023175eb94cfe8e57fd3147d0d",
                "key_hash": "6f552c18cd153e39cad53868a774ccb983349d7ed986fe3859154ba5",
                "signature": "070c9d002fd7ec53df3db2f754768844bb01ecfe423f3863a0144ba83e6a11ebc55365ff53124132570b96c4c125e55493088c1c0e0a84ea2359f6995ffc780c"
            }
        ]
    },
    "invalid_hereafter": "100000000"
}
*/
```
  All fields are described in the [transaction JSON reference](crates/cardano-tx-decoder/README.md#json-reference).

- **Decode transactions from db-sync:**
  With `tx_cbor` enabled in the db-sync configuration, a transaction can be read without joining the tables db-sync derives from it.
```sql
SELECT cardano.tx_decode(tx_cbor.bytes)
FROM tx
  INNER JOIN tx_cbor ON tx_cbor.tx_id = tx.id
WHERE tx.hash = '\x76ca217abe3cd29d6486a587cc366320d3499f5783c538b8c0a661b8b093b422';
```

- **Leave out raw bytes:**
  Scripts, datums and redeemers are returned with their hash, their decoded form and their bytes. Pass `false` as the second argument to leave the bytes out.
```sql
SELECT cardano.tx_decode(tx_cbor.bytes, false) FROM tx_cbor WHERE tx_id = 1234;
```

- **Decode one output:**
  An input only names the output it spends. `tx_output` reads that output from the transaction that created it, in the same form it has in `tx_decode`.
  The index after the last output is the collateral return, which is where the ledger places it when a transaction fails script validation.
```sql
SELECT cardano.tx_output(tx_cbor.bytes, 0)->>'address' FROM tx_cbor WHERE tx_id = 1234;
```

- **Get the JSON as text:**
  `tx_decode` and `tx_output` are `tx_decode_text` and `tx_output_text` with the result cast to `jsonb`. That cast is more than half of their time, so use the text functions when the JSON is only passed on, to a client or into a `json` column.
  The text is as the decoder writes it: the fields are in the decoder's order, not sorted, and there are no spaces between them.
```sql
SELECT cardano.tx_decode_text(tx_cbor.bytes) FROM tx_cbor WHERE tx_id = 1234;
```

- **Compute a transaction id:**
```sql
SELECT cardano.tx_hash('\x83a4008182582002841fa6edbde9b2abe5142e05cee10e962c30314acc51047ad210524eb367490e018182583901cc18a7f5ae47a15b2bff9d9b79fcda292683c99657d41d3f30b56fddc16dbe4a9f71c312ae15003f778b3ba87ffd4b05ac9a2046178ad4e51a13100bba021a0002b839031a05f5e100a1008182582011d2b3062d97b0d41636ed3c1821dc2b141690023175eb94cfe8e57fd3147d0d5840070c9d002fd7ec53df3db2f754768844bb01ecfe423f3863a0144ba83e6a11ebc55365ff53124132570b96c4c125e55493088c1c0e0a84ea2359f6995ffc780cf6');
-- Returns '\x76ca217abe3cd29d6486a587cc366320d3499f5783c538b8c0a661b8b093b422'
```

- **Find transactions that cannot be decoded:**
  `tx_decode` raises an error for bytes that are not a transaction. To check many rows without stopping at the first failure, use `tx_decode_error`, which returns the reason as text.
```sql
SELECT tx_id, cardano.tx_decode_error(bytes) AS error
FROM tx_cbor
WHERE cardano.tx_decode_error(bytes) IS NOT NULL;
```

Things to know:
- The validity flag (`is_valid`) is only present when the stored bytes carry it. db-sync stores Dijkstra transactions without it, so for those take it from `tx.valid_contract`.
- Plutus data, metadata and native scripts are read 1,024 levels deep. What is nested deeper is returned as `{"cbor": "<hex>"}`, which keeps the JSON within what PostgreSQL parses into `jsonb`. Nothing on mainnet is nested deeper; on preprod and preview only transactions made to test the limits are. Hashes are not affected.
- In metadata, a list or map used as a map key is written as its own JSON text. Four such keys inside one another are written out; a fifth is returned as raw CBOR.
- The NUL character is removed from text, because PostgreSQL cannot store it in `jsonb`.
- Old transactions that the ledger read differently from how they are written are returned as the ledger read them, which is also how `cardano-db-sync` stores them: an input written twice is listed once, a map key written twice has its last value, an asset with quantity zero is left out, and an address is given as the ledger keeps it (with the original bytes in `address_as_written` when they differ). The [decoder's README](crates/cardano-tx-decoder/README.md#where-the-output-follows-the-ledger) has the full list.
- A transaction with `"is_valid": false` failed phase-2 validation. It is returned as written, but on the chain it only spent its collateral inputs and created its collateral return.
- A field or certificate type that a later protocol version adds is returned as raw CBOR under `unknown_fields` or with `"type": "unknown"`, not refused.

---
### **Blake2b Hashing**
Hash data using the Blake2b algorithm with a specified output length (between 1 and 64 bytes).

- **Hash with Blake2b:**

```sql
SELECT cardano.blake2b_hash(
        'Cardano is amazing!'::bytea, --message
        32 --length up to 64
);  
-- Returns '\x2244d5c9699fa93b0a8ed3ae952f88c9b872177e8a8ffcd8126a0d69e6806545'
```
---
### **Ed25519 Signing and Verification**

Sign a message using Ed25519 and verify a signature.

- **Sign a message:**

```sql
SELECT cardano.ed25519_sign_message(
        '\x43D68AECFA7B492F648CE90133D10A97E4300FB3C08B5D843F05BDA7EF53B3E3'::bytea, --signing key
        'Cardano is amazing!'::bytea);  --message
-- Returns '\x74265f96e48ef1751f7c9cb3c5d376130664f6e00518fefd10fb627112ef6dd29c424d335f236aeca9657b914fec5db9c0412e69858776b03a8fe476c0e7600f'
```

- **Verify a signature:**

```sql
SELECT cardano.ed25519_verify_signature(
  '\x432753BDFD91EA3E2DA1E3A0784D090D7088E2B176AE7C11DFA2D75E2A6C12FB'::bytea, --verification key
  'Cardano is amazing!'::bytea, --message
  '\x74265f96e48ef1751f7c9cb3c5d376130664f6e00518fefd10fb627112ef6dd29c424d335f236aeca9657b914fec5db9c0412e69858776b03a8fe476c0e7600f'::bytea --signature
);  
-- Returns 't' for 'true'
```
---
### **dRep View ID Builders**
You can generate dRep View IDs according to CIP-105 and CIP-129 specifications.

- **Encode dRep ID (CIP-105),  using public key:**

```sql
SELECT cardano.tools_drep_id_encode_cip105(
        '\x28111ae17ff8fdfbd4f39cabdb2705f1c0200b8e159106f34388b155'::bytea, --raw id
        FALSE --is it script?
);  
-- Returns 'drep_vkh19qg34ctllr7lh48nnj4akfc978qzqzuwzkgsdu6r3zc42lnl6a0'
```

- **Encode dRep ID (CIP-129), using script:**

```sql
SELECT cardano.tools_drep_id_encode_cip129(
        '\x28111ae17ff8fdfbd4f39cabdb2705f1c0200b8e159106f34388b155'::bytea, --raw id
        TRUE --is it script?
);  
-- Returns 'drep1yv5pzxhp0lu0m7757ww2hke8qhcuqgqt3c2ezphngwytz4gj324g7'
```
---
### **Asset Name Conversion**
The `tools_read_asset_name` function helps handle `asset_name` values that may be either UTF-8 strings or raw hexadecimal values. If the input is valid UTF-8, it is returned as a string. Otherwise, the function encodes it in hex format.

- **Convert an asset name that is a valid UTF-8 string:**

```sql
SELECT cardano.tools_read_asset_name(E'hello'::bytea);
-- Returns 'hello'
```

- **Convert an asset name that is raw hex data:**

```sql
SELECT cardano.tools_read_asset_name(E'\\xdeadbeef'::bytea);
-- Returns 'deadbeef'
```
---
### **Shelley Address Utilities**

Build and extract data from Shelley addresses.

- **Build Shelley base address:**

```sql
SELECT cardano.tools_shelley_address_build(
  '\x7415251fc7df0983fb1809b8b27e2d4578d8b7ca336be8656627e626'::bytea, --payment cred
  FALSE, --is payment cred a script?
  '\x7c3ae2f2175c3d886b9daaa362533b7db1b30db6f2bafaed7569eeef'::bytea, --stake cred
  FALSE,  --is stake cred a script?
  0 -- network id
);  
-- Returns 'addr_test1qp6p2fglcl0snqlmrqym3vn794zh3k9hegekh6r9vcn7vfnu8t30y96u8kyxh8d25d39xwmakxesmdhjhtaw6atfamhsplwypm'
```

- **Build Shelley enterprise address:**

```sql
SELECT cardano.tools_shelley_address_build(
  '\x7415251fc7df0983fb1809b8b27e2d4578d8b7ca336be8656627e626'::bytea, --payment cred
  FALSE, --is payment cred a script?
  ''::bytea, --stake cred (empty for an enterprise address)
  FALSE, --is stake cred a script? (actually, it will be ignored anyway in this case)
  0  -- network id
);  
-- Returns 'addr_test1vp6p2fglcl0snqlmrqym3vn794zh3k9hegekh6r9vcn7vfspyp8fn'
```

- **Build Shelley reward address:**

```sql
SELECT cardano.tools_shelley_address_build(
  ''::bytea, --payment cred (empty for a stake address)
  FALSE,  --is payment cred a script? (actually, it will be ignored anyway in this case)
  '\x7c3ae2f2175c3d886b9daaa362533b7db1b30db6f2bafaed7569eeef'::bytea, --stake cred 
  FALSE, --is stake cred a script?
  0  -- network id
);  
-- Returns 'stake_test1up7r4chjzawrmzrtnk42xcjn8d7mrvcdkmet47hdw457amcl9yr85'
```

- **Extract payment credential from base address(also will work with any enterprise address):**

```sql
SELECT cardano.tools_shelley_addr_extract_payment_cred('addr_test1qp6p2fglcl0snqlmrqym3vn794zh3k9hegekh6r9vcn7vfnu8t30y96u8kyxh8d25d39xwmakxesmdhjhtaw6atfamhsplwypm');  
-- Returns '\x7415251fc7df0983fb1809b8b27e2d4578d8b7ca336be8656627e626'
```

- **Extract stake credential from base address(also will work with any stake address):**

```sql
SELECT cardano.tools_shelley_addr_extract_stake_cred('addr_test1qp6p2fglcl0snqlmrqym3vn794zh3k9hegekh6r9vcn7vfnu8t30y96u8kyxh8d25d39xwmakxesmdhjhtaw6atfamhsplwypm');  
-- Returns '\x7c3ae2f2175c3d886b9daaa362533b7db1b30db6f2bafaed7569eeef'
```

- **Get Shelley Address type:**

```sql
SELECT cardano.tools_shelley_addr_get_type('addr_test1vp6p2fglcl0snqlmrqym3vn794zh3k9hegekh6r9vcn7vfspyp8fn');  
-- Returns 'PMT_KEY:NONE
-- Available options:
--         "PMT_KEY:STK_KEY",
--         "PMT_SCRIPT:STK_KEY",
--         "PMT_KEY:STK_SCRIPT",
--         "PMT_SCRIPT:STK_SCRIPT",
--         "PMT_KEY:POINTER",
--         "PMT_SCRIPT:POINTER",
--         "PMT_KEY:NONE",
--         "PMT_SCRIPT:NONE"
--         "STK_KEY"
--         "STK_SCRIPT"
--         "UNKNOWN"
```
---
### **CIP-88**
There is a function for verifying the authenticity of the pool key registration procedure according to CIP-88.  
It takes CBOR transaction metadata as input, which describes the registration.
```sql
SELECT  cardano.tools_verify_cip88_pool_key_registration(E'\\xa1190363a3000201a5018201581c6648d73a09b282c120c8476789f8232b7eead94ff560917ae8fc4eb10280038102041a08d77f10075820fb01193646bb8820cc8c1fc70752d068e1b37be2f1aef88a2bc70cf598de6a630281a201a40101032720062158201ca00b7625ea6a25a6c8c128e308877a563d133ff108147fd1edc36eca3a447c02845829a201276761646472657373581c6648d73a09b282c120c8476789f8232b7eead94ff560917ae8fc4eb10058203a1807ae73acd6dc91f39fa2f6d24e0996d348bb21939e1d9bc5cd75dd778a6858406b8978326e011a9531ac55040adeba410edd9ad8d28b59ad2b7b7d5923b82745ed85155c0ba367b2e54aa8e1f91eb96a58e8249f89d5d0b1f83ba4946d808607');
-- Returns 't' for 'true'
```

Or something like this (preview testnet):
```sql

SELECT cardano.tools_verify_cip88_pool_key_registration(meta.bytes)
FROM LATERAL (
    SELECT bytes
    FROM tx_metadata
    WHERE tx_id = (
        SELECT id
        FROM tx
        WHERE hash = E'\\xb79fadc3a703f1e54e132b1fbbb45a0dbcb6599b68c104e56de8cdf192d2e4c7'
    )
    ) AS meta;
-- Returns 't' for 'true'
```