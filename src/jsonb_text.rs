//! A `jsonb` return value built from JSON text.
//!
//! `pgrx::JsonB` holds a `serde_json::Value`, which it serialises to text
//! before handing it to PostgreSQL. A function that already has the text can
//! skip the tree, and with it the limit of 64-bit numbers that the tree has:
//! `jsonb` stores numbers of any size, and transaction data needs that.

use std::ffi::CString;

use pgrx::callconv::{BoxRet, FcInfo};
use pgrx::datum::Datum;
use pgrx::prelude::*;
use pgrx::{IntoDatum, direct_function_call_as_datum, pg_sys};

/// JSON text that is returned to PostgreSQL as `jsonb`.
///
/// The text must be valid JSON without NUL characters, which `jsonb` cannot
/// store. PostgreSQL parses it and raises an error if it is not.
pub struct JsonbText(pub String);

impl IntoDatum for JsonbText {
    fn into_datum(self) -> Option<pg_sys::Datum> {
        let text = CString::new(self.0).expect("JSON text for jsonb must not contain a NUL byte");
        // SAFETY: `jsonb_in` takes one C string argument, and `text` outlives the call.
        unsafe { direct_function_call_as_datum(pg_sys::jsonb_in, &[Some(text.as_ptr().into())]) }
    }

    fn type_oid() -> pg_sys::Oid {
        pg_sys::JSONBOID
    }
}

// SAFETY: the datum produced above is returned to the caller unchanged.
unsafe impl BoxRet for JsonbText {
    unsafe fn box_into<'fcx>(self, fcinfo: &mut FcInfo<'fcx>) -> Datum<'fcx> {
        unsafe { fcinfo.return_optional_datum(self.into_datum()) }
    }
}

impl_sql_translatable!(JsonbText, "jsonb");
