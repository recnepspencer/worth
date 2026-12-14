//! Conservative dependency filter carried by each parts subtree. Union is
//! bitwise OR, so replacing a leaf also retires its old dependencies. A bit
//! collision can only send a commit through ordinary graph admission.

use worth_ptree::Summary;

use super::advance::is_directory;
use super::persist::{Read, Settled};
use super::state::Target;
use crate::pages::{Incoming, Outgoing, PageCodec};
use crate::rows::{RowChange, RowKey};
use crate::schema::Schema;
use crate::Error;

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(crate) struct Footprint {
    aspects: u64,
    points: u128,
    ranges: u128,
    unsettled: bool,
}

// Keep application clusters separate from system clusters: in particular
// the ownership edge range must not cover a sheet with the same low bits.
fn cluster(key: &RowKey) -> u128 {
    let half = if key.bundled() { 0 } else { 64 };
    1 << (half + key.cluster() % 64)
}

fn aspect(key: &RowKey) -> u64 {
    // Directory keys all have the presence aspect, but are table-specific.
    let id = if is_directory(key) {
        key.entity().table().get()
    } else {
        key.aspect().get()
    };
    1 << (id % 64)
}

impl Summary<Target, Option<Settled>> for Footprint {
    fn empty() -> Self {
        Self::default()
    }

    fn entry(_: &Target, part: &Option<Settled>) -> Self {
        let mut found = Self::default();
        let Some(settled) = part else {
            found.unsettled = true;
            return found;
        };
        found.unsettled = !settled.watches.is_empty();
        for read in &settled.reads {
            match read {
                Read::Row { key, .. } | Read::Output { row: key, .. } => {
                    found.aspects |= aspect(key);
                    found.points |= cluster(key);
                }
                // Even a part scan observes the count and newest stamp of
                // the entire physical range, including empty results.
                Read::Range { low, high, .. } => {
                    if low.scope() != high.scope() || low.cluster() != high.cluster() {
                        found.ranges = u128::MAX;
                    } else {
                        found.ranges |= cluster(low);
                    }
                }
            }
        }
        found
    }

    fn combine(&self, right: &Self) -> Self {
        Self {
            aspects: self.aspects | right.aspects,
            points: self.points | right.points,
            ranges: self.ranges | right.ranges,
            unsettled: self.unsettled || right.unsettled,
        }
    }
}

impl Footprint {
    pub(super) fn unaffected(self, schema: &Schema, changes: &[RowChange]) -> Result<bool, Error> {
        if self.unsettled {
            return Ok(false);
        }
        for change in changes {
            let key = &change.key;
            if self.reads(key) {
                return Ok(false);
            }
            // A constant producer need not read even its own placement.
            // Protect births, deaths, moves and direct output overwrites.
            if is_directory(key) {
                for decl in schema.derived() {
                    if schema.derived_table(decl)? == key.entity().table() {
                        return Ok(false);
                    }
                }
            } else if key.bundled()
                && schema.derived().iter().any(|d| {
                    d.output() == key.aspect()
                        || d.rank_input() == Some(key.aspect())
                        || d.footprint_binding()
                            .is_some_and(|(field, _)| field == key.aspect())
                })
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn reads(self, key: &RowKey) -> bool {
        self.ranges & cluster(key) != 0
            || (self.points & cluster(key) != 0 && self.aspects & aspect(key) != 0)
    }
}

impl PageCodec for Footprint {
    type Wire = ((u128, u128), (u64, bool));

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok(((self.points, self.ranges), (self.aspects, self.unsettled)))
    }

    fn unwire(
        ((points, ranges), (aspects, unsettled)): Self::Wire,
        _: &mut Incoming<'_>,
    ) -> Result<Self, Error> {
        Ok(Self {
            aspects,
            points,
            ranges,
            unsettled,
        })
    }
}
