//! Native scripts, Plutus scripts and reference scripts.

use super::nested::{self, Container, Item};
use super::{credential, embedded};
use crate::MAX_NESTING_DEPTH;
use crate::cbor::{Reader, Seq};
use crate::error::{DecodeError, Result, Within};
use crate::model::{NativeScript, Script};

/// Reads a native script, keeping the bytes it occupied for its hash.
pub(super) fn native(r: &mut Reader<'_>) -> Result<Script> {
    let start = r.position();
    let script = native_script(r)?;
    Ok(Script::Native {
        raw: r.span_from(start).to_vec(),
        script,
    })
}

/// Reads a Plutus script of the given language version: an opaque byte string.
pub(super) fn plutus(r: &mut Reader<'_>, version: u8) -> Result<Script> {
    Ok(Script::Plutus {
        version,
        bytes: r.bytes()?.into_owned(),
    })
}

/// Reads a reference script: `#6.24(bytes .cbor [language, script])`, where
/// language 0 is a native script and 1 to 4 are the Plutus versions.
///
/// Offsets in errors from inside the wrapper count from its first byte.
pub(super) fn reference(r: &mut Reader<'_>) -> Result<Script> {
    let wrapped = embedded(r)?;
    let mut inner = Reader::new(&wrapped);
    let script = tagged_script(&mut inner).within("embedded script")?;
    if !inner.is_at_end() {
        return Err(inner
            .error("unexpected bytes after the script")
            .within("embedded script"));
    }
    Ok(script)
}

fn tagged_script(r: &mut Reader<'_>) -> Result<Script> {
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "script language")?;
    let position = r.position();
    let language = r.uint()?;
    r.expect_next(&mut seq, "script")?;
    let script = match language {
        0 => native(r)?,
        1..=4 => plutus(r, language as u8)?,
        other => {
            return Err(DecodeError::new(
                position,
                format!("unknown script language {other}"),
            ));
        }
    };
    r.expect_end(&mut seq)?;
    Ok(script)
}

/// Reads one native script.
///
/// Types 0 to 3 are the Shelley multi-signature scripts, 4 and 5 the Allegra
/// time locks and 6 the Dijkstra guard requirement. A script that holds other
/// scripts and is inside [`MAX_NESTING_DEPTH`] others is returned as raw
/// CBOR.
fn native_script(r: &mut Reader<'_>) -> Result<NativeScript> {
    nested::read(r, |r, open: &[OpenScript]| begin(r, open.len()))
}

/// A script that holds other scripts and is being read.
struct OpenScript {
    requires: Requires,
    /// The array that is the script: `[type, scripts]` or `[3, required, scripts]`.
    script: Seq,
    /// The array of scripts inside it.
    seq: Seq,
    scripts: Vec<NativeScript>,
}

/// How many of the scripts it holds a script requires.
enum Requires {
    All,
    Any,
    AtLeast(i128),
}

impl Container for OpenScript {
    type Value = NativeScript;

    fn has_next(&mut self, r: &mut Reader<'_>) -> Result<bool> {
        r.has_next(&mut self.seq)
    }

    fn add(&mut self, script: NativeScript) {
        self.scripts.push(script);
    }

    fn close(mut self, r: &mut Reader<'_>) -> Result<NativeScript> {
        r.expect_end(&mut self.script)?;
        Ok(match self.requires {
            Requires::All => NativeScript::All(self.scripts),
            Requires::Any => NativeScript::Any(self.scripts),
            Requires::AtLeast(required) => NativeScript::AtLeast(required, self.scripts),
        })
    }
}

/// Reads a script that holds no others, or the start of one that does and
/// has `depth` others around it.
fn begin(r: &mut Reader<'_>, depth: usize) -> Result<Item<OpenScript>> {
    let start = r.clone();
    let mut seq = r.array()?;
    r.expect_next(&mut seq, "native script type")?;
    let position = r.position();
    let kind = r.uint()?;
    let script = match kind {
        0 => {
            r.expect_next(&mut seq, "key hash")?;
            NativeScript::Signature(r.bytes()?.into_owned())
        }
        1..=3 => {
            if depth >= MAX_NESTING_DEPTH {
                *r = start;
                return Ok(Item::Value(NativeScript::Opaque(r.raw_item()?.to_vec())));
            }
            let requires = match kind {
                1 => Requires::All,
                2 => Requires::Any,
                _ => {
                    r.expect_next(&mut seq, "required count")?;
                    Requires::AtLeast(r.int()?)
                }
            };
            r.expect_next(&mut seq, "scripts")?;
            return Ok(Item::Open(OpenScript {
                requires,
                script: seq,
                seq: r.array()?,
                scripts: Vec::new(),
            }));
        }
        4 | 5 => {
            r.expect_next(&mut seq, "slot")?;
            let slot = r.uint()?;
            if kind == 4 {
                NativeScript::InvalidBefore(slot)
            } else {
                NativeScript::InvalidHereafter(slot)
            }
        }
        6 => {
            r.expect_next(&mut seq, "guard credential")?;
            let credential = credential(r)?;
            NativeScript::Guard {
                is_script: credential.is_script,
                hash: credential.hash.into_owned(),
            }
        }
        other => {
            return Err(DecodeError::new(
                position,
                format!("unknown native script type {other}"),
            ));
        }
    };
    r.expect_end(&mut seq)?;
    Ok(Item::Value(script))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8]) -> NativeScript {
        let mut r = Reader::new(bytes);
        let script = native_script(&mut r).unwrap();
        assert!(r.is_at_end());
        script
    }

    #[test]
    fn every_script_type() {
        // all [ sig aa, any [ invalid_before 5, invalid_hereafter 9 ], at_least 1 [ guard key bb ] ]
        let bytes = [
            0x82, 0x01, 0x83, 0x82, 0x00, 0x41, 0xaa, 0x82, 0x02, 0x82, 0x82, 0x04, 0x05, 0x82,
            0x05, 0x09, 0x83, 0x03, 0x01, 0x81, 0x82, 0x06, 0x82, 0x00, 0x41, 0xbb,
        ];
        assert_eq!(
            decode(&bytes),
            NativeScript::All(vec![
                NativeScript::Signature(vec![0xaa]),
                NativeScript::Any(vec![
                    NativeScript::InvalidBefore(5),
                    NativeScript::InvalidHereafter(9),
                ]),
                NativeScript::AtLeast(
                    1,
                    vec![NativeScript::Guard {
                        is_script: false,
                        hash: vec![0xbb]
                    }]
                ),
            ])
        );
    }

    #[test]
    fn nesting_beyond_the_limit_is_kept_raw() {
        // `all [ all [ ... sig aa ] ]`, nested deeper than the limit.
        let extra = 5;
        let mut bytes = Vec::new();
        for _ in 0..MAX_NESTING_DEPTH + extra {
            bytes.extend_from_slice(&[0x82, 0x01, 0x81]);
        }
        bytes.extend_from_slice(&[0x82, 0x00, 0x41, 0xaa]);

        let mut script = &decode(&bytes);
        for _ in 0..MAX_NESTING_DEPTH {
            match script {
                NativeScript::All(scripts) => script = &scripts[0],
                other => panic!("expected `all`, found {other:?}"),
            }
        }
        assert!(matches!(script, NativeScript::Opaque(raw) if raw.len() == extra * 3 + 4));
    }

    #[test]
    fn reference_script_forms() {
        // #6.24(h'82 01 41 2a'): Plutus V1 script with bytes 2a.
        let bytes = [0xd8, 0x18, 0x44, 0x82, 0x01, 0x41, 0x2a];
        let script = reference(&mut Reader::new(&bytes)).unwrap();
        assert!(matches!(script, Script::Plutus { version: 1, bytes } if bytes == [0x2a]));

        // #6.24(h'82 00 82 00 41 aa'): native script, raw bytes kept for hashing.
        let bytes = [0xd8, 0x18, 0x46, 0x82, 0x00, 0x82, 0x00, 0x41, 0xaa];
        let script = reference(&mut Reader::new(&bytes)).unwrap();
        assert!(matches!(script, Script::Native { raw, .. } if raw == [0x82, 0x00, 0x41, 0xaa]));
    }
}
