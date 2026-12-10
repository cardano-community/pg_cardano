//! Repeated members of a set and repeated keys of a map.
//!
//! Until protocol version 9 the ledger accepted a transaction in which a set
//! was written with a member repeated, or a map with a key repeated. It read
//! the set as a set, so the member counted once, and it built the map entry by
//! entry, so a repeated key ended up with the value written last. From
//! protocol version 9 such a transaction is refused, so the question only
//! arises for older ones, and they exist: preprod has transactions that list
//! an input twice, that carry six redeemers for one minting policy, and that
//! write one policy twice in the mint field.
//!
//! The decoder follows the ledger, so that what it returns is what the
//! transaction did.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use crate::model::{
    AccountAmount, BootstrapWitness, Bytes, Credential, Guard, Input, Metadatum, PlutusDatum,
    PolicyAssets, Redeemer, Script, VkeyWitness,
};

/// Which of several entries with the same identity stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Keep {
    /// A set: every occurrence is the same member, and the first is kept.
    First,
    /// A map: the value written last replaces the earlier ones.
    Last,
}

/// What makes two members of a set, or two entries of a map, the same one.
pub(super) trait Identity {
    type Key<'k>: Ord
    where
        Self: 'k;

    fn identity(&self) -> Self::Key<'_>;
}

/// Up to this many entries are compared pairwise, which needs no allocation.
const PAIRWISE_LIMIT: usize = 16;

/// Removes all but one of the entries that share an identity. The entries that
/// stay keep their order.
pub(super) fn drop_repeats<T: Identity>(items: &mut Vec<T>, keep: Keep) {
    if items.len() < 2 || (items.len() <= PAIRWISE_LIMIT && !has_repeats(items)) {
        return;
    }
    let mut kept = vec![true; items.len()];
    let mut repeated = false;
    {
        let mut seen: BTreeMap<T::Key<'_>, usize> = BTreeMap::new();
        for (position, item) in items.iter().enumerate() {
            match seen.entry(item.identity()) {
                Entry::Vacant(entry) => {
                    entry.insert(position);
                }
                Entry::Occupied(mut entry) => {
                    repeated = true;
                    match keep {
                        Keep::First => kept[position] = false,
                        Keep::Last => kept[entry.insert(position)] = false,
                    }
                }
            }
        }
    }
    if repeated {
        let mut kept = kept.into_iter();
        items.retain(|_| kept.next().unwrap_or(true));
    }
}

fn has_repeats<T: Identity>(items: &[T]) -> bool {
    items.iter().enumerate().any(|(position, item)| {
        let identity = item.identity();
        items[..position]
            .iter()
            .any(|earlier| earlier.identity() == identity)
    })
}

impl Identity for Input<'_> {
    type Key<'k>
        = (&'k [u8], u64)
    where
        Self: 'k;

    fn identity(&self) -> Self::Key<'_> {
        (&*self.tx_hash, self.index)
    }
}

impl Identity for Guard<'_> {
    type Key<'k>
        = (u8, &'k [u8])
    where
        Self: 'k;

    fn identity(&self) -> Self::Key<'_> {
        match self {
            Guard::KeyHash(hash) => (0, &**hash),
            Guard::Credential(credential) => {
                (1 + u8::from(credential.is_script), &*credential.hash)
            }
        }
    }
}

/// A byte string that is a member itself: a pool owner's key hash.
impl Identity for Bytes<'_> {
    type Key<'k>
        = &'k [u8]
    where
        Self: 'k;

    fn identity(&self) -> Self::Key<'_> {
        self
    }
}

impl Identity for VkeyWitness<'_> {
    type Key<'k>
        = (&'k [u8], &'k [u8])
    where
        Self: 'k;

    fn identity(&self) -> Self::Key<'_> {
        (&*self.vkey, &*self.signature)
    }
}

impl Identity for BootstrapWitness<'_> {
    type Key<'k>
        = [&'k [u8]; 4]
    where
        Self: 'k;

    fn identity(&self) -> Self::Key<'_> {
        [
            &*self.public_key,
            &*self.signature,
            &*self.chain_code,
            &*self.attributes,
        ]
    }
}

/// The ledger keeps scripts by their hash, which the language and the bytes
/// determine.
impl Identity for Script {
    type Key<'k> = (u8, &'k [u8]);

    fn identity(&self) -> Self::Key<'_> {
        match self {
            Script::Native { raw, .. } => (0, raw.as_slice()),
            Script::Plutus { version, bytes } => (*version, bytes.as_slice()),
        }
    }
}

/// The ledger keeps datums by their hash, which is taken over the bytes as
/// written.
impl Identity for PlutusDatum {
    type Key<'k> = &'k [u8];

    fn identity(&self) -> Self::Key<'_> {
        &self.raw
    }
}

impl Identity for Redeemer {
    type Key<'k> = (u64, u64);

    fn identity(&self) -> Self::Key<'_> {
        (self.tag, self.index)
    }
}

impl<Q> Identity for PolicyAssets<'_, Q> {
    type Key<'k>
        = &'k [u8]
    where
        Self: 'k;

    fn identity(&self) -> Self::Key<'_> {
        &*self.policy_id
    }
}

/// An asset of a policy: its name and quantity.
impl<Q> Identity for (Bytes<'_>, Q) {
    type Key<'k>
        = &'k [u8]
    where
        Self: 'k;

    fn identity(&self) -> Self::Key<'_> {
        &*self.0
    }
}

impl Identity for AccountAmount<'_> {
    type Key<'k>
        = &'k [u8]
    where
        Self: 'k;

    fn identity(&self) -> Self::Key<'_> {
        &*self.reward_account
    }
}

/// A metadata entry: its label and value.
impl Identity for (u64, Metadatum) {
    type Key<'k> = u64;

    fn identity(&self) -> Self::Key<'_> {
        self.0
    }
}

/// An instantaneous reward: the stake credential and the amount.
impl Identity for (Credential<'_>, i128) {
    type Key<'k>
        = (bool, &'k [u8])
    where
        Self: 'k;

    fn identity(&self) -> Self::Key<'_> {
        (self.0.is_script, &*self.0.hash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An entry with an identity and a payload that tells occurrences apart.
    #[derive(Debug, PartialEq, Eq)]
    struct Entry(u32, char);

    impl Identity for Entry {
        type Key<'k> = u32;

        fn identity(&self) -> Self::Key<'_> {
            self.0
        }
    }

    fn entries(pairs: &[(u32, char)]) -> Vec<Entry> {
        pairs.iter().map(|(id, tag)| Entry(*id, *tag)).collect()
    }

    #[test]
    fn a_set_keeps_the_first_occurrence() {
        let mut items = entries(&[(2, 'a'), (1, 'b'), (2, 'c'), (3, 'd'), (1, 'e')]);
        drop_repeats(&mut items, Keep::First);
        assert_eq!(items, entries(&[(2, 'a'), (1, 'b'), (3, 'd')]));
    }

    #[test]
    fn a_map_keeps_the_last_value() {
        let mut items = entries(&[(2, 'a'), (1, 'b'), (2, 'c'), (3, 'd'), (1, 'e'), (2, 'f')]);
        drop_repeats(&mut items, Keep::Last);
        assert_eq!(items, entries(&[(3, 'd'), (1, 'e'), (2, 'f')]));
    }

    #[test]
    fn entries_without_repeats_are_left_alone() {
        for keep in [Keep::First, Keep::Last] {
            let mut items = entries(&[]);
            drop_repeats(&mut items, keep);
            assert!(items.is_empty());

            let mut items = entries(&[(7, 'a')]);
            drop_repeats(&mut items, keep);
            assert_eq!(items, entries(&[(7, 'a')]));

            let mut items = entries(&[(3, 'a'), (1, 'b'), (2, 'c')]);
            drop_repeats(&mut items, keep);
            assert_eq!(items, entries(&[(3, 'a'), (1, 'b'), (2, 'c')]));
        }
    }

    #[test]
    fn long_lists_behave_like_short_ones() {
        // More entries than are compared pairwise: 40 identities, each written three times.
        let written: Vec<(u32, char)> = (0..120)
            .map(|i| (i % 40, ['a', 'b', 'c'][i as usize / 40]))
            .collect();

        let mut first = entries(&written);
        drop_repeats(&mut first, Keep::First);
        let expected: Vec<(u32, char)> = (0..40).map(|i| (i, 'a')).collect();
        assert_eq!(first, entries(&expected));

        let mut last = entries(&written);
        drop_repeats(&mut last, Keep::Last);
        let expected: Vec<(u32, char)> = (0..40).map(|i| (i, 'c')).collect();
        assert_eq!(last, entries(&expected));

        let mut distinct: Vec<Entry> = (0..100).map(|i| Entry(i, 'x')).collect();
        drop_repeats(&mut distinct, Keep::Last);
        assert_eq!(distinct.len(), 100);
    }

    #[test]
    fn inputs_differ_by_transaction_or_index() {
        let input = |hash: u8, index| Input {
            tx_hash: vec![hash; 32].into(),
            index,
        };
        let mut inputs = vec![input(1, 0), input(1, 1), input(2, 0), input(1, 0)];
        drop_repeats(&mut inputs, Keep::First);
        assert_eq!(inputs, vec![input(1, 0), input(1, 1), input(2, 0)]);
    }
}
