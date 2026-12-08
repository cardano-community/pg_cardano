//! Reading values that nest inside values of their own kind: Plutus data,
//! metadata and native scripts.
//!
//! A transaction can nest these thousands of levels deep, and a function that
//! called itself for every level would use the call stack in proportion.
//! Inside a database server that is not acceptable: running out of stack
//! ends the server process. So the containers that are open are kept in a
//! list on the heap instead, and reading is a loop.

use crate::cbor::Reader;
use crate::error::Result;

/// A list, map or other container that is being read.
pub(super) trait Container: Sized {
    /// What the container holds, and what it becomes when it is complete.
    type Value;

    /// Whether another value follows inside the container.
    fn has_next(&mut self, r: &mut Reader<'_>) -> Result<bool>;

    /// Takes the value that was read after [`Container::has_next`] said yes.
    fn add(&mut self, value: Self::Value);

    /// Reads what ends the container and returns it as a value.
    fn close(self, r: &mut Reader<'_>) -> Result<Self::Value>;
}

/// What the next item in the input turned out to be.
pub(super) enum Item<C: Container> {
    /// A complete value.
    Value(C::Value),
    /// The start of a container, whose contents follow.
    Open(C),
}

/// Reads one value with everything nested inside it.
///
/// `begin` reads the next item. It is given the containers that are open
/// around the item, outermost first, which tells it how deep the item is.
pub(super) fn read<C: Container>(
    r: &mut Reader<'_>,
    mut begin: impl FnMut(&mut Reader<'_>, &[C]) -> Result<Item<C>>,
) -> Result<C::Value> {
    let mut open: Vec<C> = Vec::new();
    loop {
        let innermost_has_ended = match open.last_mut() {
            Some(innermost) => !innermost.has_next(r)?,
            None => false,
        };
        let value = match open.pop_if(|_| innermost_has_ended) {
            Some(ended) => ended.close(r)?,
            None => match begin(r, &open)? {
                Item::Value(value) => value,
                Item::Open(container) => {
                    open.push(container);
                    continue;
                }
            },
        };
        match open.last_mut() {
            Some(parent) => parent.add(value),
            None => return Ok(value),
        }
    }
}
