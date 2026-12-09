CREATE OR REPLACE FUNCTION cardano."tx_decode_text"(
	"tx_cbor" bytea, /* & [u8] */
	"include_bytes" bool /* bool */
) RETURNS TEXT /* String */
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE c /* Rust */
AS 'MODULE_PATHNAME', 'tx_decode_text_wrapper';

CREATE OR REPLACE FUNCTION cardano."tx_decode_text"(
	"tx_cbor" bytea /* & [u8] */
) RETURNS TEXT /* String */
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE c /* Rust */
AS 'MODULE_PATHNAME', 'tx_decode_text_default_wrapper';

CREATE OR REPLACE FUNCTION cardano."tx_output_text"(
	"tx_cbor" bytea, /* & [u8] */
	"index" INT, /* i32 */
	"include_bytes" bool /* bool */
) RETURNS TEXT /* Option < String > */
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE c /* Rust */
AS 'MODULE_PATHNAME', 'tx_output_text_wrapper';

CREATE OR REPLACE FUNCTION cardano."tx_output_text"(
	"tx_cbor" bytea, /* & [u8] */
	"index" INT /* i32 */
) RETURNS TEXT /* Option < String > */
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE c /* Rust */
AS 'MODULE_PATHNAME', 'tx_output_text_default_wrapper';

CREATE OR REPLACE FUNCTION cardano."tx_decode"(
	"tx_cbor" bytea,
	"include_bytes" bool
) RETURNS jsonb
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE sql
RETURN cardano."tx_decode_text"("tx_cbor", "include_bytes")::jsonb;

CREATE OR REPLACE FUNCTION cardano."tx_decode"(
	"tx_cbor" bytea
) RETURNS jsonb
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE sql
RETURN cardano."tx_decode_text"("tx_cbor")::jsonb;

CREATE OR REPLACE FUNCTION cardano."tx_output"(
	"tx_cbor" bytea,
	"index" INT,
	"include_bytes" bool
) RETURNS jsonb
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE sql
RETURN cardano."tx_output_text"("tx_cbor", "index", "include_bytes")::jsonb;

CREATE OR REPLACE FUNCTION cardano."tx_output"(
	"tx_cbor" bytea,
	"index" INT
) RETURNS jsonb
IMMUTABLE STRICT PARALLEL SAFE
LANGUAGE sql
RETURN cardano."tx_output_text"("tx_cbor", "index")::jsonb;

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
