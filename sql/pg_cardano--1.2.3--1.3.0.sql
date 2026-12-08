CREATE OR REPLACE FUNCTION cardano."tx_decode"(
	"tx_cbor" bytea, /* & [u8] */
	"include_bytes" bool /* bool */
) RETURNS jsonb /* JsonbText */
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE c /* Rust */
AS 'MODULE_PATHNAME', 'tx_decode_wrapper';

CREATE OR REPLACE FUNCTION cardano."tx_decode"(
	"tx_cbor" bytea /* & [u8] */
) RETURNS jsonb /* JsonbText */
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE c /* Rust */
AS 'MODULE_PATHNAME', 'tx_decode_default_wrapper';

CREATE OR REPLACE FUNCTION cardano."tx_output"(
	"tx_cbor" bytea, /* & [u8] */
	"index" INT, /* i32 */
	"include_bytes" bool /* bool */
) RETURNS jsonb /* Option < JsonbText > */
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE c /* Rust */
AS 'MODULE_PATHNAME', 'tx_output_wrapper';

CREATE OR REPLACE FUNCTION cardano."tx_output"(
	"tx_cbor" bytea, /* & [u8] */
	"index" INT /* i32 */
) RETURNS jsonb /* Option < JsonbText > */
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE c /* Rust */
AS 'MODULE_PATHNAME', 'tx_output_default_wrapper';

CREATE OR REPLACE FUNCTION cardano."tx_hash"(
	"tx_cbor" bytea /* & [u8] */
) RETURNS bytea /* Vec < u8 > */
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE c /* Rust */
AS 'MODULE_PATHNAME', 'tx_hash_wrapper';

CREATE OR REPLACE FUNCTION cardano."tx_decode_error"(
	"tx_cbor" bytea /* & [u8] */
) RETURNS TEXT /* Option < String > */
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE c /* Rust */
AS 'MODULE_PATHNAME', 'tx_decode_error_wrapper';
